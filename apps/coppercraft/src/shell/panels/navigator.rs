//! The schematic Navigator: the document hierarchy, every component with its pins, and the nets,
//! all from `project.navigator`; Interactive Navigation lists the net of the clicked object.
//! Doc: https://www.altium.com/documentation/altium-designer/sch-pcb/navigator-panel

use super::{DocKind, Shell, Ui, view};
use coppercraft_engine::Sel;
use coppercraft_model::sch;
use egui::collapsing_header::CollapsingState;
use serde_json::{Value, json};

type Act = Box<dyn FnOnce(&mut Shell)>;

pub(super) const VIEWS: [(&str, &str); 3] = [("hierarchy", "Full Design Hierarchy"), ("flattened", "Flattened Hierarchy"), ("sheets", "Individual Sheets")];

fn text(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or("").to_string()
}

impl Shell {
    /// Open `sheet`, then select and/or zoom to its items `ids`.
    pub(in crate::shell) fn nav_go(&mut self, sheet: usize, ids: Vec<u64>, select: bool, zoom: bool) {
        self.pn_open_doc(DocKind::Schematic, sheet);
        let rect = self.session.project.sheets.get(sheet).and_then(|s| s.items.iter().filter(|i| ids.contains(&i.id.0)).map(|i| view::sheet_item_box(i)).reduce(|a, b| a.union(b)));
        if select {
            self.pn_select(ids.iter().map(|&id| Sel::Sheet { sheet, id }).collect());
        }
        if zoom && let Some(r) = rect {
            self.pn_zoom_to(r);
        }
    }

    /// The Navigator's Mask: show `ids` of `sheet` and fade the rest, until Clear Filter (Shift+C).
    fn nav_mask(&mut self, sheet: usize, ids: Vec<u64>) {
        self.nav_go(sheet, ids.clone(), false, true);
        self.pn.sch_mask = Some((sheet, ids));
    }

    /// What Interactive Navigation lights up on `sheet`: the items of the net it is listing, for as
    /// long as the object it was asked about stays selected and the design is unchanged.
    pub(in crate::shell) fn nav_lit(&self, sheet: usize) -> Vec<u64> {
        let Some(((edits, at, id), Ok(net))) = self.pn.net_cache.as_ref() else { return vec![] };
        if !self.pn.nav_interactive || *edits != self.session.edits || !self.session.selection.contains(&Sel::Sheet { sheet: *at, id: *id }) {
            return vec![];
        }
        net["items"].as_array().into_iter().flatten().filter(|i| i["sheet"] == sheet).filter_map(|i| i["id"].as_u64()).collect()
    }

    /// The Navigator's rows for a documents view. Compiling the project walks every part and pin,
    /// so it is done once per edit, not per frame.
    pub(in crate::shell) fn pn_nav(&mut self, view: usize) -> Result<Value, String> {
        let key = (self.session.edits, view.min(2));
        if self.pn.nav_cache.as_ref().is_none_or(|(k, _)| *k != key) {
            let r = self.session.run("project.navigator", json!({"view": VIEWS[key.1].0})).map_err(|e| e.to_string());
            self.pn.nav_cache = Some((key, r));
        }
        self.pn.nav_cache.as_ref().map(|(_, r)| r.clone()).unwrap_or_else(|| Err(String::new()))
    }

    /// The net under a picked object, looked up once per edit.
    fn pn_net(&mut self, sheet: usize, id: u64) -> Result<Value, String> {
        let key = (self.session.edits, sheet, id);
        if self.pn.net_cache.as_ref().is_none_or(|(k, _)| *k != key) {
            let r = self.session.run("sch.navigator.net", json!({"sheet": sheet, "id": id})).map_err(|e| e.to_string());
            self.pn.net_cache = Some((key, r));
        }
        self.pn.net_cache.as_ref().map(|(_, r)| r.clone()).unwrap_or_else(|| Err(String::new()))
    }

    pub(super) fn pn_nav_sch(&mut self, ui: &mut Ui) {
        let Some(si) = self.pn_sheet() else { return };
        let mut acts: Vec<Act> = vec![];
        ui.horizontal_wrapped(|ui| {
            ui.toggle_value(&mut self.pn.nav_interactive, "Interactive Navigation").on_hover_text("Click a wire, label, port or power port on the sheet to list its net and the pins on it");
            ui.toggle_value(&mut self.pn.nav_zoom, "Zooming").on_hover_text("Highlight method: also zoom to what a row picks (Selecting always applies)");
        });
        ui.horizontal_wrapped(|ui| {
            for (i, (_, label)) in VIEWS.iter().enumerate() {
                ui.selectable_value(&mut self.pn.nav_view, i, *label);
            }
        });
        let nav = match self.pn_nav(self.pn.nav_view) {
            Ok(v) => v,
            Err(e) => {
                ui.label(e);
                return;
            }
        };
        if self.pn.nav_interactive {
            // The first selected wire, label, port or power port.
            let picked = self.session.selection.iter().find_map(|s| match s {
                Sel::Sheet { sheet, id } => self.session.project.sheets.get(*sheet).and_then(|sh| sh.items.iter().find(|i| i.id.0 == *id)).filter(|i| matches!(i.kind, sch::Kind::Wire { .. } | sch::Kind::NetLabel(_) | sch::Kind::Port(_) | sch::Kind::PowerPort(_))).map(|_| (*sheet, *id)),
                _ => None,
            });
            ui.group(|ui| match picked {
                None => {
                    ui.weak("Click a wire, net label, port or power port on the sheet.");
                }
                Some((sheet, id)) => match self.pn_net(sheet, id) {
                    Ok(n) => {
                        let pins = n["pins"].as_array().cloned().unwrap_or_default();
                        ui.strong(format!("Net {}  ({} pins)", text(&n, "name"), pins.len()));
                        ui.label(pins.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("  "));
                        if ui.button("Select Net").clicked() {
                            let here: Vec<u64> = n["items"].as_array().cloned().unwrap_or_default().iter().filter(|i| i["sheet"] == sheet).filter_map(|i| i["id"].as_u64()).collect();
                            acts.push(Box::new(move |s| s.nav_go(sheet, here, true, false)));
                        }
                    }
                    Err(e) => {
                        ui.weak(e.to_string());
                    }
                },
            });
        }
        let zoom = self.pn.nav_zoom;
        egui::ScrollArea::vertical().show(ui, |ui| {
            let docs = nav["documents"].as_array().cloned().unwrap_or_default();
            super::heading(ui, "Documents", Some(docs.len()));
            for d in &docs {
                let sheet = d["sheet"].as_u64().unwrap_or(0) as usize;
                ui.horizontal(|ui| {
                    ui.add_space(12.0 * d["depth"].as_u64().unwrap_or(0) as f32);
                    let label = if self.pn.nav_view == 1 { text(d, "path") } else { text(d, "name") };
                    let r = ui.selectable_label(sheet == si, label);
                    if r.clicked() {
                        acts.push(Box::new(move |s| s.pn_open_doc(DocKind::Schematic, sheet)));
                    }
                    r.context_menu(|ui| {
                        if ui.button("Jump").clicked() {
                            acts.push(Box::new(move |s| s.pn_open_doc(DocKind::Schematic, sheet)));
                            ui.close();
                        }
                        if let Some(sym) = d["symbol"].as_u64()
                            && ui.button("Select sheet symbol").on_hover_text("Open the parent sheet and select this sheet's symbol").clicked()
                        {
                            let parent = docs.iter().take_while(|x| x != &d).filter(|x| x["depth"].as_u64().unwrap_or(0) + 1 == d["depth"].as_u64().unwrap_or(0)).last().and_then(|x| x["sheet"].as_u64()).unwrap_or(0) as usize;
                            acts.push(Box::new(move |s| s.nav_go(parent, vec![sym], true, true)));
                            ui.close();
                        }
                    });
                });
            }
            ui.separator();
            let comps = nav["components"].as_array().cloned().unwrap_or_default();
            egui::CollapsingHeader::new(format!("Components ({})", comps.len())).default_open(true).show(ui, |ui| {
                for c in &comps {
                    let (sheet, id) = (c["sheet"].as_u64().unwrap_or(0) as usize, c["id"].as_u64().unwrap_or(0));
                    let sel = self.session.selection.contains(&Sel::Sheet { sheet, id });
                    let pins = c["pins"].as_array().cloned().unwrap_or_default();
                    let state = CollapsingState::load_with_default_open(ui.ctx(), egui::Id::new(("nav_comp", sheet, id)), false);
                    state
                        .show_header(ui, |ui| {
                            let r = ui.selectable_label(sel, format!("{}   {}", text(c, "designator"), text(c, "comment")));
                            if r.clicked() {
                                acts.push(Box::new(move |s| s.nav_go(sheet, vec![id], true, true)));
                            }
                            r.context_menu(|ui| {
                                for (label, select, zoom) in [("Jump", true, true), ("Zoom", false, true), ("Select", true, false)] {
                                    if ui.button(label).clicked() {
                                        acts.push(Box::new(move |s| s.nav_go(sheet, vec![id], select, zoom)));
                                        ui.close();
                                    }
                                }
                                if ui.button("Mask").on_hover_text("Show this part and fade the rest (Shift+C clears)").clicked() {
                                    acts.push(Box::new(move |s| s.nav_mask(sheet, vec![id])));
                                    ui.close();
                                }
                                if ui.button("Report").on_hover_text("Copy the part and its pins to the clipboard").clicked() {
                                    let mut out = format!("{} {}\n", text(c, "designator"), text(c, "comment"));
                                    for p in &pins {
                                        out += &format!("  {} {} {}\n", text(p, "number"), text(p, "name"), p["net"].as_str().unwrap_or("(no net)"));
                                    }
                                    ui.ctx().copy_text(out);
                                    ui.close();
                                }
                            });
                        })
                        .body(|ui| {
                            for p in &pins {
                                ui.horizontal(|ui| {
                                    ui.monospace(format!("{:>4}", text(p, "number")));
                                    ui.label(text(p, "name"));
                                    ui.weak(p["net"].as_str().unwrap_or("(no net)"));
                                });
                            }
                        });
                }
            });
            let nets = nav["nets"].as_array().cloned().unwrap_or_default();
            egui::CollapsingHeader::new(format!("Nets ({})", nets.len())).default_open(false).show(ui, |ui| {
                for n in &nets {
                    let name = text(n, "name");
                    let pins = n["pins"].as_array().cloned().unwrap_or_default();
                    let ports = n["ports"].as_array().cloned().unwrap_or_default();
                    let items: Vec<(usize, u64)> = n["items"].as_array().cloned().unwrap_or_default().iter().filter_map(|i| Some((i["sheet"].as_u64()? as usize, i["id"].as_u64()?))).collect();
                    let state = CollapsingState::load_with_default_open(ui.ctx(), egui::Id::new(("nav_net", name.clone())), false);
                    state
                        .show_header(ui, |ui| {
                            let r = ui.selectable_label(false, format!("{name}   {} pins", pins.len()));
                            // The net's items on this sheet, else on the first sheet that has any.
                            let target = if items.iter().any(|i| i.0 == si) { Some(si) } else { items.first().map(|i| i.0) };
                            let ids: Vec<u64> = target.map(|t| items.iter().filter(|i| i.0 == t).map(|i| i.1).collect()).unwrap_or_default();
                            if r.clicked() && let Some(t) = target {
                                let ids = ids.clone();
                                acts.push(Box::new(move |s| s.nav_go(t, ids, true, zoom)));
                            }
                            r.context_menu(|ui| {
                                for (label, select, zoom) in [("Jump", true, true), ("Zoom", false, true), ("Select", true, false)] {
                                    if ui.add_enabled(target.is_some(), egui::Button::new(label)).clicked() {
                                        let (ids, t) = (ids.clone(), target.unwrap_or(si));
                                        acts.push(Box::new(move |s| s.nav_go(t, ids, select, zoom)));
                                        ui.close();
                                    }
                                }
                                if ui.add_enabled(target.is_some(), egui::Button::new("Mask")).on_hover_text("Show this net on its sheet and fade the rest (Shift+C clears)").clicked() {
                                    let (ids, t) = (ids.clone(), target.unwrap_or(si));
                                    acts.push(Box::new(move |s| s.nav_mask(t, ids)));
                                    ui.close();
                                }
                                if ui.button("Report").on_hover_text("Copy the net and its pins to the clipboard").clicked() {
                                    ui.ctx().copy_text(format!("{name}\n{}\n", pins.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n")));
                                    ui.close();
                                }
                                ui.menu_button("Port Cross References", |ui| {
                                    if ports.is_empty() {
                                        ui.weak("No ports on this net");
                                    }
                                    for p in &ports {
                                        let (sheet, id) = (p["sheet"].as_u64().unwrap_or(0) as usize, p["id"].as_u64().unwrap_or(0));
                                        let sheet_name = self.session.project.sheets.get(sheet).map(|s| s.name.clone()).unwrap_or_default();
                                        if ui.button(format!("{} on {sheet_name}", text(p, "name"))).clicked() {
                                            acts.push(Box::new(move |s| s.nav_go(sheet, vec![id], true, true)));
                                            ui.close();
                                        }
                                    }
                                });
                            });
                        })
                        .body(|ui| {
                            for p in &pins {
                                ui.monospace(p.as_str().unwrap_or(""));
                            }
                            for p in &ports {
                                ui.weak(format!("port {}", text(p, "name")));
                            }
                        });
                }
            });
        });
        for a in acts {
            a(self);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shell() -> Shell {
        let mut s = Shell::new(&egui::Context::default(), None);
        s.session.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["1000mil", "1000mil"], "designator": "R1"})).unwrap();
        s
    }

    #[test]
    fn the_navigator_is_compiled_once_per_edit() {
        let mut s = shell();
        let first = s.pn_nav(0).unwrap();
        s.session.project.sheets[0].name = "changed behind the cache".into();
        assert_eq!(s.pn_nav(0).unwrap(), first, "no edit, so the cached rows are served");
        assert_eq!(s.pn.nav_cache.as_ref().unwrap().0, (s.session.edits, 0));
        s.session.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["2000mil", "1000mil"], "designator": "R2"})).unwrap();
        s.pn_nav(0).unwrap();
        assert_eq!(s.pn.nav_cache.as_ref().unwrap().0, (s.session.edits, 0), "an edit rebuilds the rows");
        s.pn_nav(1).unwrap();
        assert_eq!(s.pn.nav_cache.as_ref().unwrap().0, (s.session.edits, 1));
    }

    #[test]
    fn mask_and_interactive_navigation_light_the_objects() {
        let mut s = shell();
        let wire = s.session.run("sch.place.wire", json!({"sheet": 0, "points": [["2000mil", "2000mil"], ["3000mil", "2000mil"]]})).unwrap()["id"].as_u64().unwrap();
        s.session.run("sch.place.net_label", json!({"sheet": 0, "at": ["2500mil", "2000mil"], "text": "SIG"})).unwrap();
        s.nav_mask(0, vec![wire]);
        assert_eq!(s.pn.sch_mask, Some((0, vec![wire])));
        s.dispatch("edit.clear_filter");
        assert_eq!(s.pn.sch_mask, None);
        s.pn.nav_interactive = true;
        s.pn_select(vec![Sel::Sheet { sheet: 0, id: wire }]);
        s.pn_net(0, wire).unwrap();
        let lit = s.nav_lit(0);
        assert!(lit.len() >= 2 && lit.contains(&wire), "the wire and its label: {lit:?}");
        s.pn_select(vec![]);
        assert!(s.nav_lit(0).is_empty(), "nothing picked, nothing lit");
    }

    #[test]
    fn the_picked_net_is_looked_up_once_per_edit() {
        let mut s = shell();
        let pins = s.session.run("inspect.pins", json!({"designator": "R1"})).unwrap();
        let p = pins["pins"].as_array().unwrap().iter().find(|p| p["pin"] == "1").unwrap()["at"].clone();
        let (x, y) = (p["x"].as_i64().unwrap(), p["y"].as_i64().unwrap());
        s.session.run("sch.place.wire", json!({"sheet": 0, "points": [[x, y], [x - 25400 * 500, y]]})).unwrap();
        s.session.run("sch.place.net_label", json!({"sheet": 0, "at": [x - 25400 * 200, y], "text": "SIG"})).unwrap();
        let id = s.session.project.sheets[0].items.iter().find(|i| matches!(i.kind, sch::Kind::Wire { .. })).unwrap().id.0;
        let first = s.pn_net(0, id);
        assert!(first.is_ok(), "{first:?}");
        assert_eq!(s.pn.net_cache.as_ref().unwrap().0, (s.session.edits, 0, id));
        s.session.run("sch.place.wire", json!({"sheet": 0, "points": [[x - 25400 * 500, y], [x - 25400 * 900, y]]})).unwrap();
        s.pn_net(0, id).ok();
        assert_eq!(s.pn.net_cache.as_ref().unwrap().0, (s.session.edits, 0, id), "an edit looks the net up again");
    }
}
