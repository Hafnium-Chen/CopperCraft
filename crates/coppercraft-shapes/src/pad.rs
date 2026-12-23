//! A pad as points. This is the one place that turns rounded corners into straight pieces.

use coppercraft_geom::{Coord, Point, pt};
use coppercraft_model::outline::oriented_box;
use coppercraft_model::pcb::PadShape;

/// How a rounded corner becomes straight pieces, and so which way it is wrong. Each user picks:
///
/// - DRC, `Inside(6)`: up to 0.86% of the corner's radius short (2.1 um at 0.25 mm), so the corner
///   never fails a gap drawn exactly at its rule. A gap too small by less than that can pass.
/// - Pours, `Outside(8)`: up to 0.48% over, so poured copper keeps at least its clearance.
/// - Gerbers, `Inside(8)`, only for a pad turned off the axes. Others flash the true shape.
/// - Drawings and 3D, `Inside(8)`.
#[derive(Clone, Copy)]
pub enum Corners {
    /// So many chords between points on the arc: the polygon is inside the pad.
    Inside(u32),
    /// So many tangent points along the arc: the polygon covers the pad.
    Outside(u32),
}

pub enum PadOutline {
    /// Everything within half of `.2` of the line: a round or oval pad, exactly.
    Line(Point, Point, Coord),
    Ring(Vec<Point>),
}

/// The corner radius of a rounded rectangle pad with corners of `pct` percent.
pub fn corner_radius(size: Point, pct: u8) -> Coord {
    (size.x.min(size.y) as f64 / 2.0 * f64::from(pct) / 100.0).round() as Coord
}

fn oval(at: Point, w: Coord, h: Coord, angle: f64) -> PadOutline {
    let (long, short) = (w.max(h), w.min(h));
    let half = (long - short) / 2;
    let dir = if w >= h { pt(half, 0) } else { pt(0, half) }.rotated(angle);
    PadOutline::Line(at - dir, at + dir, short)
}

/// A pad's outline on the board, none when it has no size.
pub fn pad_outline(at: Point, angle: f64, shape: PadShape, size: Point, corners: Corners) -> Option<PadOutline> {
    let (w, h) = (size.x, size.y);
    if w <= 0 || h <= 0 {
        return None;
    }
    Some(match shape {
        PadShape::Round => oval(at, w, h, angle),
        PadShape::Rect => PadOutline::Ring(oriented_box(at, w, h, angle)),
        PadShape::Octagon => PadOutline::Ring(octagon(at, w, h, angle)),
        PadShape::RoundRect(pct) => match corner_radius(size, pct) {
            r if r <= 0 => PadOutline::Ring(oriented_box(at, w, h, angle)),
            r if 2 * r >= w.min(h) => oval(at, w, h, angle),
            r => PadOutline::Ring(rounded_rect(at, w, h, r, angle, corners)),
        },
    })
}

/// [`pad_outline`] as a closed ring whatever the shape: a round or oval pad's ends are corners
/// of half its short side, as `corners` has them. For drawing, where a ring is all that is wanted.
pub fn pad_ring(at: Point, angle: f64, shape: PadShape, size: Point, corners: Corners) -> Vec<Point> {
    let r = match shape {
        PadShape::Octagon => return octagon(at, size.x, size.y, angle),
        PadShape::Rect => 0,
        PadShape::Round => corner_radius(size, 100),
        PadShape::RoundRect(pct) => corner_radius(size, pct.min(100)),
    };
    if r <= 0 { oriented_box(at, size.x, size.y, angle) } else { rounded_rect(at, size.x, size.y, r, angle, corners) }
}

/// A rectangle with its corners cut by a quarter of its short side.
pub fn octagon(c: Point, w: Coord, h: Coord, angle: f64) -> Vec<Point> {
    let (hw, hh, k) = (w / 2, h / 2, w.min(h) / 4);
    let v = [pt(hw - k, -hh), pt(hw, -hh + k), pt(hw, hh - k), pt(hw - k, hh), pt(-hw + k, hh), pt(-hw, hh - k), pt(-hw, -hh + k), pt(-hw + k, -hh)];
    v.iter().map(|p| p.rotated(angle) + c).collect()
}

/// A rectangle with corners of radius `r`.
pub fn rounded_rect(c: Point, w: Coord, h: Coord, r: Coord, angle: f64, corners: Corners) -> Vec<Point> {
    let (hw, hh) = (w / 2 - r, h / 2 - r);
    let mut pts = vec![];
    for (k, (sx, sy)) in [(1, 1), (-1, 1), (-1, -1), (1, -1)].into_iter().enumerate() {
        let (centre, start) = (pt(sx * hw, sy * hh), k as f64 * 90.0);
        match corners {
            Corners::Inside(n) => pts.extend((0..=n).map(|i| centre + Point::polar(Point::ZERO, r, start + 90.0 * f64::from(i) / f64::from(n)))),
            Corners::Outside(n) => {
                let step = 90.0 / f64::from(n);
                let at = |r: f64, a: f64| {
                    let a = a.to_radians();
                    pt((centre.x as f64 + r * a.cos()).round() as Coord, (centre.y as f64 + r * a.sin()).round() as Coord)
                };
                let (r, big) = (r as f64, r as f64 / (step.to_radians() / 2.0).cos());
                pts.push(at(r, start));
                pts.extend((0..n).map(|i| at(big, start + step * (f64::from(i) + 0.5))));
                pts.push(at(r, start + 90.0));
            }
        }
    }
    pts.iter().map(|p| p.rotated(angle) + c).collect()
}
