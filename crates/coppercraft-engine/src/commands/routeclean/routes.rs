//! Which of a net's tracks are on a route between two of its pads. Only those can be a second route
//! and go. A guard ring or mesh that hangs off the net at one place, an island and a stub are on no
//! such route, whatever loops they have.

use super::blocks::Blocks;
use super::{Graph, Node, find, touch};
use coppercraft_drc::world::Shape;
use coppercraft_model::geom::{Coord, Point};
use coppercraft_model::pcb;
use std::collections::BTreeSet;

/// Per edge of `g`, whether it is on a way from one pad of `net` to another that passes nothing
/// twice. `around` tells which vertices of a graph, given as their number and links, are on a way from
/// its last one back to it: with all the pads joined to that one, those are the ways between pads.
/// Pours and planes do not count: a ring that lies in one is not a route.
pub(super) fn on_routes(g: &Graph, joins: &[Vec<usize>], net: pcb::NetId, around: &dyn Fn(usize, Vec<[usize; 2]>) -> Vec<bool>) -> Vec<bool> {
    let nodes = g.nodes.len();
    let (place, pads) = places(g, joins, net);
    let all = nodes + g.pads.through.len();
    let hub = all + joins.len();
    let at: Vec<BTreeSet<usize>> = joins.iter().map(|j| j.iter().map(|&n| place[n]).collect()).collect();
    let mut links: Vec<[usize; 2]> = at.iter().enumerate().flat_map(|(e, at)| at.iter().map(move |&p| [all + e, p])).collect();
    links.extend(pads.iter().map(|&p| [p, hub]));
    let within = around(hub + 1, links);
    let mut on: Vec<bool> = (0..joins.len()).map(|e| at[e].len() > 1 && within[all + e]).collect();
    // A track so short that both its ends are at one place goes with the route it is part of, unless
    // it is part of something else.
    let mut of = vec![vec![]; nodes];
    joins.iter().enumerate().for_each(|(e, j)| j.iter().for_each(|&n| of[n].push(e)));
    let beside = |e: usize| joins[e].iter().filter(|&&n| matches!(g.nodes[n], Node::Free(..))).flat_map(|&n| of[n].iter().copied());
    let short: BTreeSet<usize> = (0..joins.len()).filter(|&e| at[e].len() == 1 && joins[e].len() > 1).collect();
    let mut keep: BTreeSet<usize> = short.iter().copied().filter(|&e| beside(e).any(|o| !on[o] && !short.contains(&o))).collect();
    let mut next: Vec<usize> = keep.iter().copied().collect();
    while let Some(e) = next.pop() {
        next.extend(beside(e).filter(|o| short.contains(o) && keep.insert(*o)));
    }
    let more: Vec<usize> = short.iter().copied().filter(|e| !keep.contains(e) && beside(*e).any(|o| on[o])).collect();
    more.into_iter().for_each(|e| on[e] = true);
    on
}

/// `on_routes` for a net of any size.
pub(super) fn quick(count: usize, links: Vec<[usize; 2]>) -> Vec<bool> {
    Blocks::new(count, links).around(count - 1)
}

/// The place each node is at, and the places with a pad of `net`. Copper that meets a track in one
/// blob can give several nodes there (where it ends, where it crosses), and a loop through those is
/// not a way round. Numbered nodes first, then the board's pads.
fn places(g: &Graph, joins: &[Vec<usize>], net: pcb::NetId) -> (Vec<usize>, BTreeSet<usize>) {
    let nodes = g.nodes.len();
    let mut parent: Vec<usize> = (0..nodes + g.pads.through.len()).collect();
    let mut join = |a: usize, b: usize| {
        let (a, b) = (find(&mut parent, a), find(&mut parent, b));
        parent[a] = b;
    };
    let mut widest = vec![0; nodes];
    for (r, j) in g.runs.iter().zip(joins) {
        j.iter().for_each(|&n| widest[n] = r.width.max(widest[n]));
    }
    // Three quarters of a width from a point: round its copper, and as far along a track as another
    // that crosses it at 45 degrees goes on past it.
    let reach = |n: usize| widest[n] as f64 * 0.75;
    for ((r, j), edge) in g.runs.iter().zip(joins).zip(&g.edges) {
        let mut free: Vec<(usize, Point)> = j.iter().filter_map(|&n| if let Node::Free(_, p) = g.nodes[n] { Some((n, p)) } else { None }).collect();
        free.sort_by(|a, b| r.line[0].distance(a.1).total_cmp(&r.line[0].distance(b.1)));
        for w in free.windows(2) {
            let ends = edge.1.contains(&w[0].0) && edge.1.contains(&w[1].0);
            if !ends && w[0].1.distance(w[1].1) <= reach(w[0].0) + reach(w[1].0) {
                join(w[0].0, w[1].0);
            }
        }
        for &n in j {
            let near = |p: Point, by: f64| match g.nodes[n] {
                Node::Pad(k) => g.pads.near.touching(coppercraft_model::geom::Rect::new(p, p).inflate(by as Coord + 1)).into_iter().any(|i| {
                    let (pad, o) = g.pads.all[i];
                    pad == k && Some(o.layer) == g.pads.world.layer_pos(r.layer) && touch(&Shape::capsule(p, p, 2 * by as Coord), &o.shape)
                }),
                Node::Via(v) => g.vias.iter().any(|h| h.node == v && h.at.distance(p) <= h.radius as f64 + by),
                Node::Free(..) => false,
            };
            if !matches!(g.nodes[n], Node::Free(..)) {
                free.iter().filter(|(f, p)| !(edge.1.contains(f) && edge.1.contains(&n)) && near(*p, reach(*f))).for_each(|f| join(f.0, n));
            }
        }
    }
    g.pad_nodes.iter().for_each(|(&k, &n)| join(nodes + k, n));
    // Pads that touch each other, and a via in a pad, are one place too.
    let own: Vec<_> = g.pads.all.iter().filter(|p| p.1.net == Some(net)).collect();
    for &&(k, o) in &own {
        for (q, other) in g.pads.near.touching(o.shape.bbox).into_iter().map(|i| g.pads.all[i]) {
            if q != k && other.net == Some(net) && other.layer == o.layer && touch(&o.shape, &other.shape) {
                join(nodes + k, nodes + q);
            }
        }
    }
    for v in &g.vias {
        for (k, o) in g.pads.near.touching(v.bbox()).into_iter().map(|i| g.pads.all[i]) {
            if o.net == Some(net) && v.span_has(o.layer, g.pads.world) && touch(&Shape::capsule(v.at, v.at, 2 * v.radius), &o.shape) {
                join(nodes + k, g.via_nodes[&v.node]);
            }
        }
    }
    let pads = own.iter().map(|p| find(&mut parent, nodes + p.0)).collect();
    ((0..nodes).map(|n| find(&mut parent, n)).collect(), pads)
}
