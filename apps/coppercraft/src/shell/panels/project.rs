//! The Projects panel tree, with the file names the project saves to, its right-click menus, and
//! the footprint section of the Properties panel.

use super::cell;
use crate::shell::{DocKind, Shell, icons};
use coppercraft_engine::Sel;
use coppercraft_model::file::{DocNames, doc_names};
use egui::{Sense, Ui, Vec2, vec2};
use serde_json::{Value, json};

/// What a right-click asked the tree to do, run after the tree is drawn.
enum Do {
    Open(DocKind, usize),
    Rename(DocKind, usize, String),
    Close(DocKind, usize),
    Remove(DocKind, usize),
    Add(DocKind),
    Save,
    OutJob(std::path::PathBuf),
    Command(&'static str),
    /// Make a variant active (None: the base design, every part fitted).
    Variant(Option<String>),
    /// Open a project library part in the symbol editor.
    EditPart(String),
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
        let mut docs: Vec<_> = all.iter().filter(|d| !self.pn.closed.contains(&d.3)).map(|d| (d.0.clone(), d.1, d.2)).collect();
        docs.extend(self.pe_docs());
        docs.extend(self.dr_docs());
        docs.extend(self.st_docs());
        docs.extend(crate::shell::gerber_doc::docs());
        docs.extend(crate::shell::outjob_doc::docs(crate::shell::outjob_doc::project_dir(self.session.path.as_deref()).as_deref()));
        // Keep a backing document when there are no actual tabs.
        if docs.is_empty() {
            docs.extend(all.into_iter().take(1).map(|d| (d.0, d.1, d.2)));
        }
        docs
    }

    /// Close a sheet's or board's tab; the project keeps the document.
    pub(in crate::shell) fn pn_close_doc(&mut self, kind: DocKind, i: usize) {
        if let Some(id) = self.pn_doc_id(kind, i) {
            self.pn.closed.insert(id);
            self.rebuild_docs();
        }
    }

    /// Close every sheet and board tab.
    pub(in crate::shell) fn pn_close_all(&mut self) {
        let p = &self.session.project;
        self.pn.closed = p.sheets.iter().map(|s| s.id.0).chain(p.boards.iter().map(|b| b.id.0)).collect();
        self.rebuild_docs();
    }

    /// A project that was just opened shows no tabs, as Altium's; the Projects tree opens them.
    /// Automated runs (screenshots, tests) keep every tab open so `COPPERCRAFT_DOC` and the dev
    /// hooks can pick one.
    pub(in crate::shell) fn pn_opened(&mut self) {
        self.pn.closed.clear();
        if crate::shell::recovery::automated() {
            self.rebuild_docs();
        } else {
            self.pn_close_all();
        }
    }

    /// No document tab is open (the editor keeps the first document behind an empty page).
    pub(in crate::shell) fn pn_none_open(&self) -> bool {
        self.docs.iter().all(|d| d.index < super::PART_DOC && self.pn_doc_id(d.kind, d.index).is_some_and(|id| self.pn.closed.contains(&id)))
    }

    pub(in crate::shell) fn pn_doc_id(&self, kind: DocKind, i: usize) -> Option<u64> {
        let p = &self.session.project;
        match kind {
            DocKind::Schematic => p.sheets.get(i).map(|s| s.id.0),
            DocKind::Pcb => p.boards.get(i).map(|b| b.id.0),
        }
    }

    pub(in crate::shell) fn pn_projects(&mut self, ui: &mut Ui) {
        let names = self.pn_names();
        let p = &self.session.project;
        let docs: Vec<(String, DocKind, usize, String, &str)> = p
            .sheets
            .iter()
            .enumerate()
            .map(|(i, s)| (names.sheets.get(i).cloned().unwrap_or_default(), DocKind::Schematic, i, s.name.clone(), "schematic"))
            .chain(p.boards.iter().enumerate().map(|(i, b)| (names.boards.get(i).cloned().unwrap_or_default(), DocKind::Pcb, i, b.name.clone(), if b.arrays.is_empty() { "pcb" } else { "panel" })))
            .collect();
        let closed = |kind, i: usize| match kind {
            DocKind::Schematic => p.sheets.get(i).map(|s| s.id.0),
            DocKind::Pcb => p.boards.get(i).map(|b| b.id.0),
        }
        .is_none_or(|id| self.pn.closed.contains(&id));
        let open = |kind, i| self.docs.iter().position(|d| d.kind == kind && d.index == i).filter(|_| !closed(kind, i));
        let mut todo = None;
        let jobs = crate::shell::outjob_doc::list(crate::shell::outjob_doc::project_dir(self.session.path.as_deref()).as_deref());
        let title = format!("{}{}", names.project, if self.session.dirty { " *" } else { "" });
        let variants: Vec<(String, bool, usize)> = p.variants.iter().map(|v| (v.name.clone(), v.active, v.not_fitted.len())).collect();
        let lib_file = self.session.project_lib_path().and_then(|l| l.file_name().map(|n| n.to_string_lossy().to_string()));
        let mut lib_parts = self.session.project_parts.clone();
        lib_parts.sort();
        let changed = &self.document_changes;
        let rename = &mut self.pn.renaming;
        let head = egui::CollapsingHeader::new(title).id_salt("pn_project").default_open(true).show(ui, |ui| {
            egui::CollapsingHeader::new("Source Documents").default_open(true).show(ui, |ui| {
                for (file, kind, i, name, icon) in &docs {
                    let (kind, i) = (*kind, *i);
                    let at = open(kind, i);
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                        icons::doc(ui.painter(), r, icon);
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
                        let dirty = match kind {
                            DocKind::Schematic => changed.sheets.get(i),
                            DocKind::Pcb => changed.boards.get(i),
                        }.copied().unwrap_or(false);
                        let label = if dirty { format!("{file} *") } else { file.clone() };
                        let text = if at.is_some() { egui::RichText::new(label) } else { egui::RichText::new(label).weak() };
                        let r = ui.selectable_label(at == Some(self.active), text).on_hover_text(format!("{name}{}", if at.is_none() { " (closed: click to open)" } else { "" }));
                        if r.clicked() {
                            todo = Some(Do::Open(kind, i));
                        }
                        r.context_menu(|ui| {
                            if ui.button("Rename").clicked() {
                                *rename = Some((kind, i, name.clone()));
                                ui.close();
                            }
                            if ui.add_enabled(at.is_some(), egui::Button::new("Close")).clicked() {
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
            // Output Job files, under Settings as in Altium: a click opens one in Output Jobs.
            if !jobs.is_empty() {
                egui::CollapsingHeader::new("Settings").default_open(true).show(ui, |ui| {
                    egui::CollapsingHeader::new("Output Job Files").default_open(true).show(ui, |ui| {
                        for j in &jobs {
                            ui.horizontal(|ui| {
                                let (r, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                                icons::doc(ui.painter(), r, "outjob");
                                let name = j.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                                if ui.selectable_label(false, name).on_hover_text("Open in its own tab, where Run All writes the fab files").clicked() {
                                    todo = Some(Do::OutJob(j.clone()));
                                }
                            });
                        }
                    });
                });
            }
            // Variants, as Altium lists them under the project: the active one is bold, a click
            // makes another active, and the right-click menu opens Variant Management.
            let vh = egui::CollapsingHeader::new(format!("Variants ({})", variants.len())).id_salt("pn_variants").default_open(true).show(ui, |ui| {
                let none_active = !variants.iter().any(|v| v.1);
                let base = egui::RichText::new("[No Variations]");
                if ui.selectable_label(none_active, if none_active { base.strong() } else { base }).on_hover_text("The base design: every part fitted").clicked() && !none_active {
                    todo = Some(Do::Variant(None));
                }
                for (name, active, dnp) in &variants {
                    let t = egui::RichText::new(name);
                    let r = ui.selectable_label(*active, if *active { t.strong() } else { t }).on_hover_text(format!("{dnp} parts not fitted{}", if *active { " (active)" } else { ": click to make active" }));
                    if r.clicked() && !*active {
                        todo = Some(Do::Variant(Some(name.clone())));
                    }
                }
            });
            vh.header_response.context_menu(|ui| {
                if ui.button("Variant Management...").clicked() {
                    todo = Some(Do::Command("project.variants"));
                    ui.close();
                }
            });
            // Keyed on having parts, so a library that fills after the first frame (a project opened
            // from the command line) still opens with its parts showing.
            egui::CollapsingHeader::new("Libraries").id_salt(("libraries", lib_parts.is_empty())).default_open(!lib_parts.is_empty()).show(ui, |ui| {
                // The project's own .cclib, as a schematic library: a double click opens a part's symbol.
                if let Some(file) = &lib_file {
                    egui::CollapsingHeader::new(file).id_salt("pn_cclib").default_open(true).show(ui, |ui| {
                        if lib_parts.is_empty() {
                            ui.weak("No parts yet (File > New > Library > Schematic Library)");
                        }
                        for id in &lib_parts {
                            ui.horizontal(|ui| {
                                let (r, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                                icons::doc(ui.painter(), r, "schematic");
                                let dirty = self.session.editing.iter().position(|part| part.id == *id)
                                    .and_then(|i| changed.parts.get(i)).is_some_and(|&(symbol, footprint)| symbol || footprint);
                                let label = if dirty { format!("{id} *") } else { id.clone() };
                                let r = ui.selectable_label(false, label).on_hover_text("Double-click to edit its symbol and footprint");
                                if r.double_clicked() {
                                    todo = Some(Do::EditPart(id.clone()));
                                }
                                r.context_menu(|ui| {
                                    if ui.button("Edit Symbol").clicked() {
                                        todo = Some(Do::EditPart(id.clone()));
                                        ui.close();
                                    }
                                });
                            });
                        }
                    });
                }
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
                if ui.button("Schematic Library").on_hover_text("A new part in the project's library, opened in the symbol editor").clicked() {
                    todo = Some(Do::Command("project.add_new_to_project.schematic_library"));
                    ui.close();
                }
                ui.menu_button("Output Job File", |ui| {
                    for (label, id) in [("JLCPCB", "template.outjob.jlcpcb"), ("PCBWay", "template.outjob.pcbway")] {
                        if ui.button(label).clicked() {
                            todo = Some(Do::Command(id));
                            ui.close();
                        }
                    }
                });
            });
            if ui.button("Save Project").clicked() {
                todo = Some(Do::Save);
                ui.close();
            }
            // What is not built yet sits below the built actions, so the top of the menu always works.
            let soon = crate::shell::panel_fields::soon_entries("panel.projects", "Project Tree");
            if !soon.is_empty() {
                ui.separator();
            }
            let w = soon.iter().map(|l| crate::shell::soon::row_width(ui, l, None, false)).fold(180.0, f32::max);
            for l in &soon {
                crate::shell::soon::menu_row(ui, w, None, l, None, None, false);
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
                if let Some(tab) = self.docs.iter().position(|d| d.kind == kind && d.index == i) {
                    self.dt_request_single_close(tab);
                }
                if self.pn_none_open() {
                    self.home_show();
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
            Some(Do::OutJob(job)) => self.open_outjob(job),
            Some(Do::Command(id)) => self.dispatch(id),
            Some(Do::Variant(v)) => {
                self.engine("project.variant.set_active", json!({"variant": v}));
            }
            Some(Do::EditPart(id)) => self.pe_open(json!({"part": id})),
        }
    }

    /// Show a document, opening its tab again if it was closed.
    pub(in crate::shell) fn pn_open_doc(&mut self, kind: DocKind, i: usize) {
        if let Some(id) = self.pn_doc_id(kind, i)
            && self.pn.closed.remove(&id)
        {
            self.rebuild_docs();
        }
        if let Some(at) = self.docs.iter().position(|d| d.kind == kind && d.index == i) {
            self.active = at;
            self.home.active = false;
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
        let comment = coppercraft_model::param(&c.params, "Comment").or_else(|| coppercraft_model::param(&c.params, "Value")).unwrap_or("").to_string();
        let (footprint, bottom, locked, rot, at) = (c.footprint.name.clone(), c.placement.mirror, c.locked, c.placement.rotation, c.placement.at);
        let (x, y) = (self.pn_len(at.x), self.pn_len(at.y));
        let trust = trust_badge(coppercraft_model::param(&c.params, "Verified"));
        let params: Vec<(String, String)> = c.params.iter().filter(|p| !p.name.starts_with('_')).map(|p| (p.name.clone(), p.value.clone())).collect();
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
        // Parameters come from the schematic (Update PCB): shown read-only, edited on the schematic part.
        if !params.is_empty() {
            egui::CollapsingHeader::new(format!("Parameters ({})", params.len())).id_salt("pn_comp_params").default_open(true).show(ui, |ui| {
                egui::Grid::new("pn_comp_params_grid").num_columns(2).striped(true).spacing(vec2(10.0, 2.0)).show(ui, |ui| {
                    for (n, v) in &params {
                        ui.weak(n.as_str());
                        ui.label(v.as_str());
                        ui.end_row();
                    }
                });
            }).header_response.on_hover_text("From the schematic part; edit them there and run Update PCB");
        }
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
        Some("yes") => ("Verified", solidcraft_theme::Tokens::get().form_success, "Checked against the datasheet or the IPC standard"),
        Some("reference-checked") => ("Reference-checked", solidcraft_theme::Tokens::get().warning, "Footprint compared with a reference library only, not the datasheet"),
        _ => ("Unverified", solidcraft_theme::Tokens::get().error, "Not checked against a datasheet: check the footprint before ordering boards"),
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
