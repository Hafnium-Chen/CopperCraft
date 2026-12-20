//! Edit > Move > Break Track, Drag Track End and Component, Edit > Slice Tracks, plus Flip
//! Selection and Snap Selection To Grid. Each click flow ends in one engine command
//! (edit.move.break_track, edit.move.drag_track_end, edit.slice_tracks); a right click or Esc
//! drops the first click, and a second one leaves the tool.

use super::Shell;
use super::tools::{Click, Tool};
use crate::view;
use cf_engine::Sel;
use cf_model::geom::{Coord, Point};
use cf_model::pcb;
use egui::{Color32, Stroke};
use serde_json::json;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    /// Click a track, then where its new corner goes.
    Break,
    /// Click a track end, then where it goes.
    DragEnd,
    /// Click the two ends of the slice line.
    Slice,
    /// Click a part: it then follows the cursor as Move does.
    Component,
    /// Click a track, arc or via: the run of copper it is part of is selected.
    Physical,
}

impl Op {
    pub fn name(self) -> &'static str {
        match self {
            Op::Break => "Break Track",
            Op::DragEnd => "Drag Track End",
            Op::Slice => "Slice Tracks",
            Op::Component => "Move Component",
            Op::Physical => "Select Physical Connection",
        }
    }

    fn prompt(self, started: bool) -> &'static str {
        match (self, started) {
            (Op::Break, false) => "click a track where it should bend",
            (Op::Break, true) => "click where the new corner goes",
            (Op::DragEnd, false) => "click the end of a track",
            (Op::DragEnd, true) => "click where the end goes",
            (Op::Slice, false) => "click the start of the slice line",
            (Op::Slice, true) => "click the end of the slice line; tracks it crosses are cut",
            (Op::Component, _) => "click a part, move it, click to put it down",
            (Op::Physical, _) => "click a track, arc or via; right-click to stop",
        }
    }
}

impl Shell {
    /// Menu commands for these tools. False for anything else, or with no board open.
    pub(super) fn track_command(&mut self, command: &str) -> bool {
        let op = match command {
            "edit.move.break_track" => Op::Break,
            "edit.move.drag_track_end" => Op::DragEnd,
            "edit.slice_tracks" => Op::Slice,
            "edit.move.component" => Op::Component,
            "edit.select.physical_connection" => Op::Physical,
            "edit.move.flip_selection" | "edit.snap_selection_to_grid" if self.board_index().is_some() => {
                let parts: Vec<Sel> = self.session.selection.iter().copied().filter(|s| matches!(s, Sel::Board { board, id } if self.session.project.boards.get(*board).is_some_and(|b| b.components.iter().any(|c| c.id.0 == *id)))).collect();
                if command == "edit.move.flip_selection" {
                    if parts.is_empty() {
                        self.messages.push("Flip Selection: select the parts to flip to the other side first".into());
                    } else {
                        self.engine("pcb.flip", json!({"items": parts}));
                    }
                } else if self.session.selection.is_empty() {
                    self.messages.push("Snap Selection To Grid: select something first".into());
                } else {
                    let grid = super::board_props::step();
                    self.engine("edit.align.align_to_grid", json!({"grid": grid}));
                }
                return true;
            }
            _ => return false,
        };
        if self.board_index().is_none() {
            return false;
        }
        self.tool = Tool::Track { op, from: None };
        self.messages.push(format!("{}: {}", op.name(), op.prompt(false)));
        true
    }

    /// The track under `raw`, if any: its id and ends.
    fn track_at(&self, raw: Point, tol: Coord) -> Option<(u64, Point, Point)> {
        let b = self.session.project.boards.get(self.board_index()?)?;
        let id = view::pick_board(b, raw, tol)?;
        b.items.iter().find(|i| i.id.0 == id).and_then(|i| if let pcb::Kind::Track { a, b, .. } = &i.kind { Some((id, *a, *b)) } else { None })
    }

    /// A click with one of these tools. False when the tool is not one.
    pub(super) fn track_click(&mut self, raw: Point, at: Point, click: Click, tol: Coord) -> bool {
        let Tool::Track { op, from } = self.tool.clone() else { return false };
        let Some(board) = self.board_index() else { return false };
        if click != Click::Left {
            return true;
        }
        let pt2 = |q: Point| json!([q.x, q.y]);
        match (op, from) {
            (Op::Component, _) => {
                let b = &self.session.project.boards[board];
                let hit = view::pick_board(b, raw, tol).filter(|id| b.components.iter().any(|c| c.id.0 == *id));
                let Some(id) = hit else {
                    self.messages.push("Move Component: click on a part".into());
                    return true;
                };
                let _ = self.session.run("edit.select", json!({"items": [Sel::Board { board, id }]}));
                self.tool = Tool::Select;
                (self.drag, self.drag_view, self.opts.carry) = (Some(raw), None, 2);
            }
            (Op::Physical, _) => {
                self.engine("edit.select.physical_connection", json!({"board": board, "at": pt2(raw), "replace": true}));
            }
            (Op::Break, None) => match self.track_at(raw, tol) {
                Some((id, ..)) => self.tool = Tool::Track { op, from: Some((raw, id)) },
                None => self.messages.push("Break Track: click on a straight track".into()),
            },
            (Op::Break, Some((q, id))) => {
                let ok = self.engine("edit.move.break_track", json!({"board": board, "item": id, "at": pt2(q), "to": pt2(at)})).is_some();
                self.tool = Tool::Track { op, from: None };
                if ok {
                    self.messages.push(format!("{}: {}", op.name(), op.prompt(false)));
                }
            }
            (Op::DragEnd, None) => {
                let end = self.track_at(raw, tol).map(|(id, a, b)| (if a.distance(raw) <= b.distance(raw) { a } else { b }, id));
                match end {
                    Some(e) => self.tool = Tool::Track { op, from: Some(e) },
                    None => self.messages.push("Drag Track End: click on the end of a track".into()),
                }
            }
            (Op::DragEnd, Some((q, _))) => {
                self.engine("edit.move.drag_track_end", json!({"board": board, "at": pt2(q), "to": pt2(at), "tolerance": 1}));
                self.tool = Tool::Track { op, from: None };
            }
            (Op::Slice, None) => self.tool = Tool::Track { op, from: Some((at, 0)) },
            (Op::Slice, Some((q, _))) => {
                self.engine("edit.slice_tracks", json!({"board": board, "a": pt2(q), "b": pt2(at)}));
                self.tool = Tool::Track { op, from: None };
            }
        }
        if let Tool::Track { op, from: Some(_) } = self.tool {
            self.messages.push(format!("{}: {}", op.name(), op.prompt(true)));
        }
        true
    }

    /// The preview: the bent track, the stretched ends or the slice line, to the cursor.
    pub(super) fn track_draw(&self, p: &egui::Painter, xf: &view::Xf, at: Point) {
        let Tool::Track { op, from } = &self.tool else { return };
        let st = Stroke::new(1.5, Color32::WHITE);
        let Some((q, id)) = *from else {
            p.circle_stroke(xf.p(at), 4.0, st);
            return;
        };
        let b = self.board_index().and_then(|i| self.session.project.boards.get(i));
        match op {
            Op::Break => {
                if let Some(pcb::Kind::Track { a, b: e, .. }) = b.and_then(|b| b.items.iter().find(|i| i.id.0 == id)).map(|i| &i.kind) {
                    p.line_segment([xf.p(*a), xf.p(at)], st);
                    p.line_segment([xf.p(at), xf.p(*e)], st);
                }
            }
            Op::DragEnd => {
                // Every track end at the picked point follows the cursor.
                for i in b.map(|b| b.items.as_slice()).unwrap_or_default() {
                    if let pcb::Kind::Track { a, b: e, .. } = &i.kind {
                        if *a == q {
                            p.line_segment([xf.p(at), xf.p(*e)], st);
                        } else if *e == q {
                            p.line_segment([xf.p(*a), xf.p(at)], st);
                        }
                    }
                }
            }
            Op::Slice => {
                p.line_segment([xf.p(q), xf.p(at)], Stroke::new(1.5, Color32::from_rgb(0xFF, 0x60, 0x60)));
            }
            Op::Component | Op::Physical => {}
        }
        p.circle_stroke(xf.p(at), 4.0, st);
    }
}

#[cfg(test)]
mod tests {
    use super::super::{DocKind, Shell, tools::Tool};
    use cf_model::pcb;
    use serde_json::json;

    fn tracks(s: &Shell) -> Vec<(i64, i64, i64, i64)> {
        s.session.project.boards[0].items.iter().filter_map(|i| if let pcb::Kind::Track { a, b, .. } = &i.kind { Some((a.x, a.y, b.x, b.y)) } else { None }).collect()
    }

    fn shell() -> Shell {
        let mut s = Shell::new(&egui::Context::default(), None);
        s.active = s.docs.iter().position(|d| d.kind == DocKind::Pcb).expect("the new project has a board");
        let mm = |m: i64| m * 1_000_000;
        s.session.run("pcb.place.line", json!({"board": 0, "layer": 0, "points": [[mm(25), mm(25)], [mm(50), mm(25)], [mm(50), mm(50)]], "width": "0.25mm"})).unwrap();
        s
    }

    #[test]
    fn break_drag_and_slice_from_the_menu() {
        // Clicks land on the 0.5 mm snap grid, as the tools snap them.
        let mm = |m: f64| (m * 1e6) as i64;
        let p = |x: f64, y: f64| cf_model::geom::pt(mm(x), mm(y));
        let tol = mm(0.25);
        let mut s = shell();
        // Break Track: click the track, then where the corner goes.
        assert!(s.track_command("edit.move.break_track"));
        s.tool_click(p(35.0, 25.0), super::Click::Left, tol);
        assert!(matches!(s.tool, Tool::Track { from: Some(_), .. }));
        s.tool_click(p(35.0, 33.0), super::Click::Left, tol);
        assert!(tracks(&s).contains(&(mm(25.0), mm(25.0), mm(35.0), mm(33.0))), "{:?}", tracks(&s));
        // A right click leaves the tool, as Esc does.
        s.tool_click(p(0.0, 0.0), super::Click::Right, tol);
        assert!(s.tool == Tool::Select);
        // Drag Track End: the shared corner moves and both tracks follow.
        assert!(s.track_command("edit.move.drag_track_end"));
        s.tool_click(p(49.9, 25.1), super::Click::Left, tol);
        s.tool_click(p(52.5, 22.5), super::Click::Left, tol);
        let t = tracks(&s);
        let q = (mm(52.5), mm(22.5));
        assert!(t.iter().filter(|t| (t.0, t.1) == q || (t.2, t.3) == q).count() == 2, "{t:?}");
        // Slice Tracks: a line across the vertical track cuts it in two.
        let n = tracks(&s).len();
        assert!(s.track_command("edit.slice_tracks"));
        s.tool_click(p(47.5, 37.5), super::Click::Left, tol);
        s.tool_click(p(57.5, 37.5), super::Click::Left, tol);
        assert_eq!(tracks(&s).len(), n + 1);
    }
}
