//! The project's documents: the file names they save to and which have a tab open; and the
//! footprint section of the Properties panel.

use super::cell;
use crate::shell::{DocKind, Shell};
use coppercraft_engine::Sel;
use coppercraft_model::file::{DocNames, doc_names};
use egui::{Ui, vec2};
use serde_json::{Value, json};

impl Shell {
    /// The project's file names, cached until a document or the save path changes.
    pub(in crate::shell) fn pn_names(&mut self) -> DocNames {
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
        docs.extend(self.bom_docs());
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
        self.engine_start("pcb.component.set", json!({"board": board, "designator": designator, key: v}));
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
