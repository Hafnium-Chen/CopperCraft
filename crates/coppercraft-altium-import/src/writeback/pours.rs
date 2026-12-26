//! The outline of a pour edited here, in the Altium record it came from.

use super::outline::put;
use crate::pcb::{edge_points, numbered_edges};
use coppercraft_altium::pcb::{OutlineArc, OutlineVertex, PropRecord, nm_to_units};
use coppercraft_model::geom::{Point, pt};
use coppercraft_model::pcb::Edge;

/// An arc of the file that is still in the outline: its vertex, how far it moved and how many
/// points of the outline it covers.
#[derive(Clone, Copy)]
struct Kept {
    vertex: usize,
    by: Point,
    points: usize,
}

/// Write `now` as the outline of `rec`. An outline here is points, arcs too, so an arc whose
/// points are all still there, where they were or moved together, stays the arc it is. One that
/// was edited itself becomes the short straight edges it has here.
pub(super) fn reshape(rec: &mut PropRecord, now: &[Point]) {
    let was = rec.outline();
    let arcs: Vec<(usize, Vec<Point>)> = numbered_edges(rec).into_iter().filter(|(_, e)| matches!(e, Edge::Arc { .. })).map(|(k, e)| (k, edge_points(&[e]))).collect();
    let mut verts = vertices(now, &arcs, &was);
    // Altium repeats the first vertex at the end.
    if was.len() > 1 && was.first().map(|v| (v.x, v.y)) == was.last().map(|v| (v.x, v.y)) {
        verts.push(OutlineVertex { arc: None, ..verts[0].clone() });
    }
    put(rec, &verts, &was);
}

fn units(p: Point) -> (i32, i32) {
    (nm_to_units(p.x), nm_to_units(p.y))
}

fn vertices(now: &[Point], arcs: &[(usize, Vec<Point>)], was: &[OutlineVertex]) -> Vec<OutlineVertex> {
    let n = now.len();
    let kept = kept(now, arcs);
    // Where the vertex of a kept arc is now.
    let at = |k: &Kept| {
        let (v, d) = (&was[k.vertex], units(k.by));
        (v.x + d.0, v.y + d.1)
    };
    let covered = |i: usize| (0..n).any(|b| kept[b].is_some_and(|k| (1..k.points).contains(&((i + n - b) % n))));
    // The vertex after a kept arc, when the arc ends a little off it.
    let follows = |end: usize| (0..n).filter_map(|b| kept[b].filter(|k| (b + k.points) % n == end)).any(|k| {
        let (v, d, next) = (&was[(k.vertex + 1) % was.len()], units(k.by), units(now[(end + 1) % n]));
        (v.x + d.0).abs_diff(next.0) <= 1 && (v.y + d.1).abs_diff(next.1) <= 1
    });
    let mut out: Vec<OutlineVertex> = vec![];
    for i in (0..n).filter(|&i| !covered(i)) {
        if let Some(k) = &kept[i] {
            let ((x, y), d) = (at(k), units(k.by));
            let arc = was[k.vertex].arc.clone().map(|a| OutlineArc { cx: a.cx + d.0, cy: a.cy + d.1, ..a });
            if out.last().is_some_and(|v| v.arc.is_none() && (v.x, v.y) == (x, y)) {
                out.pop();
            }
            out.push(OutlineVertex { x, y, arc });
        } else if !follows(i) {
            let (x, y) = units(now[i]);
            out.push(OutlineVertex { x, y, arc: None });
        }
    }
    if out.len() > 1 && out.last().is_some_and(|v| v.arc.is_none() && (v.x, v.y) == (out[0].x, out[0].y)) {
        out.pop();
    }
    out
}

/// The arcs still in the outline `now`, each at the point it starts from.
fn kept(now: &[Point], arcs: &[(usize, Vec<Point>)]) -> Vec<Option<Kept>> {
    let n = now.len();
    let (mut out, mut taken) = (vec![None; n], vec![false; n]);
    // Those where they were first, so a moved one is not taken for them.
    let mut left: Vec<&(usize, Vec<Point>)> = arcs.iter().collect();
    for moved in [false, true] {
        left.retain(|(vertex, pts)| {
            let points = pts.len() - 1;
            // Two points are any straight edge once they may move.
            if points > n || points < 1 + usize::from(moved) {
                return true;
            }
            let found = (0..n).find_map(|i| {
                let by = pt(now[i].x - pts[0].x, now[i].y - pts[0].y);
                let fits = (moved || by == Point::default()) && pts.iter().enumerate().all(|(t, p)| now[(i + t) % n] == *p + by && (t == points || !taken[(i + t) % n]));
                fits.then_some((i, by))
            });
            let Some((i, by)) = found else { return true };
            (0..points).for_each(|t| taken[(i + t) % n] = true);
            out[i] = Some(Kept { vertex: *vertex, by, points });
            false
        });
    }
    out
}
