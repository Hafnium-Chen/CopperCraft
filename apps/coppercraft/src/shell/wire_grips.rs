//! Vertex grips on a selected wire, bus or harness, as in Altium (draw_selection draws them): a
//! drag that starts on one moves only that vertex (`sch.wire.vertex`), landing on a hot spot of
//! something else or the grid. A drag on a segment of the one selected wire moves that segment
//! square to itself, its neighbours stretching to follow.

use super::{Shell, prefs, viewcmds};
use coppercraft_engine::Sel;
use coppercraft_engine::sch_snap;
use coppercraft_model::Id;
use coppercraft_model::geom::{Coord, Point};
use coppercraft_model::sch;

/// The drag label of a held grip: `V:<wire id>|<vertex index>`.
const TAG: &str = "V:";
/// The drag label of a held segment: `S:<wire id>|<segment index>`.
const SEG: &str = "S:";

impl Shell {
    /// The selected wires, buses and harnesses of the active sheet in `project`, with their vertices.
    fn grip_wires<'a>(&self, sheet: &'a sch::Sheet) -> Vec<(u64, &'a [Point])> {
        let si = self.sheet_index();
        let ids: Vec<u64> = self.session.selection.iter().filter_map(|s| match *s { Sel::Sheet { sheet, id } if Some(sheet) == si => Some(id), _ => None }).collect();
        sheet.items.iter().filter(|i| ids.contains(&i.id.0)).filter_map(|i| match &i.kind {
            sch::Kind::Wire { points } | sch::Kind::Bus { points } | sch::Kind::SignalHarness { points, .. } => Some((i.id.0, points.as_slice())),
            _ => None,
        }).collect()
    }

    /// A press at `start` on a vertex grip of a selected wire: the drag label that holds it.
    pub(super) fn grip_at(&self, start: Point, tol: Coord) -> Option<String> {
        let sheet = self.session.project.sheets.get(self.sheet_index()?)?;
        self.grip_wires(sheet).into_iter().find_map(|(id, pts)| pts.iter().position(|q| q.distance(start) <= tol as f64).map(|i| format!("{TAG}{id}|{i}")))
    }

    /// A press at `start` on a segment of the one selected wire, bus or harness (off its grips):
    /// the drag label that holds that segment.
    pub(super) fn segment_at(&self, start: Point, tol: Coord) -> Option<String> {
        let sheet = self.session.project.sheets.get(self.sheet_index()?)?;
        let [(id, pts)] = self.grip_wires(sheet)[..] else { return None };
        if self.session.selection.len() != 1 {
            return None;
        }
        pts.windows(2).position(|w| coppercraft_model::geom::distance_to_segment(start, w[0], w[1]) <= tol as f64).map(|i| format!("{SEG}{id}|{i}"))
    }

    /// The wire id and vertex index of the grip being dragged.
    pub(super) fn held_grip(&self) -> Option<(u64, usize)> {
        held(self.opts.drag_text.as_deref()?.strip_prefix(TAG)?)
    }

    /// The wire id and segment index of the segment being dragged.
    pub(super) fn held_segment(&self) -> Option<(u64, usize)> {
        held(self.opts.drag_text.as_deref()?.strip_prefix(SEG)?)
    }

    /// How far the held vertex goes for the cursor at `now`: onto a pin end, wire or port of
    /// something else in the electrical range, else onto the grid.
    pub(super) fn grip_delta(&self, start: Point, now: Point) -> Option<Point> {
        if self.held_segment().is_some() {
            return Some(sch_snap::snap(now - start, viewcmds::sheet_step()));
        }
        let (id, i) = self.held_grip()?;
        let sheet = self.session.project.sheets.get(self.sheet_index()?)?;
        let from = *self.grip_wires(sheet).into_iter().find(|w| w.0 == id)?.1.get(i)?;
        let grid = viewcmds::sheet_step();
        let to = sch_snap::electrical(sheet, now, prefs::elec_range(), grid, &[Id(id)]).map_or_else(|| sch_snap::snap(now, grid), |h| h.0);
        Some(to - from)
    }
}

fn held(l: &str) -> Option<(u64, usize)> {
    let (id, i) = l.split_once('|')?;
    Some((id.parse().ok()?, i.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::DocKind;
    use coppercraft_model::geom::pt;
    use serde_json::json;

    const G: Coord = 2_540_000;

    #[test]
    fn dragging_a_selected_wires_vertex_moves_only_that_vertex_onto_the_grid() {
        let mut s = Shell::new(&egui::Context::default(), None);
        s.active = s.docs.iter().position(|d| d.kind == DocKind::Schematic).unwrap();
        let sheet = s.sheet_index().unwrap();
        let id = s.session.run("sch.place.wire", json!({"sheet": sheet, "points": [[0, 0], [10 * G, 0], [10 * G, 5 * G]]})).unwrap()["id"].as_u64().unwrap();
        // Not selected: no grip, so a press there is an ordinary drag.
        assert_eq!(s.grip_at(pt(10 * G, 0), G / 4), None);
        s.session.selection = vec![Sel::Sheet { sheet, id }];
        assert_eq!(s.grip_at(pt(10 * G, 0) + pt(1000, -1000), G / 4).as_deref(), Some(format!("V:{id}|1").as_str()));
        s.drag_begin(pt(10 * G, 0), G / 4);
        // 10 mil off a grid point: it lands on the grid point.
        s.drag_end(pt(12 * G + 254_000, 2 * G - 254_000));
        let pts = s.session.project.sheets[sheet].items.iter().find_map(|i| match &i.kind { sch::Kind::Wire { points } if i.id.0 == id => Some(points.clone()), _ => None }).unwrap();
        assert_eq!(pts, vec![pt(0, 0), pt(12 * G, 2 * G), pt(10 * G, 5 * G)]);
        assert_eq!(s.opts.drag_text, None);
    }

    #[test]
    fn dragging_a_selected_wires_segment_moves_it_square_with_its_neighbours_on() {
        let mut s = Shell::new(&egui::Context::default(), None);
        s.active = s.docs.iter().position(|d| d.kind == DocKind::Schematic).unwrap();
        let sheet = s.sheet_index().unwrap();
        let id = s.session.run("sch.place.wire", json!({"sheet": sheet, "points": [[0, 0], [10 * G, 0], [10 * G, 10 * G], [20 * G, 10 * G]]})).unwrap()["id"].as_u64().unwrap();
        s.session.selection = vec![Sel::Sheet { sheet, id }];
        assert_eq!(s.segment_at(pt(10 * G, 5 * G), G / 4).as_deref(), Some(format!("S:{id}|1").as_str()));
        s.drag_begin(pt(10 * G, 5 * G), G / 4);
        // Across and a little down: the upright segment goes across only, onto the grid.
        s.drag_end(pt(13 * G + 254_000, 4 * G));
        let pts = s.session.project.sheets[sheet].items.iter().find_map(|i| match &i.kind { sch::Kind::Wire { points } if i.id.0 == id => Some(points.clone()), _ => None }).unwrap();
        assert_eq!(pts, vec![pt(0, 0), pt(13 * G, 0), pt(13 * G, 10 * G), pt(20 * G, 10 * G)]);
    }
}
