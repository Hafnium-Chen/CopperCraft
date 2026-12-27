//! The area of a board a violation is about, for drawing and tools.

use super::geom::{Geo, distance};
use super::{Ctx, ItemRef, Kind, Violation};
use coppercraft_geom::{Point, pt, segment_distance};
use coppercraft_model::pcb::{Board, Kind as ItemKind};
use coppercraft_shapes::Place;

/// Closed outlines of the place a violation is about, in board nanometres; empty when its kind has no area, such as an unrouted net.
pub fn area(board: &Board, v: &Violation) -> Vec<Vec<Point>> {
    if !matches!(v.kind, Kind::Clearance | Kind::Short | Kind::ParallelSegment) {
        return Vec::new();
    }
    let (Some(ra), Some(rb)) = (v.items.first(), v.items.get(1)) else { return Vec::new() };
    let (a, b) = (item_geos(board, ra), item_geos(board, rb));
    let mut best: Option<(f64, &Geo, &Geo)> = None;
    for (la, ga) in &a {
        for (lb, gb) in &b {
            if la != lb {
                continue;
            }
            let (d, _) = distance(ga, gb);
            if d.is_finite() && best.as_ref().is_none_or(|x| d < x.0) {
                best = Some((d, ga, gb));
            }
        }
    }
    let Some((_, ga, gb)) = best else { return Vec::new() };
    let Some((sa, sb)) = nearest_segments(ga, gb) else { return Vec::new() };
    let (pa, pb) = (inward(sa, ga.r, mid(sb)), inward(sb, gb.r, mid(sa)));
    let hull = coppercraft_model::outline::hull(&[vec![pa.0, pa.1, pb.0, pb.1]]);
    (hull.len() >= 3).then_some(vec![hull]).unwrap_or_default()
}

/// The copper shapes of the board item `r` names, on each copper layer.
fn item_geos(board: &Board, r: &ItemRef) -> Vec<(usize, Geo)> {
    let mut cx = Ctx::new(board, &[]);
    match r {
        ItemRef::Item(id) => {
            if let Some(item) = board.items.iter().find(|i| i.id == *id) {
                cx.item(item, Place::FREE, None);
            }
        }
        ItemRef::Pad { designator, pad } => {
            if let Some(c) = board.components.iter().find(|c| c.designator == *designator) {
                for item in &c.footprint.items {
                    if matches!(&item.kind, ItemKind::Pad(p) if p.name == *pad) {
                        cx.item(item, Place::of(c), Some(c));
                    }
                }
            }
        }
        ItemRef::Part { designator, id } => {
            if let Some(c) = board.components.iter().find(|c| c.designator == *designator) {
                if let Some(item) = c.footprint.items.iter().find(|i| i.id == *id) {
                    cx.item(item, Place::of(c), Some(c));
                }
            }
        }
    }
    cx.objs.into_iter().map(|o| (o.layer, o.geo)).collect()
}

/// The closest pair of segments, one from each shape.
fn nearest_segments(a: &Geo, b: &Geo) -> Option<((Point, Point), (Point, Point))> {
    let mut best: Option<(f64, (Point, Point), (Point, Point))> = None;
    for &(p, q) in &a.segs {
        for &(c, d) in &b.segs {
            let dist = segment_distance(p, q, c, d);
            if best.as_ref().is_none_or(|x| dist < x.0) {
                best = Some((dist, (p, q), (c, d)));
            }
        }
    }
    best.map(|(_, a, b)| (a, b))
}

fn mid((a, b): (Point, Point)) -> Point {
    pt(((a.x as f64 + b.x as f64) / 2.0).round() as i64, ((a.y as f64 + b.y as f64) / 2.0).round() as i64)
}

/// `seg`, moved by its radius toward `toward`: the edge of the copper facing the other shape.
fn inward((a, b): (Point, Point), r: f64, toward: Point) -> (Point, Point) {
    let m = mid((a, b));
    let (dx, dy) = ((toward.x - m.x) as f64, (toward.y - m.y) as f64);
    let len = dx.hypot(dy);
    if len == 0.0 || r == 0.0 {
        return (a, b);
    }
    let (ux, uy) = (dx / len, dy / len);
    let (sx, sy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    let slen = sx.hypot(sy);
    let (nx, ny) = if slen == 0.0 {
        (ux, uy)
    } else {
        let (px, py) = (-sy / slen, sx / slen);
        let sign = if px * ux + py * uy < 0.0 { -1.0 } else { 1.0 };
        (px * sign, py * sign)
    };
    let off = |p: Point| pt((p.x as f64 + nx * r).round() as i64, (p.y as f64 + ny * r).round() as i64);
    (off(a), off(b))
}
