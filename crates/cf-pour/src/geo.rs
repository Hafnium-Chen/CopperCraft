//! Polygon building blocks on i_overlay's i64 engine. Every curved shape is approximated from
//! the outside (tangent polygons), so a grown obstacle is never smaller than the true one.

use cf_geom::{Point, pt};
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
pub fn stroke_ring(c: &[Ip], r: f64, tol: f64, out: &mut Vec<Contour>) {
    if r <= 0.0 {
        return;
    }
    for i in 0..c.len() {
        let (p, q) = (c[i], c[(i + 1) % c.len()]);
        out.push(circle((p.x as f64, p.y as f64), r, tol));
        if let Some(b) = bar((p.x as f64, p.y as f64), (q.x as f64, q.y as f64), r) {
            out.push(b);
        }
    }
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
