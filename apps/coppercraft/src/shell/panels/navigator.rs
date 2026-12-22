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
        let rect = self.session.project.sheets.get(sheet).and_then(|s| s.items.iter().filter(|i| ids.contains(&i.id.0)).map(view::sheet_item_box).reduce(|a, b| a.union(b)));
        if select {
            self.pn_select(ids.iter().map(|&id| Sel::Sheet { sheet, id }).collect());
        }
        if zoom && let Some(r) = rect {
            self.pn_zoom_to(r);
        }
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
        let nav = match self.session.run("project.navigator", json!({"view": VIEWS[self.pn.nav_view.min(2)].0})) {
            Ok(v) => v,
            Err(e) => {
                ui.label(e.to_string());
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
                Some((sheet, id)) => match self.session.run("sch.navigator.net", json!({"sheet": sheet, "id": id})) {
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
