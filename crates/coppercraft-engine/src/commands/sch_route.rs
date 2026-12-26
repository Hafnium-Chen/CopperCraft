//! Clean routes for `sch.connect`: a wire that never touches anything it should not.

use crate::{Error, Result};
use coppercraft_model::contact::ROUNDING;
use coppercraft_model::geom::{Coord, Point, Rect, distance_to_segment, mil, pt};
use coppercraft_model::sch::{self, Shape};

/// Everything on a sheet a new wire must keep clear of.
pub struct Obstacles {
    /// Connection points (pin ends, labels, power ports, junctions) with a name for the error.
    points: Vec<(Point, String)>,
    /// Pin stubs `(body end, wire end, name)`.
    stubs: Vec<(Point, Point, String)>,
    wires: Vec<Vec<Point>>,
    /// Symbol bodies (filled shapes), shrunk by 1 nm so touching the outline is allowed.
    bodies: Vec<(Rect, String)>,
}

impl Obstacles {
    pub fn of(sheet: &sch::Sheet) -> Self {
        let mut o = Obstacles { points: vec![], stubs: vec![], wires: vec![], bodies: vec![] };
        for item in &sheet.items {
            match &item.kind {
                sch::Kind::Component(c) => {
                    for p in c.symbol.pins.iter().filter(|p| p.part == 0 || p.part == c.part) {
                        let (a, h) = (c.placement.apply(p.at), c.placement.apply(p.hot()));
                        let name = format!("{}.{}", c.designator, p.number);
                        o.points.push((h, name.clone()));
                        o.stubs.push((a, h, name));
                    }
                    let mut r: Option<Rect> = None;
                    for s in &c.symbol.shapes {
                        let pts: Vec<Point> = match s {
                            Shape::Rect { a, b, filled: true, .. } | Shape::RoundRect { a, b, filled: true, .. } => vec![*a, *b],
                            Shape::Polygon { points, .. } if points.len() > 3 => points.clone(),
                            _ => continue,
                        };
                        for p in pts.into_iter().map(|p| c.placement.apply(p)) {
                            r = Some(match r { Some(r) => Rect { min: pt(r.min.x.min(p.x), r.min.y.min(p.y)), max: pt(r.max.x.max(p.x), r.max.y.max(p.y)) }, None => Rect { min: p, max: p } });
                        }
                    }
                    if let Some(r) = r {
                        o.bodies.push((Rect { min: pt(r.min.x + 1, r.min.y + 1), max: pt(r.max.x - 1, r.max.y - 1) }, c.designator.clone()));
                    }
                }
                sch::Kind::NetLabel(l) => o.points.push((l.at, format!("net label {}", l.text))),
                sch::Kind::PowerPort(p) => o.points.push((p.at, format!("power port {}", p.net))),
                sch::Kind::Junction { at } => o.points.push((*at, "a junction".into())),
                sch::Kind::Wire { points, .. } => o.wires.push(points.clone()),
                _ => {}
            }
        }
        o
    }

    /// How many bodies, wires and connection points of others are under the body of `designator`.
    pub fn crowding(&self, designator: &str) -> usize {
        self.bodies.iter().filter(|b| b.1 == designator).map(|(r, _)| {
            let under = |a: Point, b: Point| overlap(a, b, r.min, r.max);
            self.points.iter().filter(|p| under(p.0, p.0)).count()
                + self.bodies.iter().filter(|b| b.1 != designator && under(b.0.min, b.0.max)).count()
                + self.wires.iter().filter(|w| w.windows(2).any(|s| under(s[0], s[1]))).count()
        }).sum()
    }

    /// Why the segment `a`-`b` may not be drawn, or None when it is clean. `p` and `q` are the
    /// ends being connected: touching them is the point.
    fn blocked(&self, a: Point, b: Point, p: Point, q: Point) -> Option<String> {
        let on = |x: Point| distance_to_segment(x, a, b) <= ROUNDING;
        let end = |x: Point| x.distance(p) <= ROUNDING || x.distance(q) <= ROUNDING;
        for (x, name) in &self.points {
            if !end(*x) && on(*x) {
                return Some(format!("it would touch {name}"));
            }
        }
        for (s, h, name) in &self.stubs {
            if end(*h) {
                if on(*s) { return Some(format!("it would run back over the pin {name}")) }
            } else if overlap(a, b, *s, *h) {
                return Some(format!("it would run along pin {name}"));
            }
        }
        for (r, name) in &self.bodies {
            if overlap(a, b, r.min, r.max) {
                return Some(format!("it would cross the body of {name}"));
            }
        }
        for w in &self.wires {
            // A wire already touching one of our ends is the same net.
            let ours = w.windows(2).any(|s| distance_to_segment(p, s[0], s[1]) <= ROUNDING || distance_to_segment(q, s[0], s[1]) <= ROUNDING);
            if ours {
                continue;
            }
            // Crossing it in the middle is clean. An end or corner of either wire on the other joins
            // them, and wires that run along each other always have one.
            if w.iter().any(|x| on(*x)) || [a, b].iter().any(|x| w.windows(2).any(|s| distance_to_segment(*x, s[0], s[1]) <= ROUNDING)) {
                return Some("it would join a wire of another net".into());
            }
        }
        None
    }
}

/// Axis-aligned segments (or boxes) touching.
fn overlap(a: Point, b: Point, c: Point, d: Point) -> bool {
    a.x.min(b.x) <= c.x.max(d.x) && c.x.min(d.x) <= a.x.max(b.x) && a.y.min(b.y) <= c.y.max(d.y) && c.y.min(d.y) <= a.y.max(b.y)
}

fn tidy(mut v: Vec<Point>) -> Vec<Point> {
    v.dedup();
    let mut i = 1;
    while i + 1 < v.len() {
        let (a, b, c) = (v[i - 1], v[i], v[i + 1]);
        if (a.x == b.x && b.x == c.x) || (a.y == b.y && b.y == c.y) { v.remove(i); } else { i += 1 }
    }
    v
}

/// The cleanest route from `p` to `q`: an L (the preferred way first), then 3-segment
/// detours on the 100 mil grid, shortest first.
pub fn route(o: &Obstacles, p: Point, q: Point, vertical_first: bool, names: (&str, &str)) -> Result<Vec<Point>> {
    let g: Coord = mil(100.0);
    let h_first = vec![p, pt(q.x, p.y), q];
    let v_first = vec![p, pt(p.x, q.y), q];
    let mut cands = if vertical_first { vec![v_first, h_first] } else { vec![h_first, v_first] };
    let mut zs: Vec<Vec<Point>> = vec![];
    let (x0, x1, y0, y1) = (p.x.min(q.x) / g - 8, p.x.max(q.x) / g + 8, p.y.min(q.y) / g - 8, p.y.max(q.y) / g + 8);
    for m in x0..=x1 {
        zs.push(vec![p, pt(m * g, p.y), pt(m * g, q.y), q]);
    }
    for m in y0..=y1 {
        zs.push(vec![p, pt(p.x, m * g), pt(q.x, m * g), q]);
    }
    let len = |v: &[Point]| v.windows(2).map(|s| (s[0].x - s[1].x).abs() + (s[0].y - s[1].y).abs()).sum::<i64>();
    zs.sort_by_key(|v| (len(v), v.len()));
    cands.extend(zs);
    let mut first_reason = None;
    for c in cands {
        let c = tidy(c);
        if c.len() < 2 { continue }
        match c.windows(2).find_map(|s| o.blocked(s[0], s[1], p, q)) {
            None => return Ok(c),
            Some(why) => { first_reason.get_or_insert(why); }
        }
    }
    Err(Error::Refused(format!("no clean route from {} to {}: {}. Connect them with a net label or power port on each end instead (sch.place.net_label / sch.place.power_port), or move a part to open a channel", names.0, names.1, first_reason.unwrap_or_default())))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    /// Two pairs of pins that cross over (#376). Whatever was wired first, the second connection
    /// must not meet it at a corner or run along it: that would make one net of the two.
    #[test]
    fn crossing_connections_stay_two_nets() {
        for (right, low) in [(3500, 6300), (3500, 6100), (3100, 6300), (4000, 5900)] {
            for vertical_first in [false, true] {
                let mut s = crate::session();
                s.run("sch.sheet.add", json!({"name": "S"})).unwrap();
                for (d, x, y) in [("R1", 2200, 6500), ("R2", 2200, low), ("R3", right, low), ("R4", right, 6500)] {
                    s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": [format!("{x}mil"), format!("{y}mil")], "designator": d})).unwrap();
                }
                s.run("sch.connect", json!({"from": "R1.2", "to": "R3.1"})).unwrap();
                // Refusing is fine too; joining the nets is not.
                let second = s.run("sch.connect", json!({"from": "R2.2", "to": "R4.1", "vertical_first": vertical_first}));
                let nets = coppercraft_connect::netlist(&s.project).nets;
                let of = |d: &str, n: &str| nets.iter().position(|net| net.pins.iter().any(|p| p.designator == d && p.pin == n));
                assert_eq!(of("R1", "2"), of("R3", "1"));
                assert_ne!(of("R1", "2"), of("R2", "2"), "{right} {low} {vertical_first}: {second:?}");
                if let Ok(v) = second {
                    assert_eq!(of("R2", "2"), of("R4", "1"), "{v}");
                }
            }
        }
    }
}
