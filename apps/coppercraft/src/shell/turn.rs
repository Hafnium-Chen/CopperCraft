//! Space, Shift+Space, X and Y on what is in the hand: pasted copies and parts being placed turn
//! on the cursor, about their own middle, and what was selected before is left alone.

use super::tools::Tool;
use super::{Shell, viewcmds};
use coppercraft_engine::commands::{footprint_origin, turn_clip};
use coppercraft_model::geom::Point;

impl Shell {
    /// Rotate and mirror keys on a paste, a part being placed or a drag in hand. False when they
    /// have their usual meaning.
    pub(super) fn turn_held(&mut self, command: &str) -> bool {
        let dragged = self.drag.is_some() && self.opts.drag_text.is_none() && self.opts.boxsel.is_none();
        let held = self.st.tool.is_none() && matches!(self.tool, Tool::Paste { .. } | Tool::Array { .. } | Tool::PlacePart { .. } | Tool::Power { .. } | Tool::Label { .. });
        // Shift+Space sets a corner only while wiring or routing: on something held it turns it
        // the other way round.
        let clockwise = matches!(command, "edit.cycle_corner_mode" | "edit.move.rotate_selection_clockwise");
        if command == "edit.cycle_corner_mode" && dragged {
            return self.snap_command("edit.move.rotate_selection_clockwise") || self.tool_key("edit.move.rotate_selection_clockwise");
        }
        let (angle, mirror) = match command {
            _ if !held => return false,
            _ if clockwise => (270.0, None),
            "edit.rotate" => (90.0, None),
            "edit.mirror_x" => (0.0, Some("x")),
            "edit.mirror_y" => (0.0, Some("y")),
            _ => return false,
        };
        let grid = if self.board_index().is_some() { 1 } else { viewcmds::sheet_step() };
        match &mut self.tool {
            Tool::Paste { clip } | Tool::Array { clip, .. } => match turn_clip(clip, angle, mirror, grid) {
                Ok(turned) => *clip = turned,
                Err(e) => self.messages.push(e.to_string()),
            },
            Tool::PlacePart { rotation, .. } if mirror.is_none() => *rotation = (*rotation + angle) % 360.0,
            Tool::Power { .. } | Tool::Label { .. } if mirror.is_none() => self.ssnap.turn = (self.ssnap.turn + angle) % 360.0,
            // X and Y on a part being placed are the tool's own (see tool_key).
            _ => return false,
        }
        true
    }

    /// Where the origin of footprint `part` goes when placed with the cursor at `at`: turned, it
    /// stays under the cursor by its middle.
    pub(super) fn board_part_origin(&self, part: &str, rotation: f64, at: Point) -> Point {
        self.session.library.get(part).map_or(at, |p| footprint_origin(&p.footprint, rotation, self.opts.bottom, at))
    }
}

#[cfg(test)]
mod tests {
    use crate::shell::tools::{Click, Tool};
    use crate::shell::{DocKind, Shell};
    use coppercraft_model::geom::{Coord, Placement, Point, mil, mm, pt};
    use coppercraft_model::sch;
    use serde_json::json;

    const TOL: Coord = 127_000;

    /// A shell on `kind`'s document with one part placed and selected.
    fn shell(kind: DocKind, part: &str) -> Shell {
        let mut s = Shell::new(&egui::Context::default(), None);
        s.active = s.docs.iter().position(|d| d.kind == kind).unwrap();
        let (cmd, sel) = if kind == DocKind::Pcb { ("pcb.place.footprint", "board") } else { ("sch.place.part", "sheet") };
        let id = s.session.run(cmd, json!({sel: 0, "part": part, "at": ["1000mil", "1000mil"], "designator": "R1"})).unwrap()["id"].clone();
        s.session.run("edit.select", json!({"items": [{"in": sel, sel: 0, "id": id}]})).unwrap();
        s
    }

    /// Every part's placement on the open document, in order.
    fn parts(s: &Shell) -> Vec<Placement> {
        match s.kind() {
            DocKind::Pcb => s.session.project.boards[0].components.iter().map(|c| c.placement.xf()).collect(),
            _ => s.session.project.sheets[0].items.iter().filter_map(|i| if let sch::Kind::Component(c) = &i.kind { Some(c.placement) } else { None }).collect(),
        }
    }

    fn copy(s: &mut Shell) {
        s.dispatch("edit.copy");
        if matches!(s.tool, Tool::Reference { .. }) {
            s.dispatch("app.cancel");
        }
        s.dispatch("edit.paste");
        assert!(matches!(s.tool, Tool::Paste { .. }));
    }

    #[test]
    fn space_turns_the_pasted_copy_and_not_the_original() {
        for kind in [DocKind::Schematic, DocKind::Pcb] {
            for (command, want) in [("edit.rotate", 90.0), ("edit.cycle_corner_mode", 270.0), ("edit.move.rotate_selection_clockwise", 270.0)] {
                let mut s = shell(kind, "RES-0603");
                let before = parts(&s);
                copy(&mut s);
                s.dispatch(command);
                s.tool_click(pt(mil(2000.0), mil(2000.0)), Click::Left, TOL);
                let after = parts(&s);
                assert_eq!(after.len(), 2);
                assert_eq!(after[0], before[0], "{command}: the original stays as it was");
                assert_eq!(after[1].rotation, want, "{command}: the copy turned");
                // Put down, the copy is selected and still turns.
                s.dispatch("edit.rotate");
                assert_eq!(parts(&s)[1].rotation, (want + 90.0) % 360.0);
                assert_eq!(parts(&s)[0], before[0]);
            }
        }
    }

    #[test]
    fn x_flips_a_pasted_sheet_part_and_a_board_part_says_why_not() {
        let mut s = shell(DocKind::Schematic, "RES-0603");
        copy(&mut s);
        s.dispatch("edit.mirror_x");
        s.tool_click(pt(mil(2000.0), mil(2000.0)), Click::Left, TOL);
        assert_eq!(parts(&s).iter().map(|p| p.mirror).collect::<Vec<_>>(), [false, true]);
        let mut s = shell(DocKind::Pcb, "RES-0603");
        copy(&mut s);
        s.dispatch("edit.mirror_x");
        assert!(s.messages.items.iter().any(|m| m.text.contains("cannot be mirrored")));
        assert!(matches!(s.tool, Tool::Paste { .. }), "the paste stays in hand");
    }

    /// A library part whose footprint origin is well away from its middle.
    fn lopsided(s: &Shell) -> String {
        s.session.library.parts.iter().find(|p| {
            let r = coppercraft_engine::commands::footprint_box(&p.footprint, &Placement::default());
            !p.symbol.pins.is_empty() && r.centre().distance(Point::ZERO) > mm(1.0) as f64
        }).expect("a part with its origin at pin 1").id.clone()
    }

    fn middle(s: &Shell, i: usize) -> Point {
        let c = &s.session.project.boards[0].components[i];
        coppercraft_engine::commands::footprint_box(&c.footprint, &c.placement.xf()).centre()
    }

    #[test]
    fn a_board_part_turns_about_its_middle_selected_dragged_and_placed() {
        let part = lopsided(&shell(DocKind::Pcb, "RES-0603"));
        let mut s = shell(DocKind::Pcb, &part);
        let near = |a: Point, b: Point| (a.x - b.x).abs() <= 1 && (a.y - b.y).abs() <= 1;
        let (before, mid) = (parts(&s), middle(&s, 0));
        for turn in 1..=4 {
            s.dispatch("edit.rotate");
            assert!(near(middle(&s, 0), mid), "turn {turn}");
        }
        assert_eq!(parts(&s), before);
        // In a drag, the part turns where it is held and the preview keeps following.
        s.drag = Some(mid);
        s.opts.plain_move = true;
        s.dispatch("edit.cycle_corner_mode");
        assert_eq!(parts(&s)[0].rotation, 270.0, "Shift+Space turns what is dragged the other way");
        assert!(near(middle(&s, 0), mid));
        (s.drag, s.drag_view) = (None, None);
        // Placing: the same spot clicked at each turn puts the middle in the same place.
        s.pick_part(part);
        let at = pt(mm(60.0), mm(60.0));
        for i in 1..=4 {
            s.tool_click(at, Click::Left, TOL);
            assert!(near(middle(&s, i), middle(&s, 1)), "placed turned {} times", i - 1);
            s.dispatch("edit.rotate");
        }
    }

    #[test]
    fn a_board_paste_shows_the_copy_in_hand() {
        let mut s = shell(DocKind::Pcb, "RES-0603");
        copy(&mut s);
        s.board_ghost_sync();
        assert!(s.bpaste.has_ghost());
        s.dispatch("app.cancel");
        s.board_ghost_sync();
        assert!(!s.bpaste.has_ghost());
    }
}
