//! The not-yet-built fields of every panel and dialog, from `ui/panel_fields.txt` (Altium's
//! sections and fields in Altium's order). A panel calls [`draw`] with its kind after its own
//! fields; each unbuilt field shows greyed with a Soon pill. Flip a `-` to `+` in the file when the
//! field lands.

use super::soon;
use super::{DocKind, Shell};
use coppercraft_engine::Sel;
use coppercraft_model::{pcb, sch};
use std::sync::OnceLock;

/// Every kind the data file may name.
#[cfg(test)]
pub const KINDS: &[&str] = &[
    "sch.document", "sch.component", "sch.wire", "sch.net_label", "sch.port", "sch.power_port", "sch.sheet_symbol", "sch.sheet_entry", "sch.text",
    "pcb.board", "pcb.component", "pcb.track", "pcb.arc", "pcb.via", "pcb.pad", "pcb.polygon", "pcb.region", "pcb.text",
    "panel.projects", "panel.messages", "panel.navigator", "panel.components", "panel.pcb", "panel.pcb_filter", "panel.sch_filter", "panel.layer_stack_manager",
    "prefs.general", "prefs.autosave", "prefs.keys", "prefs.pcb",
    "prefs.schematic.general", "prefs.schematic.graphical_editing", "prefs.schematic.compiler", "prefs.schematic.autofocus",
    "prefs.schematic.library_autozoom", "prefs.schematic.grids", "prefs.schematic.break_wire", "prefs.schematic.defaults",
];

/// One kind: sections of (field, built).
pub struct Kind {
    pub name: String,
    pub sections: Vec<(String, Vec<(String, bool)>)>,
}

pub fn parse(src: &str) -> Result<Vec<Kind>, String> {
    let mut out: Vec<Kind> = vec![];
    for (n, line) in src.lines().enumerate() {
        let line = line.trim();
        let at = || format!("panel_fields.txt line {}", n + 1);
        if line.is_empty() {
            continue;
        }
        if let Some(name) = line.strip_prefix('[') {
            let name = name.strip_suffix(']').ok_or_else(|| format!("{}: missing ]", at()))?;
            out.push(Kind { name: name.into(), sections: vec![] });
        } else if let Some(title) = line.strip_prefix("# ") {
            // "# " followed by text is a section only inside a kind; before the first kind it is a comment.
            if let Some(k) = out.last_mut() {
                k.sections.push((title.into(), vec![]));
            }
        } else if line.starts_with('#') {
        } else if let Some((mark, label)) = line.split_once(' ').filter(|(m, _)| *m == "+" || *m == "-") {
            let k = out.last_mut().ok_or_else(|| format!("{}: field before any [kind]", at()))?;
            if k.sections.is_empty() {
                k.sections.push((String::new(), vec![]));
            }
            k.sections.last_mut().unwrap().1.push((label.trim().into(), mark == "+"));
        } else {
            return Err(format!("{}: expected [kind], # Section, + Field or - Field, got `{line}`", at()));
        }
    }
    Ok(out)
}

fn kinds() -> &'static [Kind] {
    static K: OnceLock<Vec<Kind>> = OnceLock::new();
    K.get_or_init(|| parse(include_str!("../../ui/panel_fields.txt")).unwrap_or_default())
}

/// One kind's sections and fields, for a panel that draws them itself in order.
pub fn kind(name: &str) -> Option<&'static Kind> {
    kinds().iter().find(|k| k.name == name)
}

/// Draw the soon fields of `kind` (a name in [`KINDS`]).
pub fn draw(ui: &mut egui::Ui, kind: &str) {
    let Some(k) = kinds().iter().find(|k| k.name == kind) else { return };
    for (title, fields) in &k.sections {
        if fields.iter().all(|f| f.1) {
            continue;
        }
        ui.add_space(2.0);
        if !title.is_empty() {
            soon::section(ui, title);
        }
        for (label, _) in fields.iter().filter(|f| !f.1) {
            soon::field_row(ui, label);
        }
    }
}

/// Section titles that Altium shows as the panel's toolbar row.
fn is_toolbar(title: &str) -> bool {
    matches!(title, "Toolbar" | "Search" | "View" | "Find Items Matching" | "Stackup")
}

/// One unbuilt toolbar control, Altium style: a disabled icon button with a tiny Soon dot and the
/// name as its tooltip. A search control is drawn as a greyed search field.
fn soon_button(ui: &mut egui::Ui, label: &str) {
    let t = solidcraft_theme::Tokens::get();
    let lower = label.to_lowercase();
    let search = lower == "search";
    let w = if search { 96.0 } else { 22.0 };
    let (r, resp) = ui.allocate_exact_size(egui::vec2(w, 22.0), egui::Sense::hover());
    let stroke = egui::Stroke::new(1.2, t.form_dim);
    let line = ui.visuals().widgets.noninteractive.bg_stroke.color;
    let p = ui.painter();
    let glyph = |c: egui::Pos2, p: &egui::Painter| {
        if lower.contains("search") {
            p.circle_stroke(c + egui::vec2(-1.5, -1.5), 4.0, stroke);
            p.line_segment([c + egui::vec2(1.5, 1.5), c + egui::vec2(5.0, 5.0)], stroke);
        } else if lower.contains("filter") {
            let pts = vec![c + egui::vec2(-5.5, -4.5), c + egui::vec2(5.5, -4.5), c + egui::vec2(1.0, 0.5), c + egui::vec2(1.0, 5.0), c + egui::vec2(-1.0, 3.5), c + egui::vec2(-1.0, 0.5)];
            p.add(egui::Shape::closed_line(pts, stroke));
        } else if lower.contains("workspace") {
            p.circle_stroke(c + egui::vec2(0.0, -2.5), 2.8, stroke);
            p.add(egui::Shape::closed_line(vec![c + egui::vec2(-5.0, 5.0), c + egui::vec2(-4.0, 1.0), c + egui::vec2(4.0, 1.0), c + egui::vec2(5.0, 5.0)], stroke));
        } else {
            p.rect_stroke(egui::Rect::from_center_size(c, egui::vec2(10.0, 10.0)), 2.0, stroke, egui::StrokeKind::Inside);
        }
    };
    if search {
        p.rect_stroke(r, t.radius_sm, egui::Stroke::new(1.0, line), egui::StrokeKind::Inside);
        glyph(egui::pos2(r.left() + 12.0, r.center().y), p);
        p.text(egui::pos2(r.left() + 24.0, r.center().y), egui::Align2::LEFT_CENTER, "Search", egui::FontId::proportional(t.font_label), t.form_dim);
    } else {
        glyph(r.center(), p);
    }
    p.circle_filled(egui::pos2(r.right() - 3.0, r.top() + 3.5), 2.2, t.accent);
    resp.on_hover_text(format!("{label}: coming soon"));
}

/// The soon controls of a list-style panel where Altium has them: its toolbar row (first section)
/// as disabled buttons with Soon badges, and every other section in the panel menu (three bars) at the row end.
/// `skip` names sections drawn elsewhere (the Projects tree's go in the right-click menu).
pub fn draw_toolbar(ui: &mut egui::Ui, kind: &str, skip: &[&str]) {
    let Some(k) = kinds().iter().find(|k| k.name == kind) else { return };
    let soon_of = |s: &&(String, Vec<(String, bool)>)| !skip.contains(&s.0.as_str()) && s.1.iter().any(|f| !f.1);
    let secs: Vec<&(String, Vec<(String, bool)>)> = k.sections.iter().filter(soon_of).collect();
    if secs.is_empty() {
        return;
    }
    let (bar, rest) = if is_toolbar(&secs[0].0) { (Some(secs[0]), &secs[1..]) } else { (None, &secs[..]) };
    let t = solidcraft_theme::Tokens::get();
    ui.horizontal_wrapped(|ui| {
        if let Some(b) = bar {
            for (label, _) in b.1.iter().filter(|f| !f.1) {
                soon_button(ui, label);
            }
        }
        if !rest.is_empty() {
            // Altium's panel menu: three bars at the right of the toolbar.
            let (r, resp) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), egui::Sense::click());
            let ink = if resp.hovered() { t.form_ink } else { t.form_dim };
            for dy in [-4.0, 0.0, 4.0] {
                ui.painter().line_segment([egui::pos2(r.center().x - 6.0, r.center().y + dy), egui::pos2(r.center().x + 6.0, r.center().y + dy)], egui::Stroke::new(1.5, ink));
            }
            egui::Popup::menu(&resp.on_hover_text("Panel menu")).show(|ui| {
                let w = rest.iter().flat_map(|s| &s.1).filter(|f| !f.1).map(|f| soon::row_width(ui, &f.0, None, false)).fold(160.0, f32::max);
                for (title, fields) in rest {
                    if !title.is_empty() {
                        ui.label(egui::RichText::new(title).strong().color(t.form_dim));
                    }
                    for (label, _) in fields.iter().filter(|f| !f.1) {
                        soon::menu_row(ui, w, None, label, None, None, false);
                    }
                }
            });
        }
    });
}

/// The unbuilt entries of one section of a panel, for a context menu: `(label)` each.
pub fn soon_entries(kind: &str, section: &str) -> Vec<&'static str> {
    let Some(k) = kinds().iter().find(|k| k.name == kind) else { return vec![] };
    k.sections.iter().filter(|s| s.0 == section).flat_map(|s| &s.1).filter(|f| !f.1).map(|f| f.0.as_str()).collect()
}

impl Shell {
    /// The Properties kind for what is selected: one object, else the document or board.
    pub(super) fn properties_kind(&self) -> Option<&'static str> {
        // An Output Job tab has no sheet or board options: Properties shows its selected output.
        if self.oj_is(self.active) {
            return None;
        }
        if self.has_picked_text() {
            return None;
        }
        if self.selected_sheet_entry().is_some() {
            return Some("sch.sheet_entry");
        }
        let p = &self.session.project;
        match self.session.selection.as_slice() {
            [] => Some(if self.kind() == DocKind::Schematic { "sch.document" } else { "pcb.board" }),
            [Sel::Sheet { sheet, id }] => p.sheets.get(*sheet)?.items.iter().find(|i| i.id.0 == *id).and_then(|i| match &i.kind {
                sch::Kind::Component(_) => Some("sch.component"),
                sch::Kind::Wire { .. } => Some("sch.wire"),
                sch::Kind::NetLabel(_) => Some("sch.net_label"),
                sch::Kind::Port(_) => Some("sch.port"),
                sch::Kind::PowerPort(_) => Some("sch.power_port"),
                sch::Kind::SheetSymbol(_) => Some("sch.sheet_symbol"),
                sch::Kind::Text(_) | sch::Kind::TextFrame(_) => Some("sch.text"),
                _ => None,
            }),
            [Sel::Board { board, id }] => {
                let b = p.boards.get(*board)?;
                if b.components.iter().any(|c| c.id.0 == *id) {
                    return Some("pcb.component");
                }
                b.items.iter().find(|i| i.id.0 == *id).and_then(|i| match &i.kind {
                    pcb::Kind::Track { .. } => Some("pcb.track"),
                    pcb::Kind::Arc { .. } => Some("pcb.arc"),
                    pcb::Kind::Via(_) => Some("pcb.via"),
                    pcb::Kind::Pad(_) => Some("pcb.pad"),
                    pcb::Kind::Pour(_) => Some("pcb.polygon"),
                    pcb::Kind::Region { .. } | pcb::Kind::Fill { .. } => Some("pcb.region"),
                    pcb::Kind::Text(_) => Some("pcb.text"),
                    pcb::Kind::Dimension(_) => None,
                })
            }
            _ => None,
        }
    }

    /// Soon fields under a docked panel, by its command id.
    pub(super) fn soon_fields(&self, ui: &mut egui::Ui, panel: &str, top: bool) {
        let kind = match panel {
            "view.panel.properties" if self.tool == super::tools::Tool::Select && self.st.tool.is_none() => self.properties_kind(),
            "view.panel.projects" => Some("panel.projects"),
            "view.panel.messages" => Some("panel.messages"),
            "view.panel.navigator" => Some("panel.navigator"),
            "view.panel.components" => Some("panel.components"),
            "view.panel.pcb" => Some("panel.pcb"),
            "view.panel.pcb_filter" => Some("panel.pcb_filter"),
            "view.panel.sch_filter" => Some("panel.sch_filter"),
            _ => None,
        };
        match kind {
            Some(k) if k.starts_with("panel.") => {
                if top {
                    draw_toolbar(ui, k, &["Project Tree"]);
                }
            }
            // These draw their Soon rows themselves (board_props, sheet_panel).
            Some("pcb.board" | "sch.document") => {}
            Some(k) if !top => draw(ui, k),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_data_file_parses_and_names_known_kinds() {
        let all = parse(include_str!("../../ui/panel_fields.txt")).expect("parses");
        for k in &all {
            assert!(KINDS.contains(&k.name.as_str()), "unknown kind {}", k.name);
            assert!(k.sections.iter().any(|s| !s.1.is_empty()), "{} has no fields", k.name);
        }
        for k in KINDS {
            assert_eq!(all.iter().filter(|x| x.name == *k).count(), 1, "{k} must appear exactly once");
        }
        assert!(all.iter().flat_map(|k| &k.sections).flat_map(|s| &s.1).any(|f| !f.1), "some soon field");
    }

    #[test]
    fn bad_lines_are_refused() {
        assert!(parse("[a]\n* x\n").is_err());
        assert!(parse("- x\n").is_err());
    }
}
