//! Where things on a sheet connect, in the steps of Altium's files (1/10000 mil, 2.54 nm).
//!
//! Altium adds up where a pin, port or sheet entry ends from two numbers, and joins it to a wire
//! only when the sum is the wire's own number. On a sheet drawn in millimetres neither is a whole
//! step, so the two are written to add up to where the wire is.

use coppercraft_model::contact::{entry_point, harness_entry_point, on_edge, port_ends};
use coppercraft_model::geom::{Point, pt};
use coppercraft_model::sch::{Kind, Port, Sheet, Side};
use std::collections::{HashMap, HashSet};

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

/// Where the things of a sheet meet. Read from an Altium file, an end is the sum of two rounded
/// numbers, so two ends at one place can be a nanometre apart, and then on two steps once they are
/// moved. Each place is held here once, so that all that meets there goes on one step.
#[derive(Default)]
pub(super) struct Ends {
    at: HashSet<Point>,
    /// The level pieces of lines by their y, and the upright ones by their x: from, to.
    level: HashMap<i64, Vec<(i64, i64)>>,
    upright: HashMap<i64, Vec<(i64, i64)>>,
}

impl Ends {
    pub fn new(sheet: &Sheet) -> Ends {
        let mut e = Ends::default();
        // What its file holds as it is comes first: the corners of lines, then what has one place.
        for i in &sheet.items {
            if let Kind::Wire { points, .. } | Kind::Bus { points, .. } | Kind::SignalHarness { points, .. } = &i.kind {
                e.at.extend(points);
                for w in points.windows(2) {
                    if w[0].y == w[1].y {
                        e.level.entry(w[0].y).or_default().push((w[0].x.min(w[1].x), w[0].x.max(w[1].x)));
                    } else if w[0].x == w[1].x {
                        e.upright.entry(w[0].x).or_default().push((w[0].y.min(w[1].y), w[0].y.max(w[1].y)));
                    }
                }
            }
        }
        for i in &sheet.items {
            match &i.kind {
                Kind::Junction { at } => _ = e.at.insert(*at),
                Kind::PowerPort(p) => _ = e.at.insert(p.at),
                Kind::NetLabel(l) => _ = e.at.insert(l.at),
                Kind::Port(p) => _ = e.at.insert(p.at),
                _ => {}
            }
        }
        // Then the ends that are added up, those that can only go along an edge first.
        for i in &sheet.items {
            match &i.kind {
                Kind::Port(p) => e.meet(port_ends(p)[1]),
                Kind::SheetSymbol(s) => s.entries.iter().for_each(|x| e.meet(entry_point(s, x))),
                Kind::HarnessConnector(c) => {
                    c.entries.iter().for_each(|x| e.meet(harness_entry_point(c, x)));
                    c.exit.iter().for_each(|&x| e.meet(on_edge(c.at, c.size, c.side, x)));
                }
                _ => {}
            }
        }
        for i in &sheet.items {
            if let Kind::Component(c) = &i.kind {
                c.symbol.pins.iter().for_each(|p| e.meet(c.placement.apply(p.hot())));
            }
        }
        e
    }

    /// An end at `p`, which is a place of its own unless something is there.
    fn meet(&mut self, p: Point) {
        let q = self.place(p);
        self.at.insert(q);
    }

    /// The place `p` is at, give or take a nanometre each way: that of what is there, or on the
    /// side of the line that runs past it.
    fn place(&self, p: Point) -> Point {
        let near = (0..9).map(|k| p + pt(k % 3 - 1, k / 3 - 1)).filter(|q| self.at.contains(q));
        if let Some(q) = near.min_by_key(|q| (q.x - p.x).abs() + (q.y - p.y).abs()) {
            return q;
        }
        let on = |lines: &HashMap<i64, Vec<(i64, i64)>>, across: i64, along: i64| {
            [0, -1, 1].map(|d| across + d).into_iter().find(|a| lines.get(a).is_some_and(|l| l.iter().any(|&(from, to)| (from..=to).contains(&along)))).unwrap_or(across)
        };
        pt(on(&self.upright, p.x, p.y), on(&self.level, p.y, p.x))
    }

    /// The step the end `p` of a pin, port or entry goes on: that of what it meets.
    pub fn e5(&self, p: Point) -> At5 {
        let q = self.place(p);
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
        let [_, far] = port_ends(p);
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
