//! Objects between grid points, where a wire that looks joined misses them.

use super::{View, loc, report};
use crate::commands::check::ErcViolation;
use coppercraft_model::geom::Point;
use coppercraft_model::sch;

/// The finest usual grids: 10 mil, and 0.1 mm for sheets drawn in millimetres.
const GRIDS: [i64; 2] = [254_000, 100_000];
/// Rounding of imported coordinates.
const SLACK: i64 = 1_000;

fn on_grid(at: Point) -> bool {
    GRIDS.iter().any(|g| [at.x, at.y].iter().all(|v| (v + SLACK).rem_euclid(*g) <= 2 * SLACK))
}

pub(super) fn check(v: &View, out: &mut Vec<ErcViolation>) {
    for item in &v.sheet.items {
        let at = match &item.kind {
            sch::Kind::Component(c) => c.placement.at,
            sch::Kind::Port(x) => x.at,
            sch::Kind::PowerPort(x) => x.at,
            _ => continue,
        };
        if !on_grid(at) {
            let near = |v: i64| (v + GRIDS[0] / 2).div_euclid(GRIDS[0]) * GRIDS[0];
            report(out, "off_grid", v.spot(item, at), format!("{} on {} at {} is off the grid, so wires drawn on the grid miss it", coppercraft_model::frame::item_name(item), v.sheet.name, loc(at)), format!("move it onto the grid, for example to ({}, {}), and draw its wires again (edit.move)", near(at.x), near(at.y)));
        }
    }
}
