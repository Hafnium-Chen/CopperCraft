//! The Projects panel tree, with the file names the project saves to, its right-click menus, and
//! the footprint section of the Properties panel.

use super::cell;
use crate::shell::{DocKind, Shell, icons};
use cf_engine::Sel;
use cf_model::file::{DocNames, doc_names};
use egui::{Rect, Sense, Ui, Vec2, vec2};
use serde_json::{Value, json};

/// What a right-click asked the tree to do, run after the tree is drawn.
enum Do {
    Open(DocKind, usize),
    Rename(DocKind, usize, String),
    Close(DocKind, usize),
    Remove(DocKind, usize),
    Add(DocKind),
    Save,
}

impl Shell {
    /// The project's file names, cached until a document or the save path changes.
    fn pn_names(&mut self) -> DocNames {
        let p = &self.session.project;
        let key: Vec<(u64, String)> = p.sheets.iter().map(|s| (s.id.0, s.name.clone())).chain(p.boards.iter().map(|b| (b.id.0, b.name.clone()))).collect();
        let key = (self.session.path.clone(), key);
        match &self.pn.names {
            Some((k, n)) if *k == key => n.clone(),
            _ => {
                let n = doc_names(p, self.session.path.as_deref());
                self.pn.names = Some((key, n.clone()));
                n
            }
        }
    }

    /// The document tabs to show: every sheet and board not closed, named by its file.
    pub(in crate::shell) fn pn_open_docs(&mut self) -> Vec<(String, DocKind, usize)> {
        let names = self.pn_names();
        let p = &self.session.project;
        let all: Vec<(String, DocKind, usize, u64)> = p
            .sheets
            .iter()
            .enumerate()
            .map(|(i, s)| (names.sheets.get(i).cloned().unwrap_or_else(|| s.name.clone()), DocKind::Schematic, i, s.id.0))
            .chain(p.boards.iter().enumerate().map(|(i, b)| (names.boards.get(i).cloned().unwrap_or_else(|| b.name.clone()), DocKind::Pcb, i, b.id.0)))
            .collect();
        let open: Vec<_> = all.iter().filter(|d| !self.pn.closed.contains(&d.3)).map(|d| (d.0.clone(), d.1, d.2)).collect();
        // The editor always has a document to show.
        let mut docs = if open.is_empty() { all.into_iter().take(1).map(|d| (d.0, d.1, d.2)).collect() } else { open };
        docs.extend(self.pe_docs());
        docs
    }

    fn pn_doc_id(&self, kind: DocKind, i: usize) -> Option<u64> {
        let p = &self.session.project;
        match kind {
            DocKind::Schematic => p.sheets.get(i).map(|s| s.id.0),
            DocKind::Pcb => p.boards.get(i).map(|b| b.id.0),
        }
    }

    pub(in crate::shell) fn pn_projects(&mut self, ui: &mut Ui) {
        let names = self.pn_names();
        let p = &self.session.project;
        let docs: Vec<(String, DocKind, usize, String)> = p
            .sheets
            .iter()
            .enumerate()
            .map(|(i, s)| (names.sheets.get(i).cloned().unwrap_or_default(), DocKind::Schematic, i, s.name.clone()))
            .chain(p.boards.iter().enumerate().map(|(i, b)| (names.boards.get(i).cloned().unwrap_or_default(), DocKind::Pcb, i, b.name.clone())))
            .collect();
        let open = |kind, i| self.docs.iter().position(|d| d.kind == kind && d.index == i);
        let open_count = self.docs.len();
        let mut todo = None;
        let title = format!("{}{}", names.project, if self.session.dirty { " *" } else { "" });
        let rename = &mut self.pn.renaming;
        let head = egui::CollapsingHeader::new(title).id_salt("pn_project").default_open(true).show(ui, |ui| {
            egui::CollapsingHeader::new("Source Documents").default_open(true).show(ui, |ui| {
                for (file, kind, i, name) in &docs {
                    let (kind, i) = (*kind, *i);
                    let at = open(kind, i);
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                        icons::paint(ui.painter(), Rect::from_min_size(r.min, r.size()), if kind == DocKind::Schematic { "sheet" } else { "board" }, ui.visuals().text_color());
                        if let Some((k, j, buf)) = rename.as_mut().filter(|(k, j, _)| *k == kind && *j == i) {
                            let _ = (k, j);
                            let r = ui.add(egui::TextEdit::singleline(buf).desired_width(160.0));
                            r.request_focus();
                            if r.lost_focus() {
                                if ui.input(|i| i.key_pressed(egui::Key::Enter)) && buf.trim() != name {
                                    todo = Some(Do::Rename(kind, i, buf.trim().to_string()));
                                }
                                *rename = None;
                            }
                            return;
                        }
                        let text = if at.is_some() { egui::RichText::new(file) } else { egui::RichText::new(file).weak() };
                        let r = ui.selectable_label(at == Some(self.active), text).on_hover_text(format!("{name}{}", if at.is_none() { " (closed: click to open)" } else { "" }));
                        if r.clicked() {
                            todo = Some(Do::Open(kind, i));
                        }
                        r.context_menu(|ui| {
                            if ui.button("Rename").clicked() {
                                *rename = Some((kind, i, name.clone()));
                                ui.close();
                            }
                            if ui.add_enabled(at.is_some() && open_count > 1, egui::Button::new("Close")).clicked() {
                                todo = Some(Do::Close(kind, i));
                                ui.close();
                            }
                            if ui.add_enabled(docs.len() > 1, egui::Button::new("Remove from Project")).on_disabled_hover_text("A project keeps at least one document").clicked() {
                                todo = Some(Do::Remove(kind, i));
                                ui.close();
                            }
                        });
                    });
                }
            });
            egui::CollapsingHeader::new("Libraries").show(ui, |ui| {
                ui.weak("Pinned part libraries (git)");
            });
        });
        head.header_response.context_menu(|ui| {
            ui.menu_button("Add New to Project", |ui| {
                if ui.button("Schematic").clicked() {
                    todo = Some(Do::Add(DocKind::Schematic));
                    ui.close();
                }
                if ui.button("PCB").clicked() {
                    todo = Some(Do::Add(DocKind::Pcb));
                    ui.close();
                }
            });
            if ui.button("Save Project").clicked() {
                todo = Some(Do::Save);
                ui.close();
            }
        });
        match todo {
            None => {}
            Some(Do::Open(kind, i)) => self.pn_open_doc(kind, i),
            Some(Do::Rename(DocKind::Schematic, i, name)) => {
                self.engine("sch.sheet.set", json!({"sheet": i, "name": name}));
            }
            Some(Do::Rename(DocKind::Pcb, i, name)) => {
                self.engine("pcb.board.set", json!({"board": i, "name": name}));
            }
            Some(Do::Close(kind, i)) => {
                if let Some(id) = self.pn_doc_id(kind, i) {
                    self.pn.closed.insert(id);
                    self.rebuild_docs();
                }
            }
            Some(Do::Remove(DocKind::Schematic, i)) => {
                self.engine("sch.sheet.remove", json!({"sheet": i}));
            }
            Some(Do::Remove(DocKind::Pcb, i)) => {
                self.engine("pcb.board.remove", json!({"board": i}));
            }
            Some(Do::Add(kind)) => self.dispatch(if kind == DocKind::Schematic { "app.new.schematic" } else { "app.new.pcb" }),
            Some(Do::Save) => self.dispatch("app.save_project"),
        }
    }

    /// Show a document, opening its tab again if it was closed.
    fn pn_open_doc(&mut self, kind: DocKind, i: usize) {
        if let Some(id) = self.pn_doc_id(kind, i)
            && self.pn.closed.remove(&id)
        {
            self.rebuild_docs();
        }
        if let Some(at) = self.docs.iter().position(|d| d.kind == kind && d.index == i) {
            self.active = at;
        }
    }

    /// The Properties panel's footprint section, when one board component is selected.
    pub(in crate::shell) fn pn_component_props(&mut self, ui: &mut Ui) {
        if self.tool != crate::shell::tools::Tool::Select {
            return;
        }
        let [Sel::Board { board, id }] = self.session.selection.as_slice() else { return };
        let (board, id) = (*board, *id);
        let Some(c) = self.session.project.boards.get(board).and_then(|b| b.components.iter().find(|c| c.id.0 == id)) else { return };
        let designator = c.designator.clone();
        let comment = cf_model::param(&c.params, "Comment").or_else(|| cf_model::param(&c.params, "Value")).unwrap_or("").to_string();
        let (footprint, bottom, locked, rot, at) = (c.footprint.name.clone(), c.placement.mirror, c.locked, c.placement.rotation, c.placement.at);
        let (x, y) = (self.pn_len(at.x), self.pn_len(at.y));
        let trust = trust_badge(cf_model::param(&c.params, "Verified"));
        let mut set: Option<(&str, Value)> = None;
        ui.add_space(6.0);
        ui.strong("Component");
        let cells = &mut self.pn.cells;
        egui::Grid::new("pn_component").num_columns(2).spacing(vec2(10.0, 3.0)).show(ui, |ui| {
            let mut row = |ui: &mut Ui, label: &str, key: &'static str, now: &str| -> Option<(&'static str, Value)> {
                ui.label(label);
                let t = cell(ui, cells, format!("comp:{id}:{key}"), now, 150.0);
                ui.end_row();
                t.map(|t| (key, json!(t)))
            };
            let mut got = row(ui, "Designator", "new_designator", &designator);
            got = got.or(row(ui, "Comment", "comment", &comment));
            got = got.or(row(ui, "Footprint", "footprint", &footprint));
            ui.label("Layer");
            let mut b = bottom;
            egui::ComboBox::from_id_salt("pn_comp_layer").selected_text(if b { "Bottom Layer" } else { "Top Layer" }).show_ui(ui, |ui| {
                ui.selectable_value(&mut b, false, "Top Layer");
                ui.selectable_value(&mut b, true, "Bottom Layer");
            });
            if b != bottom {
                set = Some(("layer", json!(if b { "bottom" } else { "top" })));
            }
            ui.end_row();
            got = got.or(row(ui, "X", "x", &x));
            got = got.or(row(ui, "Y", "y", &y));
            got = got.or(row(ui, "Rotation", "rotation", &format!("{rot}")));
            if got.is_some() {
                set = got;
            }
            ui.label("Locked");
            let mut l = locked;
            if ui.checkbox(&mut l, "").changed() {
                set = Some(("locked", json!(l)));
            }
            ui.end_row();
            ui.label("Part");
            let (text, color, tip) = trust;
            ui.label(egui::RichText::new(text).color(color)).on_hover_text(tip);
            ui.end_row();
        });
        let Some((key, v)) = set else { return };
        let v = match key {
            "x" | "y" => match v.as_str().and_then(|t| self.pn_parse(t)) {
                Some(nm) => json!(nm),
                None => return self.messages.push(format!("`{}` is not a length (try 120 or \"3.5mm\")", v.as_str().unwrap_or_default())),
            },
            "rotation" => match v.as_str().and_then(|t| t.trim().trim_end_matches("deg").trim().parse::<f64>().ok()) {
                Some(r) => json!(r),
                None => return self.messages.push("rotation is a number of degrees".into()),
            },
            _ => v,
        };
        self.engine("pcb.component.set", json!({"board": board, "designator": designator, key: v}));
    }
}

/// The part's trust badge from its "Verified" parameter: text, colour and what it means.
pub(super) fn trust_badge(v: Option<&str>) -> (&'static str, egui::Color32, &'static str) {
    match v.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("yes") => ("Verified", egui::Color32::from_rgb(0x5c, 0xb8, 0x5c), "Checked against the datasheet or the IPC standard"),
        Some("reference-checked") => ("Reference-checked", egui::Color32::from_rgb(0xe0, 0xb0, 0x40), "Footprint compared with a reference library only, not the datasheet"),
        _ => ("Unverified", egui::Color32::from_rgb(0xe0, 0x60, 0x50), "Not checked against a datasheet: check the footprint before ordering boards"),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn trust_reads_the_verified_parameter() {
        assert_eq!(super::trust_badge(Some("YES")).0, "Verified");
        assert_eq!(super::trust_badge(Some("reference-checked")).0, "Reference-checked");
        assert_eq!(super::trust_badge(Some("no")).0, "Unverified");
        assert_eq!(super::trust_badge(None).0, "Unverified");
    }
}
