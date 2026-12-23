//! Paste on a sheet, as Altium's: the copied objects follow the cursor as a ghost, keeping their
//! places relative to each other and to the grid, until a click puts them all down as one
//! `edit.paste` (one undo step). Esc or a right click leaves with nothing changed.

use super::super::tools::{Tool, snap};
use super::super::{DocKind, Shell, viewcmds};
use crate::view;
use coppercraft_model::geom::{Point, pt};
use coppercraft_model::sch;
use serde_json::Value;

/// The clipboard's reference point (the middle of the copy): {x, y} from edit.copy, or [x, y]
/// once a reference click set it.
pub fn clip_at(clip: &Value) -> Point {
    let n = |v: &Value| v.as_i64().unwrap_or(0);
    match &clip["at"] {
        Value::Array(a) if a.len() == 2 => pt(n(&a[0]), n(&a[1])),
        v => pt(n(&v["x"]), n(&v["y"])),
    }
}

/// Where edit.paste should put the clipboard's middle so that the copy moves by whole grid steps
/// when the cursor is at `at` (snapped here too): the middle of a copy is rarely on the grid, but
/// its objects are.
pub fn grid_paste_point(clip: &Value, at: Point) -> Point {
    let (mid, step) = (clip_at(clip), viewcmds::sheet_step());
    snap(at, step) + (mid - snap(mid, step))
}

/// The ghost of the clipboard being pasted, and what it was built from.
pub struct Ghost {
    clip: Value,
    sheet: usize,
    /// Whether the parts keep their designators, as the paste will.
    keep: bool,
    view: view::SheetGhost,
}

impl Shell {
    /// Build the paste ghost for the clipboard in hand on this sheet, or drop it when not pasting.
    pub(in crate::shell) fn paste_ghost_sync(&mut self) {
        let (Tool::Paste { clip }, Some(sheet)) = (&self.tool, self.sheet_index()) else {
            self.st.paste_ghost = None;
            return;
        };
        let keep = self.paste_keeps_designators(clip);
        if clip["kind"] != "sheet" || self.st.paste_ghost.as_ref().is_some_and(|g| g.sheet == sheet && g.clip == *clip && g.keep == keep) {
            return;
        }
        let mut items: Vec<sch::Item> = serde_json::from_value(clip["sheet_items"].clone()).unwrap_or_default();
        // Show the designators the paste will give: R7 becomes R? unless the paste keeps them.
        for it in &mut items {
            if let sch::Kind::Component(c) = &mut it.kind
                && !keep
            {
                c.designator = coppercraft_engine::commands::unannotated(&c.designator);
            }
        }
        let font = self.session.project.sheets.get(sheet).map(|s| s.system_font.clone()).unwrap_or_default();
        self.st.paste_ghost = Some(Ghost { clip: clip.clone(), sheet, keep, view: view::SheetGhost::new(items, font) });
    }

    /// Draw the paste ghost with the cursor at `at` (on the grid). False when there is none.
    pub(in crate::shell) fn paste_ghost_draw(&self, p: &egui::Painter, xf: &view::Xf, clip: &Value, at: Point) -> bool {
        let Some(g) = self.st.paste_ghost.as_ref().filter(|g| self.kind() == DocKind::Schematic && g.clip == *clip) else { return false };
        g.view.draw(p, xf, grid_paste_point(clip, at) - clip_at(clip));
        true
    }

    /// The number of objects in the paste ghost, for tests.
    #[cfg(test)]
    pub(in crate::shell) fn paste_ghost_len(&self) -> Option<usize> {
        self.st.paste_ghost.as_ref().map(|g| g.view.len())
    }

    /// The designators the paste ghost shows, for tests.
    #[cfg(test)]
    pub(in crate::shell) fn paste_ghost_designators(&self) -> Vec<String> {
        self.st.paste_ghost.as_ref().map(|g| g.view.designators()).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::tools::Click;
    use coppercraft_engine::Sel;
    use coppercraft_model::geom::mil;
    use serde_json::json;

    /// A part, a wire from its pin and a net label on sheet 0 of two, all selected.
    fn shell() -> Shell {
        let mut s = coppercraft_engine::session();
        for name in ["Main", "Other"] {
            s.run("sch.sheet.add", json!({"name": name})).unwrap();
        }
        s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["1000mil", "2000mil"], "designator": "R1"})).unwrap();
        s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["2000mil", "2000mil"], "designator": "R2"})).unwrap();
        s.run("sch.connect", json!({"from": "R1.2", "to": "R2.1"})).unwrap();
        s.run("sch.place.net_label", json!({"sheet": 0, "at": ["1500mil", "2000mil"], "text": "MID"})).unwrap();
        let all: Vec<Sel> = s.project.sheets[0].items.iter().map(|i| Sel::Sheet { sheet: 0, id: i.id.0 }).collect();
        s.run("edit.select", json!({"items": all})).unwrap();
        let mut shell = Shell::new(&egui::Context::default(), None);
        shell.np_use(s, String::new());
        shell.pn_open_doc(DocKind::Schematic, 0);
        shell
    }

    fn sorted_points(sheet: &sch::Sheet, ids: &[u64]) -> Vec<(i64, i64)> {
        let mut v: Vec<(i64, i64)> = sheet.items.iter().filter(|i| ids.is_empty() || ids.contains(&i.id.0)).filter_map(|i| match &i.kind {
            sch::Kind::Component(c) => Some((c.placement.at.x, c.placement.at.y)),
            sch::Kind::NetLabel(l) => Some((l.at.x, l.at.y)),
            sch::Kind::Wire { points, .. } => points.first().map(|q| (q.x, q.y)),
            _ => None,
        }).collect();
        v.sort();
        v
    }

    #[test]
    fn paste_follows_the_grid_and_lands_as_one_undo_step() {
        let mut s = shell();
        let before = sorted_points(&s.session.project.sheets[0], &[]);
        s.dispatch("edit.copy");
        s.dispatch("edit.paste");
        assert!(matches!(s.tool, Tool::Paste { .. }));
        s.paste_ghost_sync();
        assert_eq!(s.paste_ghost_len(), Some(s.session.project.sheets[0].items.len()), "the ghost holds every copied object");

        // Esc leaves the tool and changes nothing.
        let (edits, count) = (s.session.edits, s.session.project.sheets[0].items.len());
        s.dispatch("app.cancel");
        assert_eq!(s.tool, Tool::Select);
        s.paste_ghost_sync();
        assert_eq!(s.paste_ghost_len(), None);
        assert_eq!((s.session.edits, s.session.project.sheets[0].items.len()), (edits, count));

        // A click (on the grid) puts every object down, 3000 mil up, still on the grid.
        s.dispatch("edit.paste");
        let mid = match &s.tool { Tool::Paste { clip } => clip_at(clip), _ => unreachable!() };
        let target = snap(mid, viewcmds::sheet_step()) + pt(0, mil(3000.0));
        s.tool_click(target, Click::Left, mil(5.0));
        assert_eq!(s.tool, Tool::Select);
        assert_eq!(s.session.project.sheets[0].items.len(), count * 2);
        let pasted: Vec<u64> = s.session.selection.iter().map(|x| match *x { Sel::Sheet { id, .. } => id, _ => 0 }).collect();
        let moved: Vec<(i64, i64)> = before.iter().map(|&(x, y)| (x, y + mil(3000.0))).collect();
        assert_eq!(sorted_points(&s.session.project.sheets[0], &pasted), moved, "relative places kept, moved by whole grid steps");
        s.dispatch("edit.undo");
        assert_eq!(s.session.project.sheets[0].items.len(), count, "one undo takes the whole paste back");
    }

    #[test]
    fn paste_onto_another_sheet_keeps_wires_and_parts() {
        let mut s = shell();
        let before = sorted_points(&s.session.project.sheets[0], &[]);
        s.dispatch("edit.copy");
        s.pn_open_doc(DocKind::Schematic, 1);
        assert_eq!(s.sheet_index(), Some(1));
        s.dispatch("edit.paste");
        s.paste_ghost_sync();
        assert!(s.paste_ghost_len().is_some_and(|n| n > 0));
        // Designators are kept by default (Preferences can reset them to R?).
        assert_eq!(s.paste_ghost_designators(), ["R1", "R2"], "the ghost shows the designators the paste gives");
        let mid = match &s.tool { Tool::Paste { clip } => clip_at(clip), _ => unreachable!() };
        s.tool_click(snap(mid, viewcmds::sheet_step()), Click::Left, mil(5.0));
        let other = &s.session.project.sheets[1];
        assert!(other.items.iter().any(|i| matches!(i.kind, sch::Kind::Wire { .. })));
        assert!(other.items.iter().any(|i| matches!(i.kind, sch::Kind::Component(_))));
        assert_eq!(sorted_points(other, &[]), before, "pasted in the same place on the other sheet");
        assert_eq!(s.session.project.sheets[0].items.len(), before.len(), "the source sheet is untouched");
    }
}
