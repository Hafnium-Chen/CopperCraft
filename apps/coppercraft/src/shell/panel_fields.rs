//! The not-yet-built fields of every panel and dialog, from `ui/panel_fields.txt` (Altium's
//! sections and fields in Altium's order). A panel calls [`draw`] with its kind after its own
//! fields; each unbuilt field shows greyed with a Soon pill. Flip a `-` to `+` in the file when the
//! field lands.

use super::soon;
use super::{DocKind, Shell};
use cf_engine::Sel;
use cf_model::{pcb, sch};
use std::sync::OnceLock;

/// Every kind the data file may name.
pub const KINDS: &[&str] = &[
    "sch.document", "sch.component", "sch.wire", "sch.net_label", "sch.port", "sch.power_port", "sch.sheet_symbol", "sch.sheet_entry", "sch.text",
    "pcb.board", "pcb.component", "pcb.track", "pcb.arc", "pcb.via", "pcb.pad", "pcb.polygon", "pcb.region", "pcb.text",
    "panel.projects", "panel.messages", "panel.navigator", "panel.components", "panel.pcb", "panel.pcb_filter", "panel.layer_stack_manager",
    "prefs.general", "prefs.autosave", "prefs.keys", "prefs.schematic", "prefs.pcb",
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

/// The soon fields of a list-style panel in one header, closed by default, so they never crowd the panel.
pub fn draw_collapsed(ui: &mut egui::Ui, kind: &str) {
    let Some(k) = kinds().iter().find(|k| k.name == kind) else { return };
    let n = k.sections.iter().flat_map(|s| &s.1).filter(|f| !f.1).count();
    if n == 0 {
        return;
    }
    egui::CollapsingHeader::new(egui::RichText::new(format!("Coming soon ({n})")).color(solidcraft_theme::Tokens::get().form_dim)).id_salt(("soon", kind)).default_open(false).show(ui, |ui| draw(ui, kind));
}

impl Shell {
    /// The Properties kind for what is selected: one object, else the document or board.
    pub(super) fn properties_kind(&self) -> Option<&'static str> {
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
            "view.panel.layer_stack_manager" => Some("panel.layer_stack_manager"),
            _ => None,
        };
        match kind {
            Some(k) if k.starts_with("panel.") => {
                if top {
                    draw_collapsed(ui, k);
                }
            }
            // The board's own fields draw their Soon rows in place (board_props).
            Some("pcb.board") => {}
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
