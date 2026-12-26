//! Search in the Projects panel: the placed parts and nets whose name holds the text, and going to one.

use crate::shell::{DocKind, Shell};
use coppercraft_model::Project;
use super::navigator::Nav;
use serde_json::json;

/// Rows listed for parts and for nets; more text narrows them.
const MOST: usize = 50;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Go {
    Sheet { sheet: usize, ids: Vec<u64> },
    BoardPart { board: usize, designator: String },
    BoardNet { board: usize, net: String },
}

pub(super) struct Hit {
    pub net: bool,
    pub name: String,
    /// A part's value, or where a net or board part is.
    pub note: String,
    pub go: Go,
}

/// Whether `text` holds `want` (already lower case).
pub(super) fn holds(text: &str, want: &str) -> bool {
    text.to_lowercase().contains(want)
}

/// The parts, then the nets, that match `want` (lower case). `nav` is what `project.navigator`
/// returned; what is only on a board (one imported without its schematic) comes from the board.
fn find(nav: &Nav, project: &Project, want: &str) -> Vec<Hit> {
    let (mut parts, mut nets) = (vec![], vec![]);
    for c in nav.components.iter().filter(|c| holds(&c.designator, want) || holds(&c.comment, want)) {
        parts.push(Hit { net: false, name: c.designator.clone(), note: c.comment.clone(), go: Go::Sheet { sheet: c.sheet, ids: vec![c.id] } });
    }
    for n in nav.nets.iter().filter(|n| holds(&n.name, want)) {
        if let Some(sheet) = n.items.first().map(|i| i.sheet) {
            let ids = n.items.iter().filter(|i| i.sheet == sheet).map(|i| i.id).collect();
            nets.push(Hit { net: true, name: n.name.clone(), note: project.sheets.get(sheet).map(|s| s.name.clone()).unwrap_or_default(), go: Go::Sheet { sheet, ids } });
        }
    }
    for (board, b) in project.boards.iter().enumerate() {
        for c in b.components.iter().filter(|c| holds(&c.designator, want)) {
            if !parts.iter().any(|h| h.name == c.designator) {
                parts.push(Hit { net: false, name: c.designator.clone(), note: b.name.clone(), go: Go::BoardPart { board, designator: c.designator.clone() } });
            }
        }
        for n in b.nets.iter().filter(|n| holds(&n.name, want)) {
            if !nets.iter().any(|h| h.name == n.name) {
                nets.push(Hit { net: true, name: n.name.clone(), note: b.name.clone(), go: Go::BoardNet { board, net: n.name.clone() } });
            }
        }
    }
    parts.truncate(MOST);
    nets.truncate(MOST);
    parts.into_iter().chain(nets).collect()
}

impl Shell {
    /// Search again if the text or the design changed since the last frame.
    pub(super) fn pn_find(&mut self, want: &str) {
        let key = (self.session.edits, want.to_string());
        if want.is_empty() || self.pn.found.as_ref().is_some_and(|f| f.0 == key) {
            return;
        }
        // A schematic that does not compile still leaves the board to search.
        let nav = self.pn_nav(0).unwrap_or_default();
        self.pn.found = Some((key, find(&nav, &self.session.project, want)));
    }

    /// Open the document a hit is in, select it and zoom to it.
    pub(super) fn pn_find_go(&mut self, go: Go) {
        match go {
            Go::Sheet { sheet, ids } => self.nav_go(sheet, ids, true, true),
            Go::BoardPart { board, designator } => {
                self.pn_open_doc(DocKind::Pcb, board);
                self.be.jump = designator;
                self.be_jump();
            }
            Go::BoardNet { board, net } => {
                self.pn_open_doc(DocKind::Pcb, board);
                let _ = self.session.run("pcb.select.net", json!({"board": board, "net": net}));
                self.set_net_hl(Some(net));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use coppercraft_engine::Sel;

    #[test]
    fn search_finds_placed_parts_and_nets_and_goes_to_them() {
        let mut s = Shell::new(&egui::Context::default(), None);
        s.session = crate::shell::new_project::session_from(&crate::shell::new_project::script(include_str!("../../../../../examples/led-board/design.json"))).unwrap();
        s.rebuild_docs();
        s.pn_find("vin");
        let hits = &s.pn.found.as_ref().unwrap().1;
        assert_eq!(hits.iter().map(|h| (h.net, h.name.as_str())).collect::<Vec<_>>(), [(true, "VIN")]);
        s.pn_find("r1");
        let hits = &s.pn.found.as_ref().unwrap().1;
        assert_eq!((hits[0].net, hits[0].name.as_str(), hits[0].note.as_str()), (false, "R1", "1k"));
        let go = hits[0].go.clone();
        s.pn_find_go(go);
        assert!(matches!(s.session.selection.as_slice(), [Sel::Sheet { sheet: 0, .. }]));

        // With no schematic, the same names come from the board.
        let hits = find(&Nav::default(), &s.session.project, "r1");
        assert_eq!(hits[0].go, Go::BoardPart { board: 0, designator: "R1".into() });
        s.pn_find_go(hits[0].go.clone());
        assert!(matches!(s.session.selection.as_slice(), [Sel::Board { board: 0, .. }]));
        assert_eq!(find(&Nav::default(), &s.session.project, "vin")[0].go, Go::BoardNet { board: 0, net: "VIN".into() });
    }
}
