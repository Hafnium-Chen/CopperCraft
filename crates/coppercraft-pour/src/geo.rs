//! Polygon building blocks on i_overlay's i64 engine. Every curved shape is approximated from
//! the outside (tangent polygons), so a grown obstacle is never smaller than the true one.

use coppercraft_geom::{Point, distance_to_segment, pt};
use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay::{Overlay, ShapeType};
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::core::relate::IntRelate;
use i_overlay::i_float::int::point::IntPoint;

pub type Ip = IntPoint<i64>;
pub type Contour = Vec<Ip>;
pub type Shape = Vec<Contour>;
pub type Shapes = Vec<Shape>;

/// Extra nanometres added to every radius, to absorb rounding to the integer grid.
const ROUND: f64 = 2.0;

pub fn ip(p: Point) -> Ip {
    IntPoint::new(p.x, p.y)
}

pub fn ipf(x: f64, y: f64) -> Ip {
    IntPoint::new(x.round() as i64, y.round() as i64)
}

pub fn point(p: Ip) -> Point {
    pt(p.x, p.y)
}

fn signed_area(c: &[Ip]) -> f64 {
    let mut a = 0.0;
    for i in 0..c.len() {
        let (p, q) = (c[i], c[(i + 1) % c.len()]);
        a += p.x as f64 * q.y as f64 - q.x as f64 * p.y as f64;
    }
    a / 2.0
}

/// A ring as a contour wound counter-clockwise (`ccw`) or clockwise.
pub fn ring(pts: &[Point], ccw: bool) -> Contour {
    let mut c: Contour = pts.iter().map(|p| ip(*p)).collect();
    if (signed_area(&c) > 0.0) != ccw {
        c.reverse();
    }
    c
}

/// Rings of a polygon with holes: outline counter-clockwise, holes clockwise.
pub fn polygon(rings: &[Vec<Point>]) -> Vec<Contour> {
    rings.iter().enumerate().filter(|(_, r)| r.len() >= 3).map(|(i, r)| ring(r, i == 0)).collect()
}

fn segments(r: f64, tol: f64, sweep: f64) -> usize {
    let r = r.max(1.0);
    let step = 2.0 * (1.0 - (tol / r).min(1.0)).acos();
    ((sweep / step.max(1e-3)).ceil() as usize).clamp(8, 512)
}

/// A polygon around a circle: its edges are tangent to the circle, so it contains the circle.
pub fn circle(c: (f64, f64), r: f64, tol: f64) -> Contour {
    let r = r + ROUND;
    let n = segments(r, tol, std::f64::consts::TAU);
    let step = std::f64::consts::TAU / n as f64;
    let big = r / (step / 2.0).cos();
    (0..n).map(|i| {
        let a = step * i as f64;
        ipf(c.0 + big * a.cos(), c.1 + big * a.sin())
    }).collect()
}

/// A rectangle around a segment, `r` either side, counter-clockwise.
pub fn bar(a: (f64, f64), b: (f64, f64), r: f64) -> Option<Contour> {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = dx.hypot(dy);
    if len < 1.0 {
        return None;
    }
    let r = r + ROUND;
    let (nx, ny) = (-dy / len * r, dx / len * r);
    Some(vec![ipf(a.0 - nx, a.1 - ny), ipf(b.0 - nx, b.1 - ny), ipf(b.0 + nx, b.1 + ny), ipf(a.0 + nx, a.1 + ny)])
}

/// Every point within `r` of segment `a`..`b`.
pub fn capsule(a: (f64, f64), b: (f64, f64), r: f64, tol: f64, out: &mut Vec<Contour>) {
    if r <= 0.0 {
        return;
    }
    out.push(circle(a, r, tol));
    if let Some(bar) = bar(a, b, r) {
        out.push(bar);
        out.push(circle(b, r, tol));
    }
}

/// Every point within `r` of a closed ring's boundary.
///
/// The bars of the two edges at a vertex already cover the disc around it except for a wedge
/// on the outside of the turn, so each vertex adds only that wedge (a fan tangent to the
/// circle) instead of a whole circle. Fills have thousands of short edges along their arcs,
/// and a full circle at each made the union, and so every pour and DRC, seconds long.
pub fn stroke_ring(c: &[Ip], r: f64, tol: f64, out: &mut Vec<Contour>) {
    if r <= 0.0 {
        return;
    }
    let f = |p: Ip| (p.x as f64, p.y as f64);
    let n = c.len();
    for i in 0..n {
        let (o, p, q) = (f(c[(i + n - 1) % n]), f(c[i]), f(c[(i + 1) % n]));
        if let Some(b) = bar(p, q, r) {
            out.push(b);
        }
        let (e1, e2) = ((p.0 - o.0, p.1 - o.1), (q.0 - p.0, q.1 - p.1));
        if e1.0.hypot(e1.1) < 1.0 || e2.0.hypot(e2.1) < 1.0 {
            out.push(circle(p, r, tol));
            continue;
        }
        let (a1, a2) = (e1.1.atan2(e1.0), e2.1.atan2(e2.0));
        let turn = (a2 - a1 + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI;
        if turn.abs() < 1e-9 {
            continue;
        }
        // The gap is between the two edges' normals on the outside of the turn: the right-hand
        // normals for a left turn, swept counter-clockwise; the left-hand ones for a right turn,
        // swept from the second edge's normal.
        let start = if turn > 0.0 { a1 - std::f64::consts::FRAC_PI_2 } else { a2 + std::f64::consts::FRAC_PI_2 };
        out.push(wedge(p, r, tol, start, turn.abs()));
    }
}

/// How far a ring's points may be from the straight pieces [`thinned`] makes of it, in nanometres.
const STRAY: f64 = 2000.0;

/// Whether the ring has many edges far shorter than `r`, as traced artwork and halftone dots have.
/// The bars around them all lie on each other.
pub fn tiny_edges(c: &[Ip], r: f64) -> bool {
    let n = c.len();
    n >= 16 && (0..n).map(|i| point(c[i]).distance(point(c[(i + 1) % n]))).sum::<f64>() < n as f64 * r / 4.0
}

/// [`stroke_ring`] with runs of points left out where the rest pass within [`STRAY`] of them, and
/// that much wider, so it holds all the exact one does, joined to one outline. For crowds of
/// [`tiny_edges`]: a cut pays for every pair of bars that cross, and thousands on one spot take minutes.
pub fn stroke_thinned(c: &[Ip], r: f64, tol: f64, out: &mut Vec<Contour>) {
    let mut bars = vec![];
    stroke_ring(&thinned(c), r + STRAY, tol, &mut bars);
    out.extend(union(&bars).into_iter().flatten());
}

fn thinned(c: &[Ip]) -> Vec<Ip> {
    const RUN: usize = 200;
    let n = c.len();
    let (mut out, mut i) = (vec![c[0]], 0);
    while i < n {
        let ok = |j: usize| (i + 1..j).all(|k| distance_to_segment(point(c[k]), point(c[i]), point(c[j % n])) <= STRAY);
        let mut j = i + 1;
        while j < n && j - i < RUN && ok(j + 1) {
            j += 1;
        }
        if j < n {
            out.push(c[j]);
        }
        i = j;
    }
    out
}

/// A counter-clockwise fan from `c` around the arc of radius `r` from angle `start` through
/// `sweep`, its outer edges tangent to the circle so it contains the true sector.
fn wedge(c: (f64, f64), r: f64, tol: f64, start: f64, sweep: f64) -> Contour {
    let r = r + ROUND;
    let full = segments(r, tol, std::f64::consts::TAU);
    let k = ((sweep / std::f64::consts::TAU * full as f64).ceil() as usize).max(1);
    let step = sweep / k as f64;
    let big = r / (step / 2.0).cos();
    let mut pts = vec![ipf(c.0, c.1), ipf(c.0 + r * start.cos(), c.1 + r * start.sin())];
    for j in 0..k {
        let a = start + step * (j as f64 + 0.5);
        pts.push(ipf(c.0 + big * a.cos(), c.1 + big * a.sin()));
    }
    let end = start + sweep;
    pts.push(ipf(c.0 + r * end.cos(), c.1 + r * end.sin()));
    pts
}

/// Resolve loose contours into shapes. Contours combine by non-zero winding, so a clockwise
/// hole only cancels the outline it sits in.
pub fn union(contours: &[Contour]) -> Shapes {
    if contours.is_empty() {
        return vec![];
    }
    let mut o: Overlay<i64> = Overlay::new(contours.iter().map(Vec::len).sum());
    for c in contours {
        o.add_contour(c, ShapeType::Subject);
    }
    o.overlay(OverlayRule::Subject, FillRule::NonZero)
}

/// Cuts many contours out of an area, a batch at a time. Cutting them all at once holds each
/// crossing of each pair of overlapping contours: gigabytes for a layer of a big board. Each batch
/// is cut as drawn: joining batches first and then the results can lose a corner.
pub struct Cutter {
    batch: usize,
    left: Shapes,
    waiting: Vec<Contour>,
    points: usize,
}

impl Cutter {
    /// Cuts `area` whenever `batch` points are waiting.
    pub fn new(area: Shapes, batch: usize) -> Cutter {
        Cutter { batch, left: area, waiting: vec![], points: 0 }
    }

    /// Cut out the contours `draw` pushes. They stay in one batch, because a hole only cancels the
    /// outline it is cut with.
    pub fn cut(&mut self, draw: impl FnOnce(&mut Vec<Contour>)) {
        let from = self.waiting.len();
        draw(&mut self.waiting);
        self.points += self.waiting[from..].iter().map(Vec::len).sum::<usize>();
        if self.points >= self.batch {
            self.flush();
        }
    }

    fn flush(&mut self) {
        if !self.left.is_empty() && !self.waiting.is_empty() {
            let mut o: Overlay<i64> = Overlay::new(self.points + self.left.iter().flatten().map(Vec::len).sum::<usize>());
            for c in self.left.iter().flatten() {
                o.add_contour(c, ShapeType::Subject);
            }
            for c in &self.waiting {
                o.add_contour(c, ShapeType::Clip);
            }
            self.left = o.overlay(OverlayRule::Difference, FillRule::NonZero);
        }
        self.waiting.clear();
        self.points = 0;
    }

    pub fn finish(mut self) -> Shapes {
        self.flush();
        self.left
    }
}

pub fn op(a: &Shapes, b: &Shapes, rule: OverlayRule) -> Shapes {
    if b.is_empty() {
        return match rule {
            OverlayRule::Intersect => vec![],
            _ => a.clone(),
        };
    }
    if a.is_empty() {
        return match rule {
            OverlayRule::Union => b.clone(),
            _ => vec![],
        };
    }
    Overlay::from_subj_and_clip(a, b).overlay(rule, FillRule::NonZero)
}

/// The outlines of what the ring `now` covers and `was` did not.
pub fn added(was: &[Point], now: &[Point]) -> Vec<Vec<Point>> {
    let shapes = |r| union(&[ring(r, true)]);
    let new = op(&shapes(now), &shapes(was), OverlayRule::Difference);
    new.into_iter().filter_map(|s| Some(s.into_iter().next()?.into_iter().map(point).collect())).collect()
}

pub fn overlaps(a: &Shape, b: &Shapes) -> bool {
    !b.is_empty() && a.interiors_intersect(b)
}

/// Morphological opening by a disc of radius `r`: drops necks and slivers narrower than `2r`.
/// The result never leaves `f`.
pub fn open(f: &Shapes, r: f64, tol: f64) -> Shapes {
    if r <= 0.0 || f.is_empty() {
        return f.clone();
    }
    let mut band = vec![];
    for c in f.iter().flatten() {
        stroke_ring(c, r, tol, &mut band);
    }
    let eroded = op(f, &union(&band), OverlayRule::Difference);
    if eroded.is_empty() {
        return vec![];
    }
    let mut grown: Vec<Contour> = eroded.iter().flatten().cloned().collect();
    for c in eroded.iter().flatten() {
        stroke_ring(c, r, tol, &mut grown);
    }
    op(&union(&grown), f, OverlayRule::Intersect)
}

pub fn area(s: &Shape) -> f64 {
    s.iter().map(|c| signed_area(c)).sum()
}

/// An axis-aligned box on the integer grid.
#[derive(Clone, Copy, Debug)]
pub struct Bounds {
    pub lo: Ip,
    pub hi: Ip,
}

/// The box around some points.
pub fn bounds<'a>(pts: impl IntoIterator<Item = &'a Ip>) -> Bounds {
    let mut b = Bounds { lo: IntPoint::new(i64::MAX, i64::MAX), hi: IntPoint::new(i64::MIN, i64::MIN) };
    for p in pts {
        (b.lo.x, b.lo.y, b.hi.x, b.hi.y) = (b.lo.x.min(p.x), b.lo.y.min(p.y), b.hi.x.max(p.x), b.hi.y.max(p.y));
    }
    b
}

impl Bounds {
    pub fn grow(self, d: i64) -> Self {
        Bounds { lo: IntPoint::new(self.lo.x - d, self.lo.y - d), hi: IntPoint::new(self.hi.x + d, self.hi.y + d) }
    }
    pub fn meets(&self, o: &Bounds) -> bool {
        self.lo.x <= o.hi.x && o.lo.x <= self.hi.x && self.lo.y <= o.hi.y && o.lo.y <= self.hi.y
    }
    pub fn has(&self, p: Ip) -> bool {
        self.lo.x <= p.x && p.x <= self.hi.x && self.lo.y <= p.y && p.y <= self.hi.y
    }
    /// The box as a counter-clockwise contour.
    pub fn contour(&self) -> Contour {
        vec![self.lo, IntPoint::new(self.hi.x, self.lo.y), self.hi, IntPoint::new(self.lo.x, self.hi.y)]
    }
}

/// Loose contours, combined by non-zero winding, to test shapes against.
pub struct Pieces {
    /// Each contour with its box and, where it has one, a grid point well inside it.
    contours: Vec<(Bounds, Contour, Option<Ip>)>,
}

impl Pieces {
    pub fn new(contours: Vec<Contour>) -> Self {
        // A clockwise ring is a hole: a middle in one may not be copper at all.
        let holes: Vec<(Bounds, Contour)> = contours.iter().filter(|c| signed_area(c) <= 0.0).map(|c| (bounds(c), c.clone())).collect();
        let solid = |m: &Ip| !holes.iter().any(|(b, h)| b.has(*m) && inside(std::slice::from_ref(h), *m));
        Pieces { contours: contours.into_iter().map(|c| (bounds(&c), middle(&c).filter(solid), c)).map(|(b, m, c)| (b, c, m)).collect() }
    }

    /// Whether `sh` and the contours share any area. A contour whose middle is inside `sh` settles
    /// it, which almost every piece of a fill finds at once; only the rest pay for an overlay, and
    /// then only with the contours near them.
    pub fn overlap(&self, sh: &Shape) -> bool {
        let b = bounds(sh.iter().flatten());
        if self.contours.iter().any(|(_, _, m)| m.is_some_and(|m| b.has(m) && inside(sh, m))) {
            return true;
        }
        let near: Vec<Contour> = self.contours.iter().filter(|(r, ..)| r.meets(&b)).map(|(_, c, _)| c.clone()).collect();
        overlaps(sh, &union(&near))
    }
}

/// The mean of the vertices of a convex counter-clockwise contour, if that is strictly inside it.
fn middle(c: &Contour) -> Option<Ip> {
    let n = c.len();
    let turn = |i: usize| {
        let (a, b, d) = (c[i], c[(i + 1) % n], c[(i + 2) % n]);
        i128::from(b.x - a.x) * i128::from(d.y - b.y) - i128::from(b.y - a.y) * i128::from(d.x - b.x)
    };
    if n < 3 || (0..n).any(|i| turn(i) < 0) {
        return None;
    }
    let m = IntPoint::new(c.iter().map(|p| p.x).sum::<i64>() / n as i64, c.iter().map(|p| p.y).sum::<i64>() / n as i64);
    inside(std::slice::from_ref(c), m).then_some(m)
}

/// Whether `p` is strictly inside the rings (outline and holes, even-odd); a point on an edge is not.
pub fn inside(rings: &[Contour], p: Ip) -> bool {
    let mut odd = false;
    for c in rings {
        for i in 0..c.len() {
            let (a, b) = (c[i], c[(i + 1) % c.len()]);
            if a.y.min(b.y) > p.y || a.y.max(b.y) < p.y {
                continue;
            }
            let side = i128::from(b.x - a.x) * i128::from(p.y - a.y) - i128::from(b.y - a.y) * i128::from(p.x - a.x);
            if side == 0 && a.x.min(b.x) <= p.x && p.x <= a.x.max(b.x) {
                return false;
            }
            if (a.y > p.y) != (b.y > p.y) && (side > 0) == (b.y > a.y) {
                odd = !odd;
            }
        }
    }
    odd
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cutting_in_batches_keeps_few_points_and_every_hole() {
        let draw = |i: usize, out: &mut Vec<Contour>| {
            let x = (i * 1000) as i64;
            let square = |r: i64| vec![pt(x - r, -r), pt(x + r, -r), pt(x + r, r), pt(x - r, r)];
            // Every tenth is a frame whose hole the small squares reach only in part.
            if i.is_multiple_of(10) { out.extend(polygon(&[square(4000), square(3000)])) } else { out.extend(polygon(&[square(600)])) }
        };
        let area = vec![vec![Bounds { lo: ip(pt(-9000, -9000)), hi: ip(pt(1_009_000, 9000)) }.contour()]];
        let mut all = vec![];
        let mut cutter = Cutter::new(area.clone(), 100);
        for i in 0..1000 {
            draw(i, &mut all);
            cutter.cut(|out| draw(i, out));
            assert!(cutter.points < 100, "{} points wait", cutter.points);
        }
        let (whole, batched) = (op(&area, &union(&all), OverlayRule::Difference), cutter.finish());
        assert!(whole.len() > 1, "the frames leave copper in their holes");
        assert!(op(&whole, &batched, OverlayRule::Xor).is_empty(), "the same area either way");
    }
}
