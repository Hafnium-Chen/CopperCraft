//! Copper shapes reduced to segments with a radius plus optional filled rings, and the distance
//! between two of them.

use coppercraft_geom::{Point, Rect, pt, ring_contains};

/// A copper shape: segments with a radius, plus optional filled rings.
#[derive(Clone, Debug)]
pub struct Geo {
    pub segs: Vec<(Point, Point)>,
    /// Half width: a track is a segment with a radius, a round pad a zero length one.
    pub r: f64,
    /// Filled rings, even-odd (outline first, then holes). Empty for strokes.
    pub rings: Vec<Vec<Point>>,
    ring_bounds: Vec<Rect>,
    /// Bounds of the segments alone.
    pub core: Rect,
    /// Bounds including the radius.
    pub bbox: Rect,
}

impl Geo {
    /// A segment of width `width` with round ends.
    pub fn capsule(a: Point, b: Point, width: i64) -> Geo {
        let r = width as f64 / 2.0;
        let core = Rect::new(a, b);
        Geo { segs: vec![(a, b)], r, rings: vec![], ring_bounds: vec![], core, bbox: core.inflate(r.ceil() as i64) }
    }

    /// Filled rings, even-odd (outline first, then holes).
    pub fn polygon(rings: Vec<Vec<Point>>) -> Geo {
        let mut segs = vec![];
        let mut core = Rect::EMPTY;
        for ring in &rings {
            for i in 0..ring.len() {
                segs.push((ring[i], ring[(i + 1) % ring.len()]));
                core.add(ring[i]);
            }
        }
        let ring_bounds = rings.iter().map(|ring| ring.iter().copied().collect()).collect();
        Geo { segs, r: 0.0, rings, ring_bounds, core, bbox: core }
    }

    fn filled_contains(&self, p: Point) -> bool {
        self.rings.iter().zip(&self.ring_bounds).filter(|(ring, bounds)| {
            bounds.contains(p) && ring_contains(ring, p)
        }).count() % 2 == 1
    }
}

fn rect_gap(a: Rect, b: Rect) -> f64 {
    let dx = (a.min.x - b.max.x).max(b.min.x - a.max.x).max(0);
    let dy = (a.min.y - b.max.y).max(b.min.y - a.max.y).max(0);
    (dx as f64).hypot(dy as f64)
}

fn project(p: Point, a: Point, b: Point) -> (f64, (f64, f64)) {
    let (ax, ay) = (a.x as f64, a.y as f64);
    let (dx, dy) = (b.x as f64 - ax, b.y as f64 - ay);
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 { 0.0 } else { (((p.x as f64 - ax) * dx + (p.y as f64 - ay) * dy) / len2).clamp(0.0, 1.0) };
    let q = (ax + dx * t, ay + dy * t);
    ((p.x as f64 - q.0).hypot(p.y as f64 - q.1), q)
}

fn crosses(a: Point, b: Point, c: Point, d: Point) -> bool {
    let o = |p: Point, q: Point, r: Point| (q - p).cross(r - p).signum();
    let (o1, o2, o3, o4) = (o(a, b, c), o(a, b, d), o(c, d, a), o(c, d, b));
    o1 * o2 < 0 && o3 * o4 < 0
}

/// Distance between two segments and the midpoint of the closest pair of points.
fn seg_closest(a: Point, b: Point, c: Point, d: Point) -> (f64, (f64, f64)) {
    if crosses(a, b, c, d) {
        let (r, s) = (b - a, d - c);
        let den = r.cross(s) as f64;
        let t = (c - a).cross(s) as f64 / den;
        return (0.0, (a.x as f64 + r.x as f64 * t, a.y as f64 + r.y as f64 * t));
    }
    let mut best = (f64::INFINITY, (0.0, 0.0));
    for (p, s, e) in [(a, c, d), (b, c, d), (c, a, b), (d, a, b)] {
        let (dist, q) = project(p, s, e);
        if dist < best.0 {
            best = (dist, ((p.x as f64 + q.0) / 2.0, (p.y as f64 + q.1) / 2.0));
        }
    }
    best
}

/// Whether the shapes touch within a nonnegative tolerance. Skip irrelevant
/// edges and stop at the first contact, since connectivity needs no marker.
pub fn touches(a: &Geo, b: &Geo, tolerance: f64) -> bool {
    if b.segs.first().is_some_and(|&(p, _)| a.filled_contains(p))
        || a.segs.first().is_some_and(|&(p, _)| b.filled_contains(p))
    {
        return true;
    }
    let margin = (a.r + b.r + tolerance).ceil() as i64;
    for &(p, q) in &a.segs {
        let bounds = Rect::new(p, q);
        let near = Rect {
            min: pt(bounds.min.x.saturating_sub(margin), bounds.min.y.saturating_sub(margin)),
            max: pt(bounds.max.x.saturating_add(margin), bounds.max.y.saturating_add(margin)),
        };
        if !near.intersects(&b.core) {
            continue;
        }
        for &(c, d) in &b.segs {
            if near.intersects(&Rect::new(c, d)) && seg_closest(p, q, c, d).0 - a.r - b.r <= tolerance {
                return true;
            }
        }
    }
    false
}

/// Edge to edge distance (negative when they overlap) and a point near where it is smallest.
pub fn distance(a: &Geo, b: &Geo) -> (f64, Point) {
    let mut best = (f64::INFINITY, (0.0, 0.0));
    for &(p, q) in &a.segs {
        if rect_gap(Rect::new(p, q), b.core) > best.0 {
            continue;
        }
        for &(c, d) in &b.segs {
            let r = seg_closest(p, q, c, d);
            if r.0 < best.0 {
                best = r;
            }
        }
    }
    let mut d = best.0 - a.r - b.r;
    let mut at = pt(best.1.0.round() as i64, best.1.1.round() as i64);
    // One shape inside the other's fill: the marker goes on the inner shape (the middle of its
    // own bounds), not on the outer one's first corner.
    let b_in_a = !a.rings.is_empty() && b.segs.first().is_some_and(|s| a.filled_contains(s.0));
    let a_in_b = !b.rings.is_empty() && a.segs.first().is_some_and(|s| b.filled_contains(s.0));
    if (b_in_a || a_in_b) && d > 0.0 {
        d = 0.0;
        let c = if b_in_a { b.core } else { a.core };
        at = pt((c.min.x + c.max.x) / 2, (c.min.y + c.max.y) / 2);
    }
    (d, at)
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contact_query_matches_distance_for_crossings_clearances_and_filled_rings() {
        let square = |lo, hi| vec![pt(lo, lo), pt(lo, hi), pt(hi, hi), pt(hi, lo)];
        let ring = Geo::polygon(vec![square(0, 100), square(25, 75)]);
        assert!(touches(&ring, &Geo::capsule(pt(20, 50), pt(20, 50), 0), 1.0));
        assert!(!touches(&ring, &Geo::capsule(pt(50, 50), pt(50, 50), 0), 1.0));
        let mut shapes = vec![ring, Geo::polygon(vec![square(30, 60)]), Geo::polygon(vec![square(50, 90)])];
        for x in -5..=105 {
            shapes.push(Geo::capsule(pt(x, 50), pt(x, 50), 5));
        }
        shapes.push(Geo::capsule(pt(-20, 50), pt(120, 50), 1));
        shapes.push(Geo::capsule(pt(20, 20), pt(80, 80), 3));
        shapes.push(Geo::capsule(pt(50, -20), pt(50, -4), 6));
        shapes.push(Geo::capsule(pt(50, -20), pt(50, -5), 9));
        for a in &shapes {
            for b in &shapes {
                assert_eq!(touches(a, b, 1.0), distance(a, b).0 <= 1.0, "{a:?} versus {b:?}");
            }
        }
    }

    #[test]
    fn contact_bounds_do_not_overflow_at_coordinate_limits() {
        for x in [i64::MIN, i64::MAX] {
            let point = Geo::capsule(pt(x, 0), pt(x, 0), 0);
            assert!(touches(&point, &point, 1.0));
        }
    }
}
