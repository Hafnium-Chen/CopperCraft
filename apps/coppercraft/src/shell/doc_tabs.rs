//! The document tabs above the editor, as Altium's: a project opens with none, the Projects tree
//! opens them, and closing one (its x, Cmd+W on macOS or Ctrl+F4) keeps the document in the project. When the
//! tabs no longer fit, the ones of each document type fold into one tab with a count and a list,
//! and only the active document keeps a tab of its own.

use super::{DocKind, Shell, icons, panels::PART_DOC, tools};
use egui::{Color32, Sense, Ui, Vec2};

/// The document types, by icon name (see [`icons::doc`]), with their grouped tab label.
const TYPES: [(&str, &str); 8] = [("schematic", "Schematic"), ("pcb", "PCB"), ("panel", "Panel"), ("symbol", "Symbol"), ("footprint", "Footprint"), ("outjob", "Output Job"), ("gerber", "Gerber"), ("drc", "DRC Report")];

/// What a click on the tabs asked for, done after they are drawn.
enum Act {
    Show(usize),
    Close(usize),
}

/// A folder tab: one shape with rounded top corners standing on the strip's bottom edge, holding
/// the type icon, the name and (when `close`) an x that shows on the active and hovered tab. The
/// active tab takes the editor's colour `fill`, so it runs on into the document; `sep` draws the
/// thin line between two inactive tabs. Middle click closes. Returns (the tab response, shown, closed).
fn tab(ui: &mut Ui, icon: &str, name: &str, on: bool, fill: Color32, close: bool, sep: bool) -> (egui::Response, bool, bool) {
    let t = solidcraft_theme::Tokens::get();
    let font = egui::TextStyle::Button.resolve(ui.style());
    let galley = ui.painter().layout_no_wrap(name.to_string(), font, Color32::WHITE);
    let (pad, gap, x) = (10.0, 6.0, if close { 16.0 } else { 0.0 });
    let size = egui::vec2(pad + 16.0 + gap + galley.size().x + if close { gap + x } else { 0.0 } + pad, TAB_HEIGHT);
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    let xr = egui::Rect::from_center_size(egui::pos2(r.max.x - pad - x / 2.0, r.center().y), Vec2::splat(x));
    let xresp = close.then(|| ui.interact(xr, resp.id.with("x"), Sense::click()).on_hover_text("Close (the project keeps the document)"));
    let hovered = resp.hovered() || xresp.as_ref().is_some_and(|x| x.hovered());
    let p = ui.painter();
    let corners = egui::CornerRadius { nw: 6, ne: 6, sw: 0, se: 0 };
    let ink = if on {
        p.rect_filled(r, corners, fill);
        if fill.r() as u32 + fill.g() as u32 + fill.b() as u32 > 3 * 128 { Color32::from_gray(0x20) } else { Color32::from_gray(0xF0) }
    } else {
        if hovered {
            p.rect_filled(r, corners, t.hover);
        } else if sep {
            p.vline(r.max.x, r.y_range().shrink(7.0), egui::Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color));
        }
        if hovered { ui.visuals().text_color() } else { ui.visuals().weak_text_color() }
    };
    let icon_r = egui::Rect::from_min_size(egui::pos2(r.min.x + pad, r.center().y - 8.0), Vec2::splat(16.0));
    icons::doc(p, icon_r, icon_of(icon));
    p.galley_with_override_text_color(egui::pos2(icon_r.max.x + gap, r.center().y - galley.size().y / 2.0), galley, ink);
    if let Some(xresp) = xresp.as_ref().filter(|_| on || hovered) {
        if xresp.hovered() {
            p.circle_filled(xr.center(), x / 2.0, if on { ink.gamma_multiply(0.15) } else { t.hover.gamma_multiply(1.6) });
        }
        let (c, d) = (xr.center(), 3.5);
        let stroke = egui::Stroke::new(1.2, if xresp.hovered() { ink } else { ink.gamma_multiply(0.7) });
        p.line_segment([c + egui::vec2(-d, -d), c + egui::vec2(d, d)], stroke);
        p.line_segment([c + egui::vec2(-d, d), c + egui::vec2(d, -d)], stroke);
    }
    let closed = xresp.is_some_and(|x| x.clicked()) || (close && resp.middle_clicked());
    let shown = resp.clicked() && !closed;
    (resp, shown, closed)
}

/// A document in a grouped tab's list: icon, name and close button. Returns (shown, closed).
fn row(ui: &mut Ui, icon: &str, name: &str, on: bool) -> (bool, bool) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
    icons::doc(ui.painter(), r, icon_of(icon));
    let shown = ui.selectable_label(on, name).clicked();
    let closed = ui.add(egui::Button::new("x").small().frame(false)).on_hover_text("Close (the project keeps the document)").clicked();
    (shown, closed)
}

/// The height of a document tab.
const TAB_HEIGHT: f32 = 28.0;

/// The icon file for a document type; part editor documents use the library icon.
fn icon_of(ty: &str) -> &str {
    match ty {
        "symbol" | "footprint" => "library",
        "drc" => "rules",
        _ => ty,
    }
}

impl Shell {
    /// The document type of the tab at `i` (a key of [`TYPES`]).
    fn dt_type(&self, i: usize) -> &'static str {
        let d = &self.docs[i];
        if self.oj_is(i) {
            return "outjob";
        }
        if self.dr_is(i) {
            return "drc";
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

    pub(super) fn update_document_changes(&mut self) {
        let revision = self.session.document_change_revision();
        if self.document_change_revision != Some(revision) {
            self.document_changes = self.session.document_changes();
            self.document_change_revision = Some(revision);
        }
    }

    pub(super) fn document_changed(&self, kind: DocKind, index: usize) -> bool {
        if index >= PART_DOC {
            return self.document_changes.parts.get(index - PART_DOC).is_some_and(|&(symbol, footprint)| {
                if kind == DocKind::Schematic { symbol } else { footprint }
            });
        }
        match kind {
            DocKind::Schematic => self.document_changes.sheets.get(index),
            DocKind::Pcb => self.document_changes.boards.get(index),
        }.copied().unwrap_or(false)
    }

    /// The strip of document tabs above the editor; the tabs stand on its bottom edge.
    pub(super) fn doc_tab_strip(&mut self, ui: &mut Ui) {
        self.update_document_changes();
        let frame = egui::Frame::side_top_panel(ui.style()).inner_margin(egui::Margin { left: 6, right: 6, top: 4, bottom: 0 });
        egui::Panel::top("doc_tabs").frame(frame).show_separator_line(false).show(ui, |ui| self.doc_tabs(ui));
    }

    /// The colour of the active document's editor, which its tab takes.
    fn dt_fill(&self) -> Color32 {
        match (self.docs.get(self.active).map(|d| d.kind), self.oj_is(self.active) || self.gv_is(self.active) || self.dr_is(self.active)) {
            (Some(DocKind::Schematic), false) => Color32::from_gray(0xD8),
            (Some(DocKind::Pcb), false) => Color32::from_gray(0x1C),
            _ => solidcraft_theme::Tokens::get().file_background,
        }
    }

    fn doc_tabs(&mut self, ui: &mut Ui) {
        let mut act = None;
        let fill = self.dt_fill();
        ui.horizontal(|ui| {
            self.home_tab(ui);
            if !self.pn_none_open() {
                let on = |i: usize| i == self.active && !self.home.active;
                let types: Vec<&str> = (0..self.docs.len()).map(|i| self.dt_type(i)).collect();
                ui.spacing_mut().item_spacing.x = 0.0;
                // Each tab is its padding, icon, name and close button.
                let font = egui::TextStyle::Button.resolve(ui.style());
                let labels: Vec<_> = self.docs.iter().map(|doc| {
                    if self.document_changed(doc.kind, doc.index) { format!("{} *", doc.name) } else { doc.name.clone() }
                }).collect();
                let width: f32 = labels.iter().map(|name| 64.0 + ui.painter().layout_no_wrap(name.clone(), font.clone(), Color32::WHITE).size().x).sum();
                let mut pick = |(_, shown, closed): (egui::Response, bool, bool), i: usize| {
                    if closed {
                        act = Some(Act::Close(i));
                    } else if shown {
                        act = Some(Act::Show(i));
                    }
                };
                // Leave room for the variant list at the end of the row.
                if width <= ui.available_width() - 160.0 {
                    for (i, name) in labels.iter().enumerate() {
                        let sep = !on(i) && !(i + 1 < self.docs.len() && on(i + 1));
                        pick(tab(ui, types[i], name, on(i), fill, true, sep), i);
                    }
                } else {
                    if let Some(name) = labels.get(self.active).filter(|_| !self.home.active) {
                        pick(tab(ui, types[self.active], name, true, fill, true, false), self.active);
                    }
                    for (ty, label) in TYPES {
                        let of: Vec<usize> = (0..self.docs.len()).filter(|&i| types[i] == ty).collect();
                        if of.is_empty() {
                            continue;
                        }
                        let dirty = of.iter().any(|&i| self.document_changed(self.docs[i].kind, self.docs[i].index));
                        let marker = if dirty { " *" } else { "" };
                        let (resp, ..) = tab(ui, ty, &format!("{label} ({}){marker} \u{25BE}", of.len()), false, fill, false, true);
                        let resp = resp.on_hover_text(format!("{} open {label} documents", of.len()));
                        egui::Popup::menu(&resp).show(|ui| {
                            for &i in &of {
                                ui.horizontal(|ui| match row(ui, ty, &labels[i], on(i)) {
                                    (_, true) => act = Some(Act::Close(i)),
                                    (true, _) => act = Some(Act::Show(i)),
                                    _ => {}
                                });
                            }
                            if act.is_some() {
                                ui.close();
                            }
                        });
                    }
                }
                ui.spacing_mut().item_spacing.x = 8.0;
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
        } else if self.dr_is(i) {
            self.dr_close(i);
        } else if index >= PART_DOC {
            self.active = i;
            self.dispatch("part.close");
        } else {
            self.pn_close_doc(kind, index);
        }
        if self.pn_none_open() {
            self.home_show();
        }
    }

    /// Window menu and close shortcuts: close the active document, or all of them.
    pub(super) fn dt_command(&mut self, command: &str) -> bool {
        match command {
            "window.close_document" => {
                if !self.home.active && !self.pn_none_open() {
                    self.dt_close(self.active);
                }
            }
            "app.close_all_documents" | "window.close_all_documents" => {
                super::outjob_doc::close_all();
                super::gerber_doc::close_all();
                self.check_reports.clear();
                self.pn_close_all();
                self.home_show();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_survives_closing_documents() {
        let mut shell = Shell::new(&egui::Context::default(), None);
        shell.home_show();
        let open = shell.docs.len();
        assert!(!shell.pn_none_open());
        assert!(shell.dt_command("window.close_document"));
        assert!(shell.home.active);
        assert_eq!(shell.docs.len(), open);

        shell.home.active = false;
        for _ in 0..open {
            assert!(shell.dt_command("window.close_document"));
            if shell.home.active {
                break;
            }
        }
        assert!(shell.home.active);
        assert!(shell.pn_none_open());

        let mut shell = Shell::new(&egui::Context::default(), None);
        shell.home.active = false;
        shell.dispatch("app.close_all_documents");
        assert!(shell.home.active);
        assert!(shell.pn_none_open());
    }
}
