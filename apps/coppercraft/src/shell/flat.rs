//! Panels as they are drawn: every copy of their Embedded Board Arrays stamped in. 2D, the tiles
//! and 3D ask for the board every frame, so it is kept until a board of the project changes.

use coppercraft_model::{Project, Shared, pcb::Board};
use egui::{Color32, Rect, pos2};

/// Panels as drawn, by board index: the boards each was made from, and what came of it.
#[derive(Default)]
pub(super) struct Flats(std::collections::HashMap<usize, (Vec<Shared<Board>>, Flat)>);

/// A board to draw: with its copies stamped in, or bare with why they cannot be.
#[derive(Clone)]
pub(super) struct Flat {
    pub board: Shared<Board>,
    pub refused: Option<String>,
}

impl Flats {
    /// Board `i` of `project` as it is drawn (a plain board is itself).
    pub fn get(&mut self, project: &Project, i: usize) -> Option<Flat> {
        let board = project.boards.get(i)?;
        if board.arrays.is_empty() {
            self.0.remove(&i);
            return Some(Flat { board: board.clone(), refused: None });
        }
        // A changed board is a new copy: the kept ones hold theirs.
        if let Some((_, flat)) = self.0.get(&i).filter(|(from, _)| from.len() == project.boards.len() && from.iter().zip(&project.boards).all(|(a, b)| Shared::same(a, b))) {
            return Some(flat.clone());
        }
        let flat = match coppercraft_model::panel::flatten(project, i) {
            Ok(b) => Flat { board: b.into(), refused: None },
            Err(e) => Flat { board: board.clone(), refused: Some(e) },
        };
        self.0.insert(i, (project.boards.clone(), flat.clone()));
        Some(flat)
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
}
