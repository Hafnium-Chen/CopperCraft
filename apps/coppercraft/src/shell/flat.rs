//! Boards as they are drawn: every copy of a panel's Embedded Board Arrays stamped in, and the
//! values in board text (`{Rev}`) filled in. 2D, the tiles and 3D ask for the board every frame, so
//! it is kept until a board of the project, or a value it shows, changes.

use coppercraft_model::frame::Fields;
use coppercraft_model::{Project, Shared, panel, pcb::Board};
use egui::{Color32, Rect, pos2};

/// Boards as drawn, by board index.
#[derive(Default)]
pub(super) struct Flats {
    kept: std::collections::HashMap<usize, Kept>,
    /// How often a value changed with no edit: a save dates the board, a commit gives it a revision.
    renewed: u64,
}

struct Kept {
    /// The boards it was made from.
    from: Vec<Shared<Board>>,
    /// What its text could show then; none when no text shows a value.
    values: Option<Fields>,
    flat: Flat,
}

/// A board to draw: with its copies stamped in, or bare with why they cannot be.
#[derive(Clone)]
pub(super) struct Flat {
    pub board: Shared<Board>,
    pub refused: Option<String>,
}

impl Flats {
    /// Board `i` of `project` as it is drawn (a plain board whose text shows no values is itself).
    pub fn get(&mut self, project: &Project, i: usize) -> Option<Flat> {
        let board = project.boards.get(i)?;
        // A changed board is a new copy: the kept ones hold theirs.
        if let Some(k) = self.kept.get(&i).filter(|k| k.from.len() == project.boards.len() && k.from.iter().zip(&project.boards).all(|(a, b)| Shared::same(a, b))) {
            if k.values.as_ref().is_none_or(|v| *v == Fields::of_board(project, i)) {
                return Some(k.flat.clone());
            }
            self.renewed += 1;
        }
        let flat = match panel::shown(project, i) {
            Ok(std::borrow::Cow::Borrowed(_)) => Flat { board: board.clone(), refused: None },
            Ok(std::borrow::Cow::Owned(b)) => Flat { board: b.into(), refused: None },
            Err(e) => Flat { board: board.clone(), refused: Some(e) },
        };
        // A copy's own text shows the values too.
        let values = project.boards.iter().any(|b| panel::shows_values(b)).then(|| Fields::of_board(project, i));
        self.kept.insert(i, Kept { from: project.boards.clone(), values, flat: flat.clone() });
        Some(flat)
    }

    /// `edits`, the session's count of them, as a mark that also changes when a value does.
    pub fn mark(&self, edits: u64) -> u64 {
        edits.wrapping_add(self.renewed << 32)
    }
}

/// The copies cannot be drawn: say why over the bare panel, at the top of `area`.
pub(super) fn draw_refusal(p: &egui::Painter, area: Rect, why: &str) {
    let text = p.layout(format!("The boards on this panel are not shown: {why}"), egui::FontId::proportional(14.0), Color32::WHITE, (area.width() - 80.0).clamp(120.0, 640.0));
    let at = pos2(area.center().x - text.size().x / 2.0, area.top() + 64.0);
    p.rect_filled(Rect::from_min_size(at, text.size()).expand(10.0), 4.0, Color32::from_rgb(0x8A, 0x24, 0x1C));
    p.galley(at, text, Color32::WHITE);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_panel_is_flattened_once_until_one_of_its_boards_changes() {
        let mut s = coppercraft_engine::session();
        s.run_script(&serde_json::from_str(include_str!("../../../../examples/led-board/design.json")).unwrap()).unwrap();
        let pi = s.run("pcb.panel.new", json!({"board": 0, "rows": 2, "cols": 3})).unwrap()["board"].as_u64().unwrap() as usize;
        let n = s.project.boards[0].components.len();
        let mut flats = Flats::default();
        let one = flats.get(&s.project, pi).unwrap();
        assert_eq!((one.board.components.len(), one.refused.as_deref()), (6 * n, None));
        assert!(Shared::same(&one.board, &flats.get(&s.project, pi).unwrap().board), "flattened again with nothing changed");
        // The copies follow the board they are of.
        let part = s.project.boards[0].components[0].id.0;
        s.run("edit.move", json!({"items": [{"in": "board", "board": 0, "id": part}], "dx": "1mm", "dy": 0})).unwrap();
        let two = flats.get(&s.project, pi).unwrap();
        assert_eq!(two.board.components[0].placement.at.x, one.board.components[0].placement.at.x + 1_000_000);
        // A plain board is drawn as it is, not copied.
        assert!(Shared::same(&s.project.boards[0], &flats.get(&s.project, 0).unwrap().board));
        // Refused: the bare panel, and why.
        s.run("pcb.stackup", json!({"board": 0, "layers": 4})).unwrap();
        let bare = flats.get(&s.project, pi).unwrap();
        assert!(bare.board.components.is_empty() && bare.refused.unwrap().contains("4 copper layers"));
    }

    #[test]
    fn a_value_that_changes_with_no_edit_is_drawn_again() {
        let mut s = coppercraft_engine::session();
        s.run_script(&serde_json::from_str(include_str!("../../../../examples/led-board/design.json")).unwrap()).unwrap();
        s.project.stamp.date = "2026-12-24".into();
        s.run("pcb.place.text", json!({"board": 0, "layer": "top_silk", "at": ["5mm", "5mm"], "text": "{Date}"})).unwrap();
        let words = |b: &Board| b.items.iter().filter_map(|i| if let coppercraft_model::pcb::Kind::Text(t) = &i.kind { Some(t.text.clone()) } else { None }).collect::<Vec<_>>();
        let mut flats = Flats::default();
        let (one, mark) = (flats.get(&s.project, 0).unwrap(), flats.mark(s.edits));
        assert!(words(&one.board).contains(&"24 DEC 2026".to_string()), "{:?}", words(&one.board));
        assert!(Shared::same(&one.board, &flats.get(&s.project, 0).unwrap().board), "filled in again with nothing changed");
        assert_eq!(flats.mark(s.edits), mark);
        // Saved the day after: no edit, but the board shows another date.
        s.project.stamp.date = "2026-12-25".into();
        assert!(words(&flats.get(&s.project, 0).unwrap().board).contains(&"25 DEC 2026".to_string()));
        assert_ne!(flats.mark(s.edits), mark);
    }
}
