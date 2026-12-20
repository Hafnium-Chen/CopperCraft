//! The document tabs above the editor, as Altium's: a project opens with none, the Projects tree
//! opens them, and closing one (its x, Ctrl+W or Ctrl+F4) keeps the document in the project. When the
//! tabs no longer fit, the ones of each document type fold into one tab with a count and a list,
//! and only the active document keeps a tab of its own.

use super::{DocKind, Shell, icons, panels::PART_DOC, tools};
use egui::{Color32, Sense, Ui, Vec2};

/// The document types, by icon name (see [`icons::doc`]), with their grouped tab label.
const TYPES: [(&str, &str); 7] = [("schematic", "Schematic"), ("pcb", "PCB"), ("panel", "Panel"), ("symbol", "Symbol"), ("footprint", "Footprint"), ("outjob", "Output Job"), ("gerber", "Gerber")];

/// What a click on the tabs asked for, done after they are drawn.
enum Act {
    Show(usize),
    Close(usize),
}

/// A tab: the type icon, the name, and a close button. Returns (shown, closed).
fn tab(ui: &mut Ui, icon: &str, name: &str, on: bool) -> (bool, bool) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
    icons::doc(ui.painter(), r, icon_of(icon));
    let shown = ui.selectable_label(on, name).clicked();
    let closed = ui.add(egui::Button::new("x").small().frame(false)).on_hover_text("Close (the project keeps the document)").clicked();
    (shown, closed)
}

/// The icon file for a document type; part editor documents use the library icon.
fn icon_of(ty: &str) -> &str {
    if matches!(ty, "symbol" | "footprint") { "library" } else { ty }
}

impl Shell {
    /// The document type of the tab at `i` (a key of [`TYPES`]).
    fn dt_type(&self, i: usize) -> &'static str {
        let d = &self.docs[i];
        if self.oj_is(i) {
            return "outjob";
        }
        if self.gv_is(i) {
            return "gerber";
        }
        match (d.kind, d.index >= PART_DOC) {
            (DocKind::Schematic, true) => "symbol",
            (DocKind::Pcb, true) => "footprint",
            (DocKind::Schematic, false) => "schematic",
            (DocKind::Pcb, false) => {
                if self.session.project.boards.get(d.index).is_some_and(|b| !b.arrays.is_empty()) {
                    "panel"
                } else {
                    "pcb"
                }
            }
        }
    }

    pub(super) fn doc_tabs(&mut self, ui: &mut Ui) {
        let mut act = None;
        ui.horizontal(|ui| {
            self.home_tab(ui);
            if !self.pn_none_open() {
                let on = |i: usize| i == self.active && !self.home.active;
                let types: Vec<&str> = (0..self.docs.len()).map(|i| self.dt_type(i)).collect();
                // Each tab is its icon, its name and its close button, with the spacing between.
                let font = egui::TextStyle::Button.resolve(ui.style());
                let gap = ui.spacing().item_spacing.x;
                let width: f32 = self.docs.iter().map(|d| 16.0 + ui.painter().layout_no_wrap(d.name.clone(), font.clone(), Color32::WHITE).size().x + 2.0 * ui.spacing().button_padding.x + 14.0 + 3.0 * gap).sum();
                // Leave room for the variant list at the end of the row.
                if width <= ui.available_width() - 160.0 {
                    for (i, d) in self.docs.iter().enumerate() {
                        match tab(ui, types[i], &d.name, on(i)) {
                            (_, true) => act = Some(Act::Close(i)),
                            (true, _) => act = Some(Act::Show(i)),
                            _ => {}
                        }
                    }
                } else {
                    if let Some(d) = self.docs.get(self.active).filter(|_| !self.home.active) {
                        match tab(ui, types[self.active], &d.name, true) {
                            (_, true) => act = Some(Act::Close(self.active)),
                            (true, _) => act = Some(Act::Show(self.active)),
                            _ => {}
                        }
                        ui.separator();
                    }
                    for (ty, label) in TYPES {
                        let of: Vec<usize> = (0..self.docs.len()).filter(|&i| types[i] == ty).collect();
                        if of.is_empty() {
                            continue;
                        }
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                        icons::doc(ui.painter(), r, icon_of(ty));
                        ui.menu_button(format!("{label} ({})", of.len()), |ui| {
                            for &i in &of {
                                ui.horizontal(|ui| match tab(ui, ty, &self.docs[i].name, on(i)) {
                                    (_, true) => act = Some(Act::Close(i)),
                                    (true, _) => act = Some(Act::Show(i)),
                                    _ => {}
                                });
                            }
                            if act.is_some() {
                                ui.close();
                            }
                        })
                        .response
                        .on_hover_text(format!("{} open {label} documents", of.len()));
                    }
                }
            }
            self.variant_combo(ui);
        });
        match act {
            Some(Act::Show(i)) => {
                self.active = i;
                self.home.active = false;
                self.tool = tools::Tool::Select;
            }
            Some(Act::Close(i)) => self.dt_close(i),
            None => {}
        }
    }

    /// Close the tab at `i`; a sheet or board stays in the project, a part closes its editor.
    fn dt_close(&mut self, i: usize) {
        let Some(d) = self.docs.get(i) else { return };
        let (kind, index) = (d.kind, d.index);
        if self.oj_is(i) {
            self.oj_close(i);
        } else if self.gv_is(i) {
            self.gv_close(i);
        } else if index >= PART_DOC {
            self.active = i;
            self.dispatch("part.close");
        } else {
            self.pn_close_doc(kind, index);
        }
    }

    /// Window menu, Ctrl+W and Ctrl+F4: close the active document, or all of them.
    pub(super) fn dt_command(&mut self, command: &str) -> bool {
        match command {
            "window.close_document" => {
                if !self.home.active && !self.pn_none_open() {
                    self.dt_close(self.active);
                }
            }
            "window.close_all_documents" => {
                super::outjob_doc::close_all();
                super::gerber_doc::close_all();
                self.pn_close_all();
            }
            _ => return false,
        }
        true
    }

    /// The editor area when no document is open: a hint to open one from the Projects panel.
    pub(super) fn dt_empty(&self, ui: &mut Ui) {
        let t = solidcraft_theme::Tokens::get();
        let r = ui.available_rect_before_wrap();
        ui.painter().rect_filled(r, 0.0, t.file_background);
        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, "Open a document from the Projects panel", egui::FontId::proportional(14.0), ui.visuals().weak_text_color());
    }
}
