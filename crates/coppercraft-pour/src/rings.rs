//! The pad rings that would touch another net's internal plane in a tool that has pads on planes,
//! as KiCad does. Our planes have none: they clear the hole, not the ring round it.

use super::*;
use coppercraft_geom::{RectGrid, segment_distance};
use coppercraft_model::geom::Rect;
use coppercraft_model::pcb::NetId;
use flat::Geo;
use std::collections::HashMap;

/// A via or free pad by its id, or a part's pad by the part's, and its place there.
pub type Holed = (Id, Point);

#[derive(Default)]
pub struct Rings {
    /// The planes each can lose its ring on.
    pub off: HashMap<Holed, Vec<Layer>>,
    /// Those that touch a plane too, but whose rings join copper of their own net.
    pub kept: Vec<Holed>,
}

/// Copper that comes this near to only touching a hole, or a hole to its pour's edge, is not
/// taken to join.
const SURE: f64 = 10_000.0;
const CELL: Coord = 1_000_000;

/// A line of the edge of a plane's fill, and its net.
type Edge = (Point, Point, Option<NetId>);

/// From `geo` to the line `a` to `b`: none where they meet.
fn gap(geo: &Geo, a: Point, b: Point) -> f64 {
    match geo {
        Geo::Cap(c, d, r) => (segment_distance(a, b, *c, *d) - r).max(0.0),
        Geo::Poly(rings) => {
            if rings.iter().filter(|r| Polygon::new(r.to_vec()).contains(a)).count() == 1 {
                return 0.0;
            }
            rings.iter().flat_map(|r| (0..r.len()).map(|i| segment_distance(a, b, r[i], r[(i + 1) % r.len()]))).fold(f64::MAX, f64::min)
        }
    }
}

fn around(geo: &Geo) -> Rect {
    let (lo, hi) = geo.bounds();
    [lo, hi].into_iter().collect()
}

/// What the rings are checked against, by copper position.
struct Near<'a> {
    cu: &'a [Cu],
    copper: Vec<RectGrid>,
    /// The pours' outlines and nets, the one that takes its area first at the front.
    pours: Vec<Vec<(Polygon, Option<NetId>)>>,
}

impl Near<'_> {
    fn of<'a>(board: &Board, layers: &Copper, cu: &'a [Cu]) -> Near<'a> {
        let mut copper: Vec<RectGrid> = layers.0.iter().map(|_| RectGrid::new(CELL)).collect();
        for (i, c) in cu.iter().enumerate().filter(|(_, c)| c.net.is_some() && !c.drilled && matches!(c.role, Role::Copper | Role::Pad | Role::Via)) {
            copper[c.layer].insert(i, around(&c.geo));
        }
        let mut pours = vec![vec![]; layers.count()];
        let items: HashMap<Id, &Item> = board.items.iter().map(|it| (it.id, &**it)).collect();
        for it in claim_order(board).iter().filter_map(|id| items.get(id)) {
            if let Kind::Pour(p) = &it.kind && let Some(pos) = layers.pos(p.layer) {
                pours[pos].push((Polygon::new(p.outline.clone()), p.net.or(it.net)));
            }
        }
        Near { cu, copper, pours }
    }

    /// Whether some copper of its own net on layer `at` meets the ring `c` but maybe not its hole,
    /// of radius `hole`: the ring joins it. A tool that pours again joins a bare hole to the pour
    /// its centre is in.
    fn needs(&self, board: &Board, c: &Cu, hole: f64, layer: usize) -> bool {
        let reach = [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)].map(|d| c.geo.reach(c.at, d)).into_iter().fold(0.0, f64::max);
        let half = if matches!(c.geo, Geo::Cap(a, b, _) if a == b) { reach } else { reach * std::f64::consts::SQRT_2 };
        let edge = |o: &Polygon| coppercraft_model::outline::at_edge(&o.outline, c.at, SURE as Coord);
        let owner = self.pours[layer].iter().find(|p| p.0.contains(c.at) || edge(&p.0));
        let lands = owner.is_some_and(|p| p.1 == c.net && !edge(&p.0));
        self.copper[layer].any_candidate(around(&c.geo).inflate(1), |i, _| {
            let o = &self.cu[i];
            if o.net != c.net || (o.item, o.footprint_item) == (c.item, c.footprint_item) {
                return false;
            }
            let far = gap(&o.geo, c.at, c.at);
            let poured = o.item.is_some_and(|i| matches!(board.items[i].kind, Kind::Pour(_)));
            far <= half && if poured { !lands } else { far + SURE > hole }
        })
    }
}

/// The rings of plated holes that touch the fill of a plane of another net, and whether each can go.
pub fn rings_on_planes(board: &Board) -> Rings {
    let (layers, mut out) = (Copper::of(board), Rings::default());
    let plane = |pos: usize| matches!(layers.0[pos], Layer::Plane(_));
    if !(0..layers.count()).any(plane) {
        return out;
    }
    let (book, cu) = (Book::of(board), flat::flatten(board, Settings::from_board(board).tolerance.max(100)));
    let mut fills: Vec<(Vec<Edge>, RectGrid)> = layers.0.iter().map(|_| (vec![], RectGrid::new(CELL))).collect();
    for c in cu.iter().filter(|c| plane(c.layer) && c.item.is_some_and(|i| matches!(board.items[i].kind, Kind::Pour(_)))) {
        let (Geo::Poly(rings), (edges, grid)) = (&c.geo, &mut fills[c.layer]) else { continue };
        for (a, b) in rings.iter().flat_map(|r| (0..r.len()).map(|i| (r[i], r[(i + 1) % r.len()]))) {
            grid.insert(edges.len(), [a, b].into_iter().collect());
            edges.push((a, b, c.net));
        }
    }
    let mut near = None;
    for c in cu.iter().filter(|c| plane(c.layer) && !c.drilled && matches!(c.role, Role::Pad | Role::Via)) {
        let (edges, grid) = &fills[c.layer];
        if !grid.any_candidate(around(&c.geo), |i, _| (c.net.is_none() || edges[i].2 != c.net) && gap(&c.geo, edges[i].0, edges[i].1) == 0.0) {
            continue;
        }
        let Some((item, part)) = book.source(c) else { continue };
        let (at, hole, ends, name) = match &item.kind {
            Kind::Via(v) => (v.at, v.hole, layers.via(v, coppercraft_shapes::Place::FREE), None),
            Kind::Pad(p) => (p.at, p.hole.as_ref().filter(|h| h.plated).map_or(0, |h| h.diameter), Some((0, layers.count() - 1)), part.map(|_| p.name.as_str())),
            _ => continue,
        };
        let (Some((first, last)), true) = (ends, hole > 0) else { continue };
        let key = (part.map_or(item.id, |p| p.id), at);
        if board.stripped_layers(key.0, name).contains(&layers.0[c.layer]) || out.kept.contains(&key) {
            continue;
        }
        let near = near.get_or_insert_with(|| Near::of(board, &layers, &cu));
        // The rings at a hole's two ends stay. KiCad looks at every other layer when it refills.
        if !(first + 1..last).contains(&c.layer) || (first + 1..last).any(|l| near.needs(board, c, hole as f64 / 2.0, l)) {
            out.off.remove(&key);
            out.kept.push(key);
        } else {
            out.off.entry(key).or_default().push(layers.0[c.layer]);
        }
    }
    out
}
