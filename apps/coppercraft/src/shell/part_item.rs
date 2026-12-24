//! One thing inside a placed part, picked on its own: a pad, or a line, arc or text of its
//! footprint. The footprint owns it, so Properties shows it and says where to change it.

use super::{Shell, view};
use coppercraft_engine::Sel;
use coppercraft_model::geom::Coord;
use coppercraft_model::pcb;
use serde_json::json;

impl Shell {
    /// Whether `s` is a text of a part: its designator, comment and others.
    pub(super) fn part_text(&self, s: &Sel) -> bool {
        let Sel::Part { board, id, item } = *s else { return false };
        matches!(self.session.project.boards.get(board).and_then(|b| view::part_item(b, id, item)), Some((_, pcb::Kind::Text(_))))
    }

    /// A pad or line picked inside a part drags the whole part, as in Altium; its texts go alone.
    pub(super) fn grab_parts(&mut self) {
        let whole = |s: &Sel| match *s {
            Sel::Part { board, id, .. } if !self.part_text(s) => Sel::Board { board, id },
            s => s,
        };
        let mut items: Vec<Sel> = vec![];
        for s in self.session.selection.iter().map(whole) {
            if !items.contains(&s) {
                items.push(s);
            }
        }
        if items != self.session.selection {
            let _ = self.session.run("edit.select", json!({"items": items}));
        }
    }

    /// Properties of one thing inside a part. False when the selection is not that.
    pub(super) fn part_item_props(&mut self, ui: &mut egui::Ui) -> bool {
        let [Sel::Part { board, id, item }] = *self.session.selection.as_slice() else { return false };
        let Some(b) = self.session.project.boards.get(board) else { return false };
        let Some((c, k)) = view::part_item(b, id, item) else { return false };
        let len = |v: Coord| super::panels::len_text(v, self.units_mm);
        let layer = |l: pcb::Layer| self.layers.iter().find(|x| x.id == l).map_or(format!("{l:?}"), |x| x.name.to_string());
        let deg = |a: f64| format!("{}", (a * 1000.0).round() / 1000.0);
        let mut rows = vec![("Component", c.designator.clone())];
        let title = match &k {
            pcb::Kind::Pad(p) => {
                rows.extend([
                    ("Designator", p.name.clone()),
                    ("Net", p.net.and_then(|n| b.net_name(n)).unwrap_or("No Net").into()),
                    ("Layer", layer(p.layer)),
                    ("Location X", len(p.at.x)),
                    ("Location Y", len(p.at.y)),
                    ("Rotation", deg(p.angle)),
                    ("Size X", len(p.size.x)),
                    ("Size Y", len(p.size.y)),
                    ("Shape", super::panels::shape_name(p.shape).into()),
                ]);
                if let Some(h) = &p.hole {
                    rows.extend([("Hole Size", len(h.diameter)), ("Plated", if h.plated { "Yes" } else { "No" }.into())]);
                }
                "Pad"
            }
            pcb::Kind::Track { layer: l, width, a, b } => {
                rows.extend([("Layer", layer(*l)), ("Width", len(*width)), ("Length", len(a.distance(*b) as Coord))]);
                "Track"
            }
            pcb::Kind::Arc { layer: l, width, arc } => {
                rows.extend([("Layer", layer(*l)), ("Width", len(*width)), ("Radius", len(arc.radius))]);
                "Arc"
            }
            pcb::Kind::Via(v) => {
                rows.extend([("Diameter", len(v.diameter)), ("Hole Size", len(v.hole))]);
                "Via"
            }
            k => {
                rows.push(("Layer", layer(view::layer_of(k))));
                "Footprint Shape"
            }
        };
        ui.strong(title);
        egui::Grid::new("part_item").num_columns(2).spacing(egui::vec2(10.0, 3.0)).show(ui, |ui| {
            for (name, v) in rows {
                ui.label(name);
                ui.label(v);
                ui.end_row();
            }
        });
        let d = c.designator.clone();
        ui.weak(format!("From the footprint of {d}. Change it in the footprint's library, then update the PCB."));
        if ui.small_button(format!("Select {d}")).on_hover_text("Select the whole part").clicked() {
            let _ = self.session.run("edit.select", json!({"items": [Sel::Board { board, id }]}));
        }
        true
    }
}

#[cfg(test)]
pub mod tests {
    use super::super::{DocKind, tools::Click};
    use super::*;
    use coppercraft_model::geom::{Point, pt};

    /// A board with U1 at 10, 10 mm, its designator printed over its middle.
    pub fn board_with_covered_designator() -> (Shell, usize, Sel) {
        let mut s = Shell::new(&egui::Context::default(), None);
        s.active = s.docs.iter().position(|doc| doc.kind == DocKind::Pcb).unwrap();
        let board = s.board_index().unwrap();
        s.session.run("pcb.place.footprint", json!({"board": board, "part": "SOIC-8", "at": ["10mm", "10mm"], "designator": "U1"})).unwrap();
        s.session.run("pcb.text.move", json!({"board": board, "designator": "U1", "at": ["9.5mm", "9.5mm"]})).unwrap();
        s.session.run("edit.select", json!({"items": []})).unwrap();
        let id = s.session.project.boards[board].components[0].id.0;
        (s, board, Sel::Board { board, id })
    }

    #[test]
    fn a_click_on_a_pad_picks_the_pad_and_a_click_on_the_body_picks_the_part() {
        let (mut s, board, part) = board_with_covered_designator();
        let Sel::Board { id, .. } = part else { unreachable!() };
        let b = &s.session.project.boards[board];
        let pads: Vec<(Sel, Point)> = b.components[0].footprint.items.iter().filter_map(|i| {
            let (_, pcb::Kind::Pad(p)) = view::part_item(b, id, i.id.0)? else { return None };
            Some((Sel::Part { board, id, item: i.id.0 }, p.at))
        }).collect();
        assert_eq!(pads.len(), 8);
        s.tool_click(pads[0].1, Click::Left, 50_000);
        assert_eq!(s.session.selection, [pads[0].0]);
        s.opts.shift = true;
        s.tool_click(pads[1].1, Click::Left, 50_000);
        assert_eq!(s.session.selection, [pads[0].0, pads[1].0]);
        s.opts.shift = false;
        s.tool_click(pt(10_000_000, 11_500_000), Click::Left, 50_000);
        assert_eq!(s.session.selection, [part]);
        // With Pads off in the Selection Filter the same click takes the part.
        assert_eq!(s.board_under(pads[0].1, 50_000, !(1 << 5))[0].item, None);
        // The footprint owns the pad, so it does not leave its part; dragging it drags the part.
        s.session.run("edit.select", json!({"items": [pads[0].0]})).unwrap();
        for (command, params) in [("edit.move", json!({"dx": "1mm", "dy": 0})), ("edit.delete", json!({}))] {
            let e = s.session.run(command, params).unwrap_err().to_string();
            assert!(e.contains("pad 1 of U1") && e.contains("select U1"), "{e}");
        }
        s.drag_begin(pads[0].1, 50_000);
        assert_eq!(s.session.selection, [part]);
        s.drag_end(pads[0].1 + pt(1_000_000, 0));
        assert_eq!(s.session.project.boards[board].components[0].placement.at, pt(11_000_000, 10_000_000));
        // Ctrl leaves the grid, in the preview and the drop alike; letting it go snaps again.
        let (from, by) = (pads[0].1 + pt(1_000_000, 0), pt(1_234_567, 76_543));
        s.drag_begin(from, 50_000);
        s.opts.ctrl = true;
        s.drag_preview(from + by);
        assert_eq!(s.drag_view.as_ref().unwrap().0, by);
        s.opts.ctrl = false;
        s.drag_preview(from + by);
        assert_ne!(s.drag_view.as_ref().unwrap().0, by);
        s.opts.ctrl = true;
        s.drag_end(from + by);
        assert_eq!(s.session.project.boards[board].components[0].placement.at, pt(11_000_000, 10_000_000) + by);
    }

    /// Component `n`'s board, id and the item id of its designator.
    pub fn designator(s: &Shell, n: usize) -> (usize, u64, u64) {
        let board = s.board_index().unwrap();
        let c = &s.session.project.boards[board].components[n];
        let i = c.footprint.items.iter().find(|i| matches!(&i.kind, pcb::Kind::Text(t) if t.text == c.designator || t.text == ".Designator"));
        (board, c.id.0, i.unwrap().id.0)
    }

    #[test]
    fn designators_are_picked_boxed_moved_and_set_together() {
        let (mut s, board, _) = board_with_covered_designator();
        for (d, x) in [("R1", "20mm"), ("R2", "30mm")] {
            s.session.run("pcb.place.footprint", json!({"board": board, "part": "RES-0603", "at": [x, "10mm"], "designator": d})).unwrap();
            s.session.run("pcb.text.move", json!({"board": board, "designator": d, "at": [x, "13mm"]})).unwrap();
        }
        s.session.run("edit.select", json!({"items": []})).unwrap();
        let text = |n| { let (board, id, item) = designator(&s, n); Sel::Part { board, id, item } };
        let (r1, r2) = (text(1), text(2));
        let on = |x: i64| pt(x * 1_000_000 + 300_000, 13_500_000);
        s.tool_click(on(20), Click::Left, 200_000);
        assert_eq!(s.session.selection, [r1]);
        s.opts.shift = true;
        s.tool_click(on(30), Click::Left, 200_000);
        s.opts.shift = false;
        assert_eq!(s.session.selection, [r1, r2]);
        // A box round both texts takes them; one round the parts too takes the parts, whose texts follow.
        let mut boxed = |a: Point, b: Point| {
            s.session.run("edit.select", json!({"items": []})).unwrap();
            s.drag_begin(a, 50_000);
            s.drag_end(b);
            s.session.selection.clone()
        };
        let whole = [r1, r2].map(|t| if let Sel::Part { board, id, .. } = t { Sel::Board { board, id } } else { t });
        assert_eq!(boxed(pt(17_000_000, 5_000_000), pt(35_000_000, 16_000_000)), whole);
        assert_eq!(boxed(pt(17_000_000, 12_500_000), pt(35_000_000, 16_000_000)), [r1, r2]);
        // One drag moves both, in one undo step, and one change of Properties sets both.
        let at = |s: &Shell| s.board_texts().unwrap().iter().map(|t| t.at).collect::<Vec<_>>();
        let (before, d) = (at(&s), pt(0, 2_000_000));
        s.drag_begin(on(20), 200_000);
        s.drag_end(on(20) + d);
        assert_eq!(at(&s), before.iter().map(|p| *p + d).collect::<Vec<_>>());
        s.dispatch("edit.undo");
        assert_eq!(at(&s), before);
        s.set_board_texts("height", "1.5mm");
        s.set_board_texts("rotation", "90");
        assert!(s.board_texts().unwrap().iter().all(|t| t.height == 1_500_000 && t.angle == 90.0));
        assert_eq!(s.session.project.boards[board].components[1].placement.at, pt(20_000_000, 10_000_000));
    }
}
