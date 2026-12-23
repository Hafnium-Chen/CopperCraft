//! Where a drag on a board puts things, as Altium's PCB editor does it: the reference point of
//! what was grabbed (a part's origin, a via's, pad's or text's own point) lands on the snap grid,
//! and the rest of the selection keeps its places around it. Pure geometry: nothing here edits.

use crate::commands::align::body_box;
use crate::sch_snap::{land, snap};
use coppercraft_model::geom::{Coord, Point};
use coppercraft_model::{Id, pcb};

/// The smallest of the parts `ids` whose body is under `press`.
fn pressed_part<'a>(b: &'a pcb::Board, ids: &[Id], press: Point) -> Option<&'a pcb::Component> {
    let under = b.components.iter().filter(|c| ids.contains(&c.id)).map(|c| (body_box(c), &**c)).filter(|(r, _)| r.contains(press));
    under.min_by_key(|(r, _)| i128::from(r.width()) * i128::from(r.height())).map(|p| p.1)
}

/// The points of a part a drag can hold it by: its origin and its pads' centres.
fn part_spots(c: &pcb::Component) -> impl Iterator<Item = Point> + '_ {
    let xf = c.placement.xf();
    let pads = c.footprint.items.iter().filter_map(move |i| if let pcb::Kind::Pad(p) = &i.kind { Some(xf.apply(p.at)) } else { None });
    std::iter::once(c.placement.at).chain(pads)
}

/// The point of the dragged objects `ids` that goes onto a pad or via under the pointer: of the
/// part under the press its nearest pad or its origin, else the nearest pad, via or text point,
/// track end or arc end among them. None when nothing dragged has one (areas).
pub fn hot_spot(b: &pcb::Board, ids: &[Id], press: Point) -> Option<Point> {
    let nearest = |all: Vec<Point>| all.into_iter().min_by(|a, b| a.distance(press).total_cmp(&b.distance(press)));
    if let Some(c) = pressed_part(b, ids, press) {
        return nearest(part_spots(c).collect());
    }
    let items = b.items.iter().filter(|i| ids.contains(&i.id)).flat_map(|i| match &i.kind {
        pcb::Kind::Via(v) => vec![v.at],
        pcb::Kind::Pad(p) => vec![p.at],
        pcb::Kind::Text(t) => vec![t.at],
        pcb::Kind::Track { a, b, .. } => vec![*a, *b],
        pcb::Kind::Arc { arc, .. } => vec![arc.start_point(), arc.end_point()],
        _ => vec![],
    });
    nearest(items.chain(b.components.iter().filter(|c| ids.contains(&c.id)).flat_map(|c| part_spots(c))).collect())
}

/// The reference point a drag of the objects `ids` pressed at `press` holds: the origin of the
/// part under the press (the smallest one there), else the nearest reference point among them.
/// None when nothing dragged has one (tracks, arcs, areas).
pub fn grab_point(b: &pcb::Board, ids: &[Id], press: Point) -> Option<Point> {
    let parts = || b.components.iter().filter(|c| ids.contains(&c.id));
    let points = b.items.iter().filter(|i| ids.contains(&i.id)).filter_map(|i| match &i.kind {
        pcb::Kind::Via(v) => Some(v.at),
        pcb::Kind::Pad(p) => Some(p.at),
        pcb::Kind::Text(t) => Some(t.at),
        _ => None,
    });
    pressed_part(b, ids, press).map(|c| c.placement.at).or_else(|| parts().map(|c| c.placement.at).chain(points).min_by(|a, b| a.distance(press).total_cmp(&b.distance(press))))
}

/// The offset of a drag of `ids` pressed at `press` with the cursor now at `now`: the grabbed
/// reference point lands on the grid, so a part that was off it comes onto it when moved. Tracks
/// and areas on their own move by whole grid steps.
pub fn drag_offset(b: &pcb::Board, ids: &[Id], press: Point, now: Point, grid: Coord) -> Point {
    grab_point(b, ids, press).map_or_else(|| snap(now - press, grid), |held| land(held, now - press, grid))
}
