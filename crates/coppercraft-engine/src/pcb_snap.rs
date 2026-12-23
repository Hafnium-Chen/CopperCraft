//! Where a drag on a board puts things, as Altium's PCB editor does it: the reference point of
//! what was grabbed (a part's origin, a via's, pad's or text's own point) lands on the snap grid,
//! and the rest of the selection keeps its places around it. Pure geometry: nothing here edits.

use crate::commands::align::body_box;
use crate::sch_snap::{land, snap};
use coppercraft_model::geom::{Coord, Point};
use coppercraft_model::{Id, pcb};

/// The reference point a drag of the objects `ids` pressed at `press` holds: the origin of the
/// part under the press (the smallest one there), else the nearest reference point among them.
/// None when nothing dragged has one (tracks, arcs, areas).
pub fn grab_point(b: &pcb::Board, ids: &[Id], press: Point) -> Option<Point> {
    let parts = || b.components.iter().filter(|c| ids.contains(&c.id));
    let pressed = parts().map(|c| (body_box(c), c.placement.at)).filter(|(r, _)| r.contains(press)).min_by_key(|(r, _)| i128::from(r.width()) * i128::from(r.height()));
    let points = b.items.iter().filter(|i| ids.contains(&i.id)).filter_map(|i| match &i.kind {
        pcb::Kind::Via(v) => Some(v.at),
        pcb::Kind::Pad(p) => Some(p.at),
        pcb::Kind::Text(t) => Some(t.at),
        _ => None,
    });
    pressed.map(|p| p.1).or_else(|| parts().map(|c| c.placement.at).chain(points).min_by(|a, b| a.distance(press).total_cmp(&b.distance(press))))
}

/// The offset of a drag of `ids` pressed at `press` with the cursor now at `now`: the grabbed
/// reference point lands on the grid, so a part that was off it comes onto it when moved. Tracks
/// and areas on their own move by whole grid steps.
pub fn drag_offset(b: &pcb::Board, ids: &[Id], press: Point, now: Point, grid: Coord) -> Point {
    grab_point(b, ids, press).map_or_else(|| snap(now - press, grid), |held| land(held, now - press, grid))
}
