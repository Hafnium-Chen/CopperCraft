//! Edit > Break Wire on a sheet: the cut the preferences ask for (Schematic > Break Wire), its
//! preview while aiming and the click. The cut comes from the engine's own planner, so the
//! preview shows exactly the piece a click takes out.

use super::super::{Shell, prefs};
use super::MIL;
use crate::view;
use coppercraft_engine::commands::{cut_contacts, cut_ends, cut_pieces, wire_cut, wire_point};
use coppercraft_model::geom::Point;
use coppercraft_model::sch;
use egui::{Color32, Shape, Stroke, vec2};
use serde_json::json;

/// The piece of wire Break Wire would take out, whether it is the whole segment, and what each
/// new end would join that the wire did not (the engine refuses such a cut).
pub(super) struct BreakCut {
    from: Point,
    to: Point,
    whole: bool,
    joins: [Vec<String>; 2],
}

/// The tool's line in the status bar.
pub(super) fn hint() -> String {
    match prefs::break_gap() {
        Some(gap) => format!("Click a wire to cut {} mil out of it", gap / MIL),
        None => "Click a wire to cut out the segment under it".into(),
    }
}

impl Shell {
    /// Where Break Wire would cut under `raw` with the preferences' cutting length.
    pub(super) fn break_cut(&self, sheet: usize, raw: Point) -> Option<BreakCut> {
        let sh = self.session.project.sheets.get(sheet)?;
        let (ii, k, t0, t1) = wire_cut(sh, raw, prefs::break_gap())?;
        let (sch::Kind::Wire { points, .. } | sch::Kind::Bus { points, .. }) = &sh.items[ii].kind else { return None };
        let (a, b) = (points[k - 1], points[k]);
        let len = ((b.x - a.x) as f64).hypot((b.y - a.y) as f64);
        let (from, to) = (wire_point(points, k, t0), wire_point(points, k, t1));
        let joins = cut_ends(points, &cut_pieces(points, k, t0, t1)).map(|e| e.map_or(vec![], |(e, corner)| cut_contacts(sh, ii, e, corner)));
        Some(BreakCut { from, to, whole: t1 - t0 >= len - 0.5, joins })
    }

    /// A Break Wire click. The cutter shrinks to a short segment, so a cut as long as the segment
    /// takes it all.
    pub(super) fn break_wire_click(&mut self, sheet: usize, raw: Point) {
        let mut args = json!({"sheet": sheet, "at": [raw.x, raw.y]});
        match prefs::break_gap().filter(|_| !self.break_cut(sheet, raw).is_some_and(|c| c.whole)) {
            Some(gap) => args["gap"] = json!(gap),
            None => args["segment"] = json!(true),
        }
        self.engine("edit.break_wire", args);
    }

    /// Break Wire's cursor, as the preferences ask: the cutter box and the extremity markers over
    /// the piece a click would take out (or a highlight of it when both are Never), and away from a
    /// wire the central cross, or the box and markers when they show Always. An end that would join
    /// a pin or a crossing wire gets a red ring, as the click there is refused.
    pub(super) fn break_wire_preview(&self, p: &egui::Painter, xf: &view::Xf, raw: Point) {
        use prefs::Show;
        let cut = self.sheet_index().and_then(|sheet| self.break_cut(sheet, raw));
        let (box_when, ends_when) = prefs::break_show();
        let shown = |when: Show| when == Show::Always || (when == Show::OnWire && cut.is_some());
        let red = Color32::from_rgb(0xE0, 0x20, 0x20);
        let (a, b) = match &cut {
            Some(c) => (xf.p(c.from), xf.p(c.to)),
            None => {
                let half = xf.len(prefs::break_gap().unwrap_or(2 * prefs::sheet_grid()) / 2).max(4.0);
                (xf.p(raw) - vec2(half, 0.0), xf.p(raw) + vec2(half, 0.0))
            }
        };
        let along = (b - a).normalized();
        let across = vec2(-along.y, along.x) * xf.len(30 * MIL).max(5.0);
        if shown(box_when) {
            let corners = [a + across, b + across, b - across, a - across, a + across];
            for w in corners.windows(2) {
                p.extend(Shape::dashed_line(w, Stroke::new(1.0, red), 4.0, 3.0));
            }
        }
        if shown(ends_when) {
            for e in [a, b] {
                p.line_segment([e + across * 1.4, e - across * 1.4], Stroke::new(2.0, red));
            }
        }
        match &cut {
            Some(_) if box_when == Show::Never && ends_when == Show::Never => {
                p.line_segment([a, b], Stroke::new(xf.len(15 * MIL).max(4.0), Color32::from_rgba_unmultiplied(0xE0, 0x20, 0x20, 0xA0)));
            }
            None if box_when != Show::Always => {
                let (c, s) = (xf.p(raw), 6.0);
                p.line_segment([c - vec2(s, s), c + vec2(s, s)], Stroke::new(1.5, red));
                p.line_segment([c - vec2(s, -s), c + vec2(s, -s)], Stroke::new(1.5, red));
            }
            _ => {}
        }
        if let Some(c) = &cut {
            for (e, joins) in [a, b].into_iter().zip(&c.joins) {
                if !joins.is_empty() {
                    p.circle_stroke(e, xf.len(25 * MIL).max(6.0), Stroke::new(2.0, red));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::tools::Click;
    use super::super::super::{DocKind, Shell};
    use super::*;
    use prefs::{Cut, Show};

    #[test]
    fn break_wire_cuts_what_the_preferences_ask_and_previews_it() {
        let mut shell = Shell::new(&egui::Context::default(), None);
        shell.active = shell.docs.iter().position(|doc| doc.kind == DocKind::Schematic).unwrap();
        shell.session.run("sch.place.wire", json!({"sheet": 0, "points": [[0, 0], ["1000mil", 0], ["1000mil", "1000mil"]]})).unwrap();
        let wires = |shell: &Shell| shell.session.project.sheets[0].items.iter().filter_map(|i| match &i.kind {
            sch::Kind::Wire { points, .. } => Some(points.iter().map(|p| [p.x / MIL, p.y / MIL]).collect::<Vec<_>>()),
            _ => None,
        }).collect::<Vec<_>>();
        shell.dispatch("edit.break_wire");
        assert_eq!(shell.sch_tool_name(), Some("Break Wire"));
        // The default cuts twice the snap grid, centred on the click.
        let half = prefs::sheet_grid() / MIL;
        assert_eq!(hint(), format!("Click a wire to cut {} mil out of it", 2 * half));
        let at = coppercraft_model::geom::pt(500 * MIL, 0);
        let cut = shell.break_cut(0, at).expect("the cursor is on the wire");
        assert_eq!(([cut.from.x / MIL, cut.to.x / MIL], cut.whole), ([500 - half, 500 + half], false));
        assert!(shell.sch_tool_click(at, Click::Left));
        assert_eq!(wires(&shell), [vec![[0, 0], [500 - half, 0]], vec![[500 + half, 0], [1000, 0], [1000, 1000]]]);
        // Snap To Segment takes the whole segment under the cursor.
        prefs::set_break_wire(Cut::Segment, (Show::Never, Show::Never));
        let at = coppercraft_model::geom::pt(1000 * MIL, 400 * MIL);
        assert!(shell.break_cut(0, at).is_some_and(|c| c.whole));
        assert!(shell.sch_tool_click(at, Click::Left));
        assert_eq!(wires(&shell), [vec![[0, 0], [500 - half, 0]], vec![[500 + half, 0], [1000, 0]]]);
        assert!(shell.break_cut(0, coppercraft_model::geom::pt(3000 * MIL, 0)).is_none(), "off a wire there is nothing to cut");
        // A cut whose end would land on a crossing wire is flagged in the preview and refused.
        prefs::set_break_wire(Cut::Grid, (Show::OnWire, Show::OnWire));
        shell.session.run("sch.place.wire", json!({"sheet": 0, "points": [[0, "2000mil"], ["1000mil", "2000mil"]]})).unwrap();
        shell.session.run("sch.place.wire", json!({"sheet": 0, "points": [["500mil", "1500mil"], ["500mil", "2500mil"]]})).unwrap();
        let before = wires(&shell);
        let at = coppercraft_model::geom::pt((500 + half) * MIL, 2000 * MIL);
        let cut = shell.break_cut(0, at).expect("the cursor is on the wire");
        assert_eq!(cut.joins, [vec!["a crossing wire".to_string()], vec![]]);
        shell.sch_tool_click(at, Click::Left);
        assert_eq!(wires(&shell), before, "the refused cut changes nothing");
    }
}
