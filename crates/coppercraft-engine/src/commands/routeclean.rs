//! Route > Glossing, Retrace Selected and Remove Loops: tidy routing that is already on the
//! board without rerouting it.

pub(super) mod auto;

use super::board_mut;
use crate::{Command, Error, Result, Sel, Session, params};
use coppercraft_drc::ItemRef;
use coppercraft_drc::world::{Shape, World};
use coppercraft_model::geom::{Coord, Point, Rect, distance_to_segment};
use coppercraft_model::pcb;
use coppercraft_model::rules::ObjectKind;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub fn all() -> Vec<&'static Command> {
    vec![&GLOSS_SELECTED, &GLOSS_NET, &GLOSS_ALL, &RETRACE, &REMOVE_LOOPS]
}

#[derive(Deserialize)]
struct A {
    #[serde(default)]
    board: usize,
    net: Option<String>,
    items: Option<Vec<u64>>,
}

/// The pad and via payloads only tell nodes apart.
#[allow(dead_code)]
#[derive(Clone, Copy, PartialEq)]
enum Node {
    Pad(usize),
    Via(u64),
    Free(pcb::Layer, Point),
}

/// One net's routing as a graph: tracks and arcs are edges between their end nodes (a pad they
/// end in, a via they end on, or the point where track ends meet).
struct Graph {
    nodes: Vec<Node>,
    /// Item id, end nodes, and for straight tracks the end points.
    edges: Vec<(u64, [usize; 2], Option<[Point; 2]>)>,
    /// Per edge, its copper.
    runs: Vec<Run>,
    /// Each pad's layer (none or MultiLayer: every layer) and copper box.
    pads: Vec<(Option<pcb::Layer>, Rect)>,
    vias: Vec<Hole>,
    /// Vias that lead nowhere but to tracks: removing routing may take them along.
    loose: BTreeSet<usize>,
}

/// A via as copper: its node, place, radius and the copper layers it spans.
struct Hole {
    id: u64,
    /// The lowest id of the vias stacked with this one, which are one connection.
    node: u64,
    at: Point,
    radius: Coord,
    span: (u8, u8),
}

impl Hole {
    fn reaches(&self, l: pcb::Layer) -> bool {
        matches!(l, pcb::Layer::Copper(i) if i >= self.span.0 && i <= self.span.1)
    }

    fn covers(&self, p: Point) -> bool {
        ((p.x - self.at.x) as f64).hypot((p.y - self.at.y) as f64) <= self.radius as f64
    }
}

/// The net's vias; ones that touch and share a layer get one node.
fn holes(b: &pcb::Board, net: pcb::NetId) -> Vec<Hole> {
    let index = |l: pcb::Layer, or: u8| if let pcb::Layer::Copper(i) = l { i } else { or };
    let mut holes: Vec<Hole> = b.items.iter().filter(|i| i.net == Some(net)).filter_map(|i| match &i.kind {
        pcb::Kind::Via(v) => {
            let (a, z) = (index(v.from, 0), index(v.to, u8::MAX));
            Some(Hole { id: i.id.0, node: i.id.0, at: v.at, radius: v.diameter / 2, span: (a.min(z), a.max(z)) })
        }
        _ => None,
    }).collect();
    let mut parent: Vec<usize> = (0..holes.len()).collect();
    for i in 0..holes.len() {
        for j in i + 1..holes.len() {
            let (a, c) = (&holes[i], &holes[j]);
            if (a.covers(c.at) || c.covers(a.at)) && a.span.0 <= c.span.1 && c.span.0 <= a.span.1 {
                let (x, y) = (find(&mut parent, i), find(&mut parent, j));
                parent[x] = y;
            }
        }
    }
    let mut lowest = std::collections::BTreeMap::new();
    for (i, h) in holes.iter().enumerate() {
        let n = lowest.entry(find(&mut parent, i)).or_insert(h.node);
        *n = h.node.min(*n);
    }
    for (i, h) in holes.iter_mut().enumerate() {
        h.node = lowest[&find(&mut parent, i)];
    }
    holes
}

/// A track or arc as copper: its layer, centreline and width.
struct Run {
    layer: pcb::Layer,
    line: Vec<Point>,
    width: Coord,
    /// Round the copper: runs whose boxes don't touch can't touch.
    bbox: Rect,
}

impl Run {
    fn new(layer: pcb::Layer, line: Vec<Point>, width: Coord) -> Run {
        let bbox = line.iter().copied().collect::<Rect>().inflate(width / 2 + 1);
        Run { layer, line, width, bbox }
    }

    fn distance(&self, p: Point) -> f64 {
        self.line.windows(2).map(|w| distance_to_segment(p, w[0], w[1])).fold(f64::MAX, f64::min)
    }

    /// `p`, the end of a track `width` wide, lands on this one away from its own ends.
    fn joined_at(&self, p: Point, width: Coord) -> bool {
        let reach = (self.width + width) as f64 / 2.0;
        let end = |q: &Point| ((p.x - q.x) as f64).hypot((p.y - q.y) as f64) <= self.width.max(width) as f64 / 2.0;
        self.distance(p) <= reach && !self.line.first().is_some_and(end) && !self.line.last().is_some_and(end)
    }
}

/// Where two straight segments cross inside both.
fn crossing(a: Point, b: Point, c: Point, d: Point) -> Option<Point> {
    let v = |p: Point, q: Point| ((q.x - p.x) as f64, (q.y - p.y) as f64);
    let (r, q, o) = (v(a, b), v(c, d), v(a, c));
    let den = r.0 * q.1 - r.1 * q.0;
    if den == 0.0 {
        return None;
    }
    let (t, u) = ((o.0 * q.1 - o.1 * q.0) / den, (o.0 * r.1 - o.1 * r.0) / den);
    (t > 0.0 && t < 1.0 && u > 0.0 && u < 1.0).then(|| Point { x: a.x + (r.0 * t).round() as Coord, y: a.y + (r.1 * t).round() as Coord })
}

fn near(p: Point, q: Point) -> bool {
    ((p.x - q.x) as f64).hypot((p.y - q.y) as f64) <= 1_000.0
}

/// Whether a pad on `pad` has copper on layer `l`.
fn on(pad: Option<pcb::Layer>, l: pcb::Layer) -> bool {
    pad.is_none_or(|p| p == l || p == pcb::Layer::MultiLayer)
}

fn graph(b: &pcb::Board, net: pcb::NetId) -> Graph {
    let pads: Vec<(Option<pcb::Layer>, Rect)> = super::selmore::pieces(b, 0).into_iter().filter_map(|(p, _)| Some((p.layer, p.pad?))).collect();
    let vias = holes(b, net);
    let nodes = vias.iter().map(|v| v.node).collect::<BTreeSet<_>>().into_iter().map(Node::Via).collect();
    let mut g = Graph { nodes, edges: vec![], runs: vec![], pads: pads.clone(), vias: vec![], loose: BTreeSet::new() };
    let node = |g: &mut Graph, p: Point, l: pcb::Layer| -> usize {
        let key = if let Some(k) = pads.iter().position(|(pl, r)| on(*pl, l) && r.contains(p)) {
            Node::Pad(k)
        } else if let Some(v) = vias.iter().find(|v| v.reaches(l) && v.covers(p)) {
            Node::Via(v.node)
        } else {
            g.nodes.iter().find(|n| matches!(n, Node::Free(nl, q) if *nl == l && near(*q, p))).copied().unwrap_or(Node::Free(l, p))
        };
        g.nodes.iter().position(|n| *n == key).unwrap_or_else(|| {
            g.nodes.push(key);
            g.nodes.len() - 1
        })
    };
    for i in b.items.iter().filter(|i| i.net == Some(net)) {
        let (l, a, z, straight, line, width) = match &i.kind {
            pcb::Kind::Track { layer, a, b, width } => (*layer, *a, *b, true, vec![*a, *b], *width),
            pcb::Kind::Arc { layer, arc, width } => {
                let line = (0..=72).map(|k| Point::polar(arc.centre, arc.radius, arc.start + arc.sweep * f64::from(k) / 72.0)).collect();
                (*layer, arc.start_point(), arc.end_point(), false, line, *width)
            }
            _ => continue,
        };
        g.runs.push(Run::new(l, line, width));
        let ends = [node(&mut g, a, l), node(&mut g, z, l)];
        g.edges.push((i.id.0, ends, straight.then_some([a, z])));
    }
    g.vias = vias;
    g
}

/// For each edge of `g`, the nodes of copper that touches it part-way along: a branch, pad, via
/// or crossing track.
fn part_way(b: &pcb::Board, world: &World, net: pcb::NetId, g: &mut Graph) -> Vec<Vec<usize>> {
    let runs = std::mem::take(&mut g.runs);
    let pad_obj = |k: &ItemRef| match k {
        ItemRef::Item(id) => b.items.iter().any(|i| i.id == *id && matches!(i.kind, pcb::Kind::Pad(_))),
        _ => true,
    };
    let solid: Vec<_> = world.objs.iter().filter(|o| o.net == Some(net) && pad_obj(&o.key)).filter_map(|o| Some((o, g.pads.iter().position(|(pl, r)| pl.is_none_or(|pl| pl == pcb::Layer::MultiLayer || world.layer_pos(pl) == Some(o.layer)) && r.contains(o.shape.bbox.centre()))?))).collect();
    let mut mids = vec![vec![]; runs.len()];
    for (e, run) in runs.iter().enumerate() {
        for (other, r) in runs.iter().enumerate().filter(|(o, r)| *o != e && r.layer == run.layer && r.bbox.intersects(&run.bbox)) {
            for (p, n) in [(r.line[0], g.edges[other].1[0]), (r.line[r.line.len() - 1], g.edges[other].1[1])] {
                if run.joined_at(p, r.width) {
                    mids[e].push(n);
                }
            }
        }
        for v in &g.vias {
            if v.reaches(run.layer) && run.bbox.intersects(&Rect::new(v.at, v.at).inflate(v.radius)) && run.distance(v.at) <= v.radius as f64 + run.width as f64 / 2.0 {
                mids[e].extend(g.nodes.iter().position(|n| *n == Node::Via(v.node)));
            }
        }
        let layer = world.layer_pos(run.layer);
        for (o, k) in &solid {
            if Some(o.layer) == layer && run.bbox.intersects(&o.shape.bbox) && run.line.windows(2).any(|w| coppercraft_drc::world::distance(&Shape::capsule(w[0], w[1], run.width), &o.shape).0 < 0.5) {
                let n = g.nodes.iter().position(|n| *n == Node::Pad(*k)).unwrap_or_else(|| {
                    g.nodes.push(Node::Pad(*k));
                    g.nodes.len() - 1
                });
                mids[e].push(n);
            }
        }
    }
    // Two tracks crossing are joined where they cross.
    for i in 0..runs.len() {
        for j in i + 1..runs.len() {
            let (r, q) = (&runs[i], &runs[j]);
            if r.layer != q.layer || !r.bbox.intersects(&q.bbox) {
                continue;
            }
            let x = r.line.windows(2).flat_map(|a| q.line.windows(2).filter_map(|c| crossing(a[0], a[1], c[0], c[1]))).next();
            if let Some(p) = x {
                g.nodes.push(Node::Free(r.layer, p));
                mids[i].push(g.nodes.len() - 1);
                mids[j].push(g.nodes.len() - 1);
            }
        }
    }
    g.runs = runs;
    mids
}

/// The net's copper that touches without a track end meeting it, which the graph does not join: the
/// pieces of its pours, fills and regions, and tracks that overlap another. Taking a track out must
/// not cut such copper off, but copper that joins two tracks does not make them a loop.
/// Things are numbered nodes first, then edges, then areas.
struct Touching {
    /// Per edge, the edges and areas it touches.
    of: Vec<Vec<usize>>,
    /// Each area with the pads and vias it touches.
    ends: Vec<(usize, usize)>,
    /// How many nodes there are, and how many things in all.
    nodes: usize,
    count: usize,
}

impl Touching {
    fn new(b: &pcb::Board, world: &World, net: pcb::NetId, g: &Graph) -> Touching {
        let routing: BTreeSet<_> = b.items.iter().filter(|i| matches!(i.kind, pcb::Kind::Track { .. } | pcb::Kind::Arc { .. } | pcb::Kind::Via(_) | pcb::Kind::Pad(_))).map(|i| i.id).collect();
        let copper: Vec<_> = world.objs.iter().filter(|o| o.net == Some(net)).collect();
        let areas: Vec<_> = copper.iter().filter(|o| !o.is_pad && !matches!(&o.key, ItemRef::Item(id) if routing.contains(id))).collect();
        let touch = |a: &Shape, b: &Shape| a.bbox.intersects(&b.bbox) && coppercraft_drc::world::distance(a, b).0 < 0.5;
        let (edges, first) = (g.nodes.len(), g.nodes.len() + g.edges.len());
        let shapes: Vec<(Option<usize>, Vec<Shape>)> = g.runs.iter().map(|r| (world.layer_pos(r.layer), r.line.windows(2).map(|w| Shape::capsule(w[0], w[1], r.width)).collect())).collect();
        let mut of = vec![vec![]; g.runs.len()];
        for (e, (layer, shape)) in shapes.iter().enumerate() {
            for (o, (other, r)) in shapes.iter().zip(&g.runs).enumerate().skip(e + 1) {
                if other.0 == *layer && r.bbox.intersects(&g.runs[e].bbox) && shape.iter().any(|a| other.1.iter().any(|z| touch(a, z))) {
                    of[e].push(edges + o);
                    of[o].push(edges + e);
                }
            }
            of[e].extend(areas.iter().enumerate().filter(|(_, a)| Some(a.layer) == *layer && shape.iter().any(|s| touch(s, &a.shape))).map(|(k, _)| first + k));
        }
        let mut ends = vec![];
        for (n, node) in g.nodes.iter().enumerate() {
            let on_node = |o: &coppercraft_drc::world::Copper| {
                let at = o.shape.bbox.centre();
                match node {
                    Node::Pad(k) => o.is_pad && on(g.pads[*k].0, world.layers[o.layer]) && g.pads[*k].1.contains(at),
                    Node::Via(v) => !o.is_pad && matches!(&o.key, ItemRef::Item(id) if routing.contains(id)) && g.vias.iter().any(|h| h.node == *v && h.at == at),
                    Node::Free(..) => false,
                }
            };
            for o in copper.iter().filter(|o| on_node(o)) {
                ends.extend(areas.iter().enumerate().filter(|(_, a)| a.layer == o.layer && touch(&o.shape, &a.shape)).map(|(k, _)| (first + k, n)));
            }
        }
        Touching { of, ends, nodes: edges, count: first + areas.len() }
    }

    /// Whether all that track `e` touches still reaches `to`, a node it leads to, without it.
    fn holds(&self, joins: &[Vec<usize>], gone: &[bool], e: usize, to: Option<usize>) -> bool {
        let edges = self.nodes;
        let left = |x: usize| x < edges || x >= edges + joins.len() || x - edges != e && !gone[x - edges];
        let mut parent: Vec<usize> = (0..self.count).collect();
        let mut join = |a: usize, b: usize| {
            let (a, b) = (find(&mut parent, a), find(&mut parent, b));
            parent[a] = b;
        };
        self.ends.iter().for_each(|&(area, n)| join(area, n));
        for (k, j) in joins.iter().enumerate().filter(|(k, _)| left(edges + k)) {
            j.iter().chain(self.of[k].iter().filter(|&&x| left(x))).for_each(|&x| join(edges + k, x));
        }
        self.of[e].iter().filter(|&&x| left(x)).all(|&x| to.is_some_and(|to| find(&mut parent, x) == find(&mut parent, to)))
    }
}

fn nets_of(b: &pcb::Board, net: &Option<String>) -> Result<Vec<pcb::NetId>> {
    match net {
        Some(n) => Ok(vec![b.net(n).ok_or_else(|| Error::Refused(format!("no net {n} on the board (net names are case-sensitive)")))?]),
        None => Ok(b.items.iter().filter(|i| matches!(i.kind, pcb::Kind::Track { .. } | pcb::Kind::Arc { .. })).filter_map(|i| i.net).collect::<BTreeSet<_>>().into_iter().collect()),
    }
}

fn find(p: &mut [usize], mut x: usize) -> usize {
    while p[x] != x {
        p[x] = p[p[x]];
        x = p[x];
    }
    x
}

/// What each edge connects: its ends and whatever joins it part-way.
fn joins_of(g: &Graph, mids: &[Vec<usize>]) -> Vec<Vec<usize>> {
    g.edges.iter().zip(mids).map(|((_, ends, _), mids)| ends.iter().chain(mids).copied().collect::<BTreeSet<_>>().into_iter().collect()).collect()
}

/// The tracks and arcs to take out so no net has a loop: the newest routing is kept, the
/// older copper that closes a loop goes, and so do the stubs left hanging by it.
fn loops(b: &pcb::Board, world: &World, net: pcb::NetId) -> Vec<u64> {
    let mut g = graph(b, net);
    let mids = part_way(b, world, net, &mut g);
    let joins = joins_of(&g, &mids);
    // Worked out for the first track that could go: most nets have no loop.
    let touching = std::cell::LazyCell::new(|| Touching::new(b, world, net, &g));
    let gone = loops_in(&g, &joins, &|_| true, &|_| true, &|| &touching);
    g.edges.iter().zip(&gone).filter(|(_, x)| **x).map(|(e, _)| e.0).collect()
}

/// Which edges of `g` go so that it has no loop, of those that `may`; the stubs that leaves hanging
/// go too, of those that may be a `stub`.
fn loops_in<'t>(g: &Graph, joins: &[Vec<usize>], may: &dyn Fn(usize) -> bool, stub: &dyn Fn(usize) -> bool, touching: &dyn Fn() -> &'t Touching) -> Vec<bool> {
    let degree = |gone: &[bool], n: usize| joins.iter().zip(gone).filter(|(j, x)| !**x && j.contains(&n)).count();
    let passing = |n: usize| matches!(g.nodes[n], Node::Free(..)) || g.loose.contains(&n);
    // The nodes of track `e` that lead somewhere: pads, vias, and meeting points with other tracks.
    let leads = |gone: &[bool], e: usize| -> Vec<usize> { joins[e].iter().copied().filter(|&n| !passing(n) || degree(gone, n) > 1).collect() };
    let mut order: Vec<usize> = (0..g.edges.len()).filter(|e| may(*e)).collect();
    order.sort_by_key(|&e| g.edges[e].0);
    let mut gone = vec![false; g.edges.len()];
    // Oldest first: a track goes when everything it leads to stays joined without it.
    for e in order {
        let need = leads(&gone, e);
        if need.len() < 2 && joins[e].len() > 1 {
            continue;
        }
        let mut parent: Vec<usize> = (0..g.nodes.len()).collect();
        for (_, j) in joins.iter().enumerate().filter(|(k, _)| *k != e && !gone[*k]) {
            for &n in &j[1..] {
                let (ru, rv) = (find(&mut parent, j[0]), find(&mut parent, n));
                parent[ru] = rv;
            }
        }
        if need.iter().all(|&n| find(&mut parent, n) == find(&mut parent, need[0])) && touching().holds(joins, &gone, e, need.first().copied()) {
            gone[e] = true;
        }
    }
    if !gone.contains(&true) {
        return gone;
    }
    let all = vec![false; g.edges.len()];
    let before: Vec<usize> = (0..g.nodes.len()).map(|n| degree(&all, n)).collect();
    // Pads and vias are where routes legitimately end; a meeting point of tracks left with one
    // track after a removal is the hanging end of the old route, unless that track still joins
    // two other things.
    loop {
        let mut changed = false;
        for n in 0..g.nodes.len() {
            if !passing(n) || degree(&gone, n) != 1 || before[n] < 2 {
                continue;
            }
            if let Some(e) = (0..g.edges.len()).find(|&e| !gone[e] && joins[e].contains(&n))
                && stub(e)
                && let need = leads(&gone, e)
                && need.len() < 2
                && touching().holds(joins, &gone, e, need.first().copied())
            {
                gone[e] = true;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    gone
}

/// One pass of glossing: zero-length tracks go, and two straight tracks of one layer and width
/// that meet end to end in a straight line (with nothing else there) become one.
fn gloss_pass(b: &mut pcb::Board, net: pcb::NetId, only: Option<&BTreeSet<u64>>) -> (usize, Vec<u64>) {
    let g = graph(b, net);
    let ok = |id: u64| only.is_none_or(|o| o.contains(&id));
    let width_layer = |b: &pcb::Board, id: u64| b.items.iter().find(|i| i.id.0 == id).and_then(|i| match i.kind { pcb::Kind::Track { layer, width, .. } => Some((layer, width)), _ => None });
    let mut removed: Vec<u64> = g.edges.iter().filter(|(id, ends, pts)| ok(*id) && (ends[0] == ends[1] && pts.is_some_and(|[a, z]| near(a, z)))).map(|e| e.0).collect();
    let mut merged = 0;
    let mut touched = BTreeSet::new();
    for n in 0..g.nodes.len() {
        let Node::Free(_, p) = g.nodes[n] else { continue };
        let at: Vec<usize> = (0..g.edges.len()).filter(|&e| g.edges[e].1.contains(&n) && !removed.contains(&g.edges[e].0)).collect();
        let [e1, e2] = at[..] else { continue };
        let ((i1, _, Some(p1)), (i2, _, Some(p2))) = (g.edges[e1], g.edges[e2]) else { continue };
        if !ok(i1) || !ok(i2) || touched.contains(&i1) || touched.contains(&i2) || width_layer(b, i1) != width_layer(b, i2) {
            continue;
        }
        let far = |q: [Point; 2]| if near(q[0], p) { q[1] } else { q[0] };
        let (a, z) = (far(p1), far(p2));
        if distance_to_segment(p, a, z) > 500.0 || near(a, z) {
            continue;
        }
        if let Some(pcb::Kind::Track { a: ta, b: tb, .. }) = b.items.iter_mut().find(|i| i.id.0 == i1).map(|i| &mut i.kind) {
            (*ta, *tb) = (a, z);
        }
        removed.push(i2);
        touched.extend([i1, i2]);
        merged += 1;
    }
    b.items.retain(|i| !removed.contains(&i.id.0));
    (merged, removed)
}

fn gloss(s: &mut Session, name: &str, v: Value, scope: u8) -> Result<Value> {
    let a: A = params(name, v)?;
    let only: Option<BTreeSet<u64>> = match scope {
        0 => {
            let ids: BTreeSet<u64> = a.items.clone().map(|v| v.into_iter().collect()).unwrap_or_else(|| s.selection.iter().filter_map(|x| match x { Sel::Board { board, id } if *board == a.board => Some(*id), _ => None }).collect());
            if ids.is_empty() {
                return Err(Error::Refused("select the tracks to gloss first, or give their ids as `items`".into()));
            }
            Some(ids)
        }
        _ => None,
    };
    if scope == 1 && a.net.is_none() {
        return Err(Error::Refused("give the `net` to gloss, such as \"GND\"".into()));
    }
    let b = board_mut(s, a.board)?;
    let nets = nets_of(b, if scope == 1 { &a.net } else { &None })?;
    let (mut merged, mut removed) = (0, vec![]);
    for net in nets {
        loop {
            let (m, r) = gloss_pass(b, net, only.as_ref());
            merged += m;
            let done = r.is_empty();
            removed.extend(r);
            if done {
                break;
            }
        }
    }
    s.selection.retain(|x| !matches!(x, Sel::Board { board, id } if *board == a.board && removed.contains(id)));
    Ok(json!({"merged": merged, "removed": removed}))
}

cmd!(GLOSS_SELECTED, "pcb.route.glossing.gloss_selected", "Gloss Selected", "Tidy the selected tracks (or `items`): tracks that continue each other in a straight line on one layer and width, with nothing else joined where they meet, become one track, and zero-length tracks go. Nothing moves, so clearances do not change. Returns how many were `merged` and the `removed` ids.", edits: true,
    example: json!({"board": 0}),
    run: |s, v| gloss(s, "pcb.route.glossing.gloss_selected", v, 0));

cmd!(GLOSS_NET, "pcb.route.glossing.gloss_net", "Gloss Net", "Gloss every track of `net` as Gloss Selected does: straight runs split into pieces become one track, and zero-length tracks go.", edits: true,
    example: json!({"board": 0, "net": "GND"}),
    run: |s, v| gloss(s, "pcb.route.glossing.gloss_net", v, 1));

cmd!(GLOSS_ALL, "pcb.route.glossing.gloss_all", "Gloss All", "Gloss every net on the board as Gloss Selected does: straight runs split into pieces become one track, and zero-length tracks go.", edits: true,
    example: json!({"board": 0}),
    run: |s, v| gloss(s, "pcb.route.glossing.gloss_all", v, 2));

cmd!(RETRACE, "pcb.route.retrace_selected", "Retrace Selected", "Give the selected tracks and arcs (or `items`) the preferred width of the Width rule that applies to them now, for example after changing a net class's width. Returns how many `changed`.", edits: true,
    example: json!({"board": 0}),
    run: |s, v| {
        let a: A = params("pcb.route.retrace_selected", v)?;
        let ids: BTreeSet<u64> = a.items.clone().map(|v| v.into_iter().collect()).unwrap_or_else(|| s.selection.iter().filter_map(|x| match x { Sel::Board { board, id } if *board == a.board => Some(*id), _ => None }).collect());
        let b = board_mut(s, a.board)?;
        let w = World::new(b);
        let mut new: Vec<(u64, Coord)> = vec![];
        let mut seen = 0;
        for i in b.items.iter().filter(|i| ids.contains(&i.id.0)) {
            let (l, kind, width) = match &i.kind {
                pcb::Kind::Track { layer, width, .. } => (*layer, ObjectKind::Track, *width),
                pcb::Kind::Arc { layer, width, .. } => (*layer, ObjectKind::Arc, *width),
                _ => continue,
            };
            seen += 1;
            let info = w.info(b, kind, i.net, w.layer_pos(l), None);
            if let Some(p) = w.preferred_width(&info).filter(|p| *p != width) {
                new.push((i.id.0, p));
            }
        }
        if seen == 0 {
            return Err(Error::Refused("select the tracks to retrace first, or give their ids as `items`".into()));
        }
        for i in b.items.iter_mut() {
            if let Some((_, p)) = new.iter().find(|(id, _)| *id == i.id.0)
                && let pcb::Kind::Track { width, .. } | pcb::Kind::Arc { width, .. } = &mut i.kind
            {
                *width = *p;
            }
        }
        Ok(json!({"changed": new.len(), "tracks": seen}))
    });

cmd!(REMOVE_LOOPS, "pcb.route.remove_loops", "Remove Loops", "Where a net's routing makes a loop (two routes between the same points, usually after rerouting a connection), keep the newest route and delete the older tracks that close the loop, with any stubs they leave hanging (vias stay). A track that a branch, pad or via joins part-way, and that is still needed to reach it, is kept whole, even where part of it now hangs; so is one that alone reaches a pour, a filled area or another track it touches. Every net, or only `net`. Returns the `removed` ids.", edits: true,
    example: json!({"board": 0}),
    run: |s, v| {
        let a: A = params("pcb.route.remove_loops", v)?;
        let b = board_mut(s, a.board)?;
        let mut removed = vec![];
        let world = World::new(b);
        for net in nets_of(b, &a.net)? {
            removed.extend(loops(b, &world, net));
        }
        b.items.retain(|i| !removed.contains(&i.id.0));
        s.selection.retain(|x| !matches!(x, Sel::Board { board, id } if *board == a.board && removed.contains(id)));
        Ok(json!({"removed": removed}))
    });

#[cfg(test)]
mod tests {
    use crate::Session;
    use coppercraft_model::pcb;
    use serde_json::json;

    fn tracks(s: &Session) -> usize {
        s.project.boards[0].items.iter().filter(|i| matches!(i.kind, pcb::Kind::Track { .. })).count()
    }

    fn line(s: &mut Session, pts: serde_json::Value, net: &str) -> Vec<u64> {
        let r = s.run("pcb.place.line", json!({"board": 0, "layer": 0, "points": pts, "width": "0.25mm", "net": net})).unwrap();
        r["ids"].as_array().unwrap().iter().map(|x| x.as_u64().unwrap()).collect()
    }

    fn board() -> Session {
        let mut s = crate::session();
        s.run("pcb.board.add", json!({"name": "B"})).unwrap();
        s.run("pcb.outline.rect", json!({"a": [0, 0], "b": ["50mm", "50mm"]})).unwrap();
        s
    }

    #[test]
    fn gloss_joins_straight_pieces_and_leaves_corners() {
        let mut s = board();
        line(&mut s, json!([["5mm", "5mm"], ["10mm", "5mm"], ["15mm", "5mm"], ["20mm", "5mm"], ["20mm", "10mm"]]), "A");
        line(&mut s, json!([["5mm", "20mm"], ["10mm", "20mm"]]), "B");
        line(&mut s, json!([["10mm", "20mm"], ["15mm", "20mm"]]), "B");
        assert_eq!(tracks(&s), 6);
        let r = s.run("pcb.route.glossing.gloss_net", json!({"net": "A"})).unwrap();
        assert_eq!(r["merged"], 2, "{r}");
        assert_eq!(tracks(&s), 4, "A is one straight track and the corner; B is untouched");
        assert!(s.run("pcb.route.glossing.gloss_net", json!({})).unwrap_err().to_string().contains("net"));
        s.run("pcb.route.glossing.gloss_all", json!({})).unwrap();
        assert_eq!(tracks(&s), 3);
        let r = s.run("pcb.route.glossing.gloss_all", json!({})).unwrap();
        assert_eq!(r["merged"], 0, "nothing left to do");
    }

    #[test]
    fn remove_loops_keeps_the_newer_route() {
        let mut s = board();
        for (at, name) in [("5mm", "TP1"), ("25mm", "TP2")] {
            s.run("pcb.place.pad", json!({"at": [at, "5mm"], "hole": "0.8mm", "name": name, "net": "N", "size": ["1.6mm", "1.6mm"]})).unwrap();
        }
        // Old route from (5,5) to (25,5) by a detour, then a new straight one: the detour goes.
        let old = line(&mut s, json!([["5mm", "5mm"], ["5mm", "15mm"], ["25mm", "15mm"], ["25mm", "5mm"]]), "N");
        let new = line(&mut s, json!([["5mm", "5mm"], ["25mm", "5mm"]]), "N");
        // A separate net without a loop is left alone.
        line(&mut s, json!([["5mm", "30mm"], ["25mm", "30mm"]]), "M");
        let r = s.run("pcb.route.remove_loops", json!({})).unwrap();
        let mut gone: Vec<u64> = r["removed"].as_array().unwrap().iter().map(|x| x.as_u64().unwrap()).collect();
        gone.sort();
        assert_eq!(gone, old, "{r}");
        let left: Vec<u64> = s.project.boards[0].items.iter().map(|i| i.id.0).collect();
        assert!(new.iter().all(|i| left.contains(i)));
        assert_eq!(tracks(&s), 2);
        assert_eq!(s.run("pcb.route.remove_loops", json!({})).unwrap()["removed"].as_array().unwrap().len(), 0);
    }

    fn unrouted(s: &mut Session) -> Vec<serde_json::Value> {
        let r = s.run("pcb.drc", json!({})).unwrap();
        r["violations"].as_array().unwrap().iter().filter(|v| v["kind"] == "unrouted").cloned().collect()
    }

    fn pad(s: &mut Session, name: &str, x: &str, y: &str) {
        s.run("pcb.place.pad", json!({"at": [x, y], "hole": "0.8mm", "name": name, "net": "N", "size": ["1.6mm", "1.6mm"]})).unwrap();
    }

    /// An old detour between TP1 and TP2 (left, top, right), a newer straight route, and a
    /// branch to TP3 that joins the middle of one side of the detour.
    fn detour_with_branch(branch: serde_json::Value, tp3: (&str, &str)) -> (Session, Vec<u64>) {
        let mut s = board();
        pad(&mut s, "TP1", "5mm", "5mm");
        pad(&mut s, "TP2", "25mm", "5mm");
        pad(&mut s, "TP3", tp3.0, tp3.1);
        let old = line(&mut s, json!([["5mm", "5mm"], ["5mm", "15mm"], ["25mm", "15mm"], ["25mm", "5mm"]]), "N");
        line(&mut s, branch, "N");
        line(&mut s, json!([["5mm", "5mm"], ["25mm", "5mm"]]), "N");
        (s, old)
    }

    #[test]
    fn remove_loops_keeps_what_a_branch_joins_part_way() {
        for (branch, tp3, keep) in [
            (json!([["15mm", "15mm"], ["15mm", "25mm"]]), ("15mm", "25mm"), 1),
            (json!([["5mm", "10mm"], ["1mm", "10mm"]]), ("1mm", "10mm"), 0),
            (json!([["25mm", "10mm"], ["30mm", "10mm"]]), ("30mm", "10mm"), 2),
        ] {
            let (mut s, old) = detour_with_branch(branch.clone(), tp3);
            assert_eq!(unrouted(&mut s), Vec::<serde_json::Value>::new());
            let r = s.run("pcb.route.remove_loops", json!({})).unwrap();
            assert_eq!(unrouted(&mut s), Vec::<serde_json::Value>::new(), "{branch}: {r}");
            assert!(s.project.boards[0].items.iter().any(|i| i.id.0 == old[keep]), "{branch}: {r}");
            assert!(!r["removed"].as_array().unwrap().is_empty(), "{branch}: the loop is still broken");
        }
    }

    #[test]
    fn remove_loops_keeps_a_track_through_a_pad_or_via() {
        for via in [false, true] {
            let mut s = board();
            pad(&mut s, "TP1", "5mm", "5mm");
            pad(&mut s, "TP2", "25mm", "5mm");
            // The old detour's top runs over a third pad, or a via with a bottom track to it.
            let old = line(&mut s, json!([["5mm", "5mm"], ["5mm", "15mm"], ["25mm", "15mm"], ["25mm", "5mm"]]), "N");
            if via {
                pad(&mut s, "TP3", "15mm", "25mm");
                s.run("pcb.place.via", json!({"board": 0, "at": ["15mm", "15mm"], "diameter": "0.6mm", "hole": "0.3mm", "net": "N"})).unwrap();
                s.run("pcb.place.line", json!({"board": 0, "layer": 1, "points": [["15mm", "15mm"], ["15mm", "25mm"]], "width": "0.25mm", "net": "N"})).unwrap();
            } else {
                pad(&mut s, "TP3", "15mm", "15mm");
            }
            line(&mut s, json!([["5mm", "5mm"], ["25mm", "5mm"]]), "N");
            assert_eq!(unrouted(&mut s), Vec::<serde_json::Value>::new());
            let r = s.run("pcb.route.remove_loops", json!({})).unwrap();
            assert_eq!(unrouted(&mut s), Vec::<serde_json::Value>::new(), "via {via}: {r}");
            assert!(s.project.boards[0].items.iter().any(|i| i.id.0 == old[1]), "{r}");
            assert_eq!(r["removed"].as_array().unwrap().len(), 1, "via {via}: {r}");
        }
    }

    /// An old track through TP1 and TP2 that is also all that reaches TP3, by copper that no track
    /// end meets: a filled area at the track's far end or under its middle, or another track whose
    /// end overlaps the far end. The newer route between TP1 and TP2 must not cost TP3 its connection.
    #[test]
    fn remove_loops_keeps_a_track_that_only_touches_an_area_or_another_track() {
        for how in ["pour at the end", "fill under the middle", "track over the end"] {
            let mut s = board();
            pad(&mut s, "TP1", "5mm", "5mm");
            pad(&mut s, "TP2", "25mm", "5mm");
            let old = line(&mut s, json!([["5mm", "5mm"], ["35mm", "5mm"]]), "N");
            match how {
                "pour at the end" => {
                    pad(&mut s, "TP3", "42mm", "5mm");
                    s.run("pcb.pour.add", json!({"net": "N", "layer": "top", "points": [["32mm", "1mm"], ["46mm", "1mm"], ["46mm", "9mm"], ["32mm", "9mm"]], "settings": {"connect": "direct"}})).unwrap();
                }
                "fill under the middle" => {
                    pad(&mut s, "TP3", "15mm", "1.5mm");
                    s.run("pcb.place.fill", json!({"net": "N", "layer": "top", "a": ["14mm", "1mm"], "b": ["16mm", "5mm"]})).unwrap();
                }
                _ => {
                    pad(&mut s, "TP3", "42mm", "5mm");
                    line(&mut s, json!([["35.1mm", "5mm"], ["42mm", "5mm"]]), "N");
                }
            }
            line(&mut s, json!([["5mm", "5mm"], ["5mm", "15mm"], ["25mm", "15mm"], ["25mm", "5mm"]]), "N");
            assert_eq!(unrouted(&mut s), Vec::<serde_json::Value>::new(), "{how}");
            let r = s.run("pcb.route.remove_loops", json!({})).unwrap();
            assert_eq!(unrouted(&mut s), Vec::<serde_json::Value>::new(), "{how}: {r}");
            assert!(s.project.boards[0].items.iter().any(|i| i.id.0 == old[0]), "{how}: {r}");
        }
    }

    /// Copper under a loop does not keep the old route when the new one reaches that copper too.
    #[test]
    fn remove_loops_still_opens_a_loop_over_an_area() {
        let mut s = board();
        pad(&mut s, "TP1", "5mm", "5mm");
        pad(&mut s, "TP2", "25mm", "5mm");
        s.run("pcb.place.fill", json!({"net": "N", "layer": "top", "a": ["4mm", "4mm"], "b": ["6mm", "16mm"]})).unwrap();
        let old = line(&mut s, json!([["5mm", "5mm"], ["5mm", "15mm"], ["25mm", "15mm"], ["25mm", "5mm"]]), "N");
        line(&mut s, json!([["5mm", "5mm"], ["25mm", "5mm"]]), "N");
        let r = s.run("pcb.route.remove_loops", json!({})).unwrap();
        assert_eq!(r["removed"], json!(old), "{r}");
        assert_eq!(unrouted(&mut s), Vec::<serde_json::Value>::new());
    }

    #[test]
    fn remove_loops_tells_pads_face_to_face_apart() {
        let mut s = board();
        for (name, layer) in [("TOP", 0), ("BOT", 1)] {
            s.run("pcb.place.pad", json!({"at": ["5mm", "5mm"], "layer": layer, "name": name, "net": "GND", "size": ["1.6mm", "1.6mm"]})).unwrap();
        }
        // One route from the top pad to the bottom one: top track, via, bottom track. No loop.
        line(&mut s, json!([["5mm", "5mm"], ["10mm", "5mm"]]), "GND");
        s.run("pcb.place.via", json!({"board": 0, "at": ["10mm", "5mm"], "diameter": "0.6mm", "hole": "0.3mm", "net": "GND"})).unwrap();
        s.run("pcb.place.line", json!({"board": 0, "layer": 1, "points": [["10mm", "5mm"], ["5mm", "5mm"]], "width": "0.25mm", "net": "GND"})).unwrap();
        assert_eq!(unrouted(&mut s), Vec::<serde_json::Value>::new());
        let r = s.run("pcb.route.remove_loops", json!({})).unwrap();
        assert_eq!(r["removed"], json!([]));
        assert_eq!(tracks(&s), 2);
    }

    /// TP1 to TP2 on top, then a newer way: bottom track from TP1, a via in the middle that
    /// spans `vias`, and a top track on to TP2. Returns the old track.
    fn loop_through_vias(vias: &[(u8, u8)]) -> (Session, u64) {
        let mut s = board();
        s.run("pcb.stackup", json!({"board": 0, "layers": 4})).unwrap();
        pad(&mut s, "TP1", "5mm", "5mm");
        pad(&mut s, "TP2", "25mm", "5mm");
        let old = line(&mut s, json!([["5mm", "5mm"], ["25mm", "5mm"]]), "N")[0];
        s.run("pcb.place.line", json!({"board": 0, "layer": 3, "points": [["5mm", "5mm"], ["15mm", "15mm"]], "width": "0.25mm", "net": "N"})).unwrap();
        for &(from, to) in vias {
            let r = s.run("pcb.place.via", json!({"board": 0, "at": ["15mm", "15mm"], "diameter": "0.6mm", "hole": "0.3mm", "net": "N"})).unwrap();
            for i in &mut super::super::board_mut(&mut s, 0).unwrap().items {
                if i.id.0 == r["id"].as_u64().unwrap()
                    && let pcb::Kind::Via(v) = &mut i.kind
                {
                    (v.from, v.to) = (pcb::Layer::Copper(from), pcb::Layer::Copper(to));
                }
            }
        }
        line(&mut s, json!([["15mm", "15mm"], ["25mm", "5mm"]]), "N");
        (s, old)
    }

    #[test]
    fn remove_loops_knows_which_layers_a_blind_via_reaches() {
        // The via stops above the bottom track, so there is one connection and no loop.
        let (mut s, old) = loop_through_vias(&[(0, 1)]);
        let r = s.run("pcb.route.remove_loops", json!({})).unwrap();
        assert!(s.project.boards[0].items.iter().any(|i| i.id.0 == old), "{r}");
        assert_eq!(unrouted(&mut s), Vec::<serde_json::Value>::new());
        // Stacked vias that together reach the bottom track do make a loop.
        for vias in [[(0, 2), (2, 3)], [(2, 3), (0, 2)]] {
            let (mut s, old) = loop_through_vias(&vias);
            let r = s.run("pcb.route.remove_loops", json!({})).unwrap();
            assert_eq!(r["removed"], json!([old]), "{vias:?}: {r}");
        }
    }

    #[test]
    fn retrace_sets_the_rule_width() {
        let mut s = board();
        let ids = line(&mut s, json!([["5mm", "5mm"], ["20mm", "5mm"]]), "A");
        assert!(s.run("pcb.route.retrace_selected", json!({})).unwrap_err().to_string().contains("select the tracks"));
        let r = s.run("pcb.route.retrace_selected", json!({"items": ids})).unwrap();
        assert_eq!(r["tracks"], 1);
        let w = s.project.boards[0].items.iter().find_map(|i| match i.kind { pcb::Kind::Track { width, .. } => Some(width), _ => None }).unwrap();
        assert_eq!(r["changed"] == 1, w != 250_000, "{r} {w}");
    }
}
