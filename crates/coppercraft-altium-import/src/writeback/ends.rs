//! Where things on a sheet connect, in the steps of Altium's files (1/10000 mil, 2.54 nm).
//!
//! Altium adds up where a pin, port or sheet entry ends from two numbers, and joins it to a wire
//! only when the sum is the wire's own number. On a sheet drawn in millimetres neither is a whole
//! step, so the two are written to add up to where the wire is.

use coppercraft_model::contact::on_edge;
use coppercraft_model::geom::{Point, pt};
use coppercraft_model::sch::{Kind, Port, Sheet, Side};
use std::collections::HashSet;

/// Nanometres to the nearest step, in 1/100000 mil (a step is 10 of those).
pub(crate) fn e5(nm: i64) -> i64 {
    let n = i128::from(nm) * 100;
    ((n + if n >= 0 { 127 } else { -127 }) / 254 * 10) as i64
}

/// A point in 1/100000 mil.
pub(super) type At5 = (i64, i64);

/// The way a pin points for the low two bits of its PINCONGLOMERATE.
pub(super) fn way(quarter: i64) -> At5 {
    [(1, 0), (0, 1), (-1, 0), (0, -1)][quarter.rem_euclid(4) as usize]
}

/// The points of a sheet that its file holds as they are: corners of wires and buses, and the
/// places of junctions, power ports and labels.
#[derive(Default)]
pub(super) struct Ends(HashSet<Point>);

impl Ends {
    pub fn new(sheet: &Sheet) -> Ends {
        let mut at = HashSet::new();
        for i in &sheet.items {
            match &i.kind {
                Kind::Wire { points, .. } | Kind::Bus { points, .. } | Kind::SignalHarness { points, .. } => at.extend(points),
                Kind::Junction { at: p } => _ = at.insert(*p),
                Kind::PowerPort(p) => _ = at.insert(p.at),
                Kind::NetLabel(l) => _ = at.insert(l.at),
                _ => {}
            }
        }
        Ends(at)
    }

    /// The step the end `p` of a pin, port or entry goes on: that of what it meets. Read from an
    /// Altium file, `p` is the sum of two rounded numbers, so it can be a nanometre off that.
    pub fn e5(&self, p: Point) -> At5 {
        let near = (0..9).map(|k| p + pt(k % 3 - 1, k / 3 - 1)).filter(|q| self.0.contains(q));
        let q = near.min_by_key(|q| (q.x - p.x).abs() + (q.y - p.y).abs()).unwrap_or(p);
        (e5(q.x), e5(q.y))
    }

    /// Where to put a pin from `at` to `hot` that points `way`, and its length.
    pub fn pin(&self, at: Point, hot: Point, way: At5) -> (At5, i64) {
        let end = self.e5(hot);
        let length = (end.0 - e5(at.x)) * way.0 + (end.1 - e5(at.y)) * way.1;
        ((end.0 - way.0 * length, end.1 - way.1 * length), length)
    }

    /// The width of a port.
    pub fn width(&self, p: &Port) -> i64 {
        let [_, far] = coppercraft_model::contact::port_ends(p);
        let end = self.e5(far);
        if p.vertical { end.1 - e5(p.at.y) } else { end.0 - e5(p.at.x) }
    }

    /// The size of a box with its top left at `at`, and how far down (or along) its edge each of
    /// `entries` (side, offset) is.
    pub fn edges(&self, at: Point, size: Point, entries: &[(Side, i64)]) -> (At5, Vec<i64>) {
        let (x, y) = (e5(at.x), e5(at.y));
        let mut far = (e5(at.x + size.x), e5(at.y - size.y));
        let mut down = vec![];
        for &(side, offset) in entries.iter().rev() {
            let p = self.e5(on_edge(at, size, side, offset));
            match side {
                Side::Right => far.0 = p.0,
                Side::Bottom => far.1 = p.1,
                Side::Left | Side::Top => {}
            }
            down.push(if matches!(side, Side::Left | Side::Right) { y - p.1 } else { p.0 - x });
        }
        down.reverse();
        ((far.0 - x, y - far.1), down)
    }
}

/// An entry's distance from the top as Altium keeps it: whole 100 mil, and millionths of that.
pub(super) fn from_top(e5: i64) -> (i64, i64) {
    (e5.div_euclid(10_000_000), e5.rem_euclid(10_000_000) / 10)
}
