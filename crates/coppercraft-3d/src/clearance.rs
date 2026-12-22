//! The space each component body takes, for the 3D Component Clearance check: per body, the
//! outline of what stands above the top face and of what hangs below the bottom face (a
//! through-hole part's leads), each as a convex hull in board coordinates with its height range.

use std::collections::HashMap;

use coppercraft_geom::{Point, pt};
use coppercraft_model::pcb;

use crate::{Models, board, bodies};

/// One side of a body: its convex outline seen from above (nm) and the heights it spans (nm,
/// the board's bottom face at 0).
#[derive(Debug, Clone, PartialEq)]
pub struct Slab {
    /// Index into the board's components.
    pub component: usize,
    pub designator: String,
    pub hull: Vec<Point>,
    pub z: (i64, i64),
}

/// The slabs of every component body on `b` (no board meshes are built).
pub fn slabs(b: &pcb::Board, models: &dyn Models) -> Vec<Slab> {
    let t = board::thickness(b);
    let (top, under) = (t + board::COPPER, -board::COPPER);
    // Read every model first, spread over the cores, as the 3D view does.
    models.prefetch(&b.components.iter().filter_map(|c| bodies::model_of(c).map(|(r, _)| r)).collect::<Vec<_>>());
    let mut out = vec![];
    for (i, c) in b.components.iter().enumerate() {
        let frame = bodies::Frame::new(c, top, under);
        let body = bodies::body(c, &frame, models);
        // Each connected part of the mesh (a moulded body, one lead) on its own, so the space
        // between a through-hole part's leads under the board stays free. Within 1 um of a face
        // counts as on it: leads stand on their pads.
        for (_, m) in &body.pieces {
            for group in parts(m) {
                let (mut above, mut below) = (vec![], vec![]);
                for v in group.iter().map(|&i| m.positions[i]) {
                    if v.z >= top - 1e-3 {
                        above.push(v);
                    } else if v.z <= under + 1e-3 {
                        below.push(v);
                    }
                }
                // A lead through the board has vertices only at its ends: each side still reaches
                // the face it comes out of.
                let spans = !above.is_empty() && !below.is_empty();
                for (vs, face) in [(above, top), (below, under)] {
                    if vs.len() < 3 {
                        continue;
                    }
                    let nm = |f: f64| (f * 1e6).round() as i64;
                    let start = if spans { (face, face) } else { (f64::MAX, f64::MIN) };
                    let (lo, hi) = vs.iter().fold(start, |(lo, hi), v| (lo.min(v.z), hi.max(v.z)));
                    let hull = hull(vs.iter().map(|v| pt(nm(v.x), nm(v.y))).collect());
                    if hull.len() >= 3 {
                        out.push(Slab { component: i, designator: c.designator.clone(), hull, z: (nm(lo), nm(hi)) });
                    }
                }
            }
        }
    }
    out
}

/// The vertices of each connected part of a mesh: triangles that share a corner (by index, or
/// by position to 1 um) are one part.
fn parts(m: &cad_mesh::Mesh) -> Vec<Vec<usize>> {
    let n = m.positions.len();
    let mut up: Vec<usize> = (0..n).collect();
    fn root(up: &mut [usize], mut i: usize) -> usize {
        while up[i] != i {
            up[i] = up[up[i]];
            i = up[i];
        }
        i
    }
    let join = |up: &mut Vec<usize>, a: usize, b: usize| {
        let (ra, rb) = (root(up, a), root(up, b));
        if ra != rb {
            up[ra] = rb;
        }
    };
    let mut at: HashMap<(i64, i64, i64), usize> = HashMap::new();
    for (i, v) in m.positions.iter().enumerate() {
        let k = ((v.x * 1e3).round() as i64, (v.y * 1e3).round() as i64, (v.z * 1e3).round() as i64);
        let first = *at.entry(k).or_insert(i);
        join(&mut up, i, first);
    }
    for t in &m.triangles {
        join(&mut up, t[0] as usize, t[1] as usize);
        join(&mut up, t[0] as usize, t[2] as usize);
    }
    let mut groups: HashMap<usize, Vec<usize>> = HashMap::new();
    for i in 0..n {
        let r = root(&mut up, i);
        groups.entry(r).or_default().push(i);
    }
    let mut out: Vec<Vec<usize>> = groups.into_values().collect();
    out.sort();
    out
}

/// Convex hull, counter-clockwise (Andrew's monotone chain).
pub fn hull(mut p: Vec<Point>) -> Vec<Point> {
    p.sort_by_key(|q| (q.x, q.y));
    p.dedup();
    if p.len() < 3 {
        return p;
    }
    let cross = |o: Point, a: Point, b: Point| (a.x - o.x) as i128 * (b.y - o.y) as i128 - (a.y - o.y) as i128 * (b.x - o.x) as i128;
    let mut h: Vec<Point> = Vec::with_capacity(p.len() * 2);
    for pass in 0..2 {
        let start = h.len();
        let it: Box<dyn Iterator<Item = &Point>> = if pass == 0 { Box::new(p.iter()) } else { Box::new(p.iter().rev()) };
        for &q in it {
            while h.len() >= start + 2 && cross(h[h.len() - 2], h[h.len() - 1], q) <= 0 {
                h.pop();
            }
            h.push(q);
        }
        h.pop();
    }
    h
}
