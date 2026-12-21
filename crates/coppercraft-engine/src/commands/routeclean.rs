//! Route > Glossing, Retrace Selected and Remove Loops: tidy routing that is already on the
//! board without rerouting it.

use super::board_mut;
use crate::{Command, Error, Result, Sel, Session, params};
use coppercraft_model::geom::{Coord, Point, distance_to_segment};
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
}

fn near(p: Point, q: Point) -> bool {
    ((p.x - q.x) as f64).hypot((p.y - q.y) as f64) <= 1_000.0
}

fn graph(b: &pcb::Board, net: pcb::NetId) -> Graph {
    let pads: Vec<(Option<pcb::Layer>, coppercraft_model::geom::Rect)> = super::selmore::pieces(b, 0).into_iter().filter_map(|(p, _)| Some((p.layer, p.pad?))).collect();
    let vias: Vec<(u64, Point, Coord)> = b.items.iter().filter(|i| i.net == Some(net)).filter_map(|i| match &i.kind { pcb::Kind::Via(v) => Some((i.id.0, v.at, v.diameter / 2)), _ => None }).collect();
    let mut g = Graph { nodes: vias.iter().map(|v| Node::Via(v.0)).collect(), edges: vec![] };
    let node = |g: &mut Graph, p: Point, l: pcb::Layer| -> usize {
        let key = if let Some(k) = pads.iter().position(|(pl, r)| pl.is_none_or(|pl| pl == l || pl == pcb::Layer::MultiLayer) && r.contains(p)) {
            Node::Pad(k)
        } else if let Some(v) = vias.iter().find(|v| ((p.x - v.1.x) as f64).hypot((p.y - v.1.y) as f64) <= v.2 as f64) {
            Node::Via(v.0)
        } else {
            g.nodes.iter().find(|n| matches!(n, Node::Free(nl, q) if *nl == l && near(*q, p))).copied().unwrap_or(Node::Free(l, p))
        };
        g.nodes.iter().position(|n| *n == key).unwrap_or_else(|| {
            g.nodes.push(key);
            g.nodes.len() - 1
        })
    };
    for i in b.items.iter().filter(|i| i.net == Some(net)) {
        let (l, a, z, straight) = match &i.kind {
            pcb::Kind::Track { layer, a, b, .. } => (*layer, *a, *b, true),
            pcb::Kind::Arc { layer, arc, .. } => (*layer, arc.start_point(), arc.end_point(), false),
            _ => continue,
        };
        let ends = [node(&mut g, a, l), node(&mut g, z, l)];
        g.edges.push((i.id.0, ends, straight.then_some([a, z])));
    }
    g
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

/// The tracks and arcs to take out so no net has a loop: the newest routing is kept, the
/// older copper that closes a loop goes, and so do the stubs left hanging by it.
fn loops(b: &pcb::Board, net: pcb::NetId) -> Vec<u64> {
    let g = graph(b, net);
    let mut order: Vec<usize> = (0..g.edges.len()).collect();
    order.sort_by_key(|&e| std::cmp::Reverse(g.edges[e].0));
    let mut parent: Vec<usize> = (0..g.nodes.len()).collect();
    let mut gone = vec![false; g.edges.len()];
    for e in order {
        let [u, v] = g.edges[e].1;
        let (ru, rv) = (find(&mut parent, u), find(&mut parent, v));
        if ru == rv {
            gone[e] = true;
        } else {
            parent[ru] = rv;
        }
    }
    if !gone.iter().any(|g| *g) {
        return vec![];
    }
    let degree = |gone: &[bool], n: usize| g.edges.iter().zip(gone).filter(|((_, ends, _), x)| !*x && ends.contains(&n)).count();
    let all = vec![false; g.edges.len()];
    let before: Vec<usize> = (0..g.nodes.len()).map(|n| degree(&all, n)).collect();
    // Pads and vias are where routes legitimately end; a meeting point of tracks left with one
    // track after a removal is the hanging end of the old route.
    loop {
        let mut changed = false;
        for n in 0..g.nodes.len() {
            if !matches!(g.nodes[n], Node::Free(..)) || degree(&gone, n) != 1 || before[n] < 2 {
                continue;
            }
            if let Some(e) = (0..g.edges.len()).find(|&e| !gone[e] && g.edges[e].1.contains(&n)) {
                gone[e] = true;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    g.edges.iter().zip(&gone).filter(|(_, x)| **x).map(|(e, _)| e.0).collect()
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
        let w = coppercraft_drc::world::World::new(b);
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

cmd!(REMOVE_LOOPS, "pcb.route.remove_loops", "Remove Loops", "Where a net's routing makes a loop (two routes between the same points, usually after rerouting a connection), keep the newest route and delete the older tracks that close the loop, with any stubs they leave hanging (vias stay). Every net, or only `net`. Returns the `removed` ids.", edits: true,
    example: json!({"board": 0}),
    run: |s, v| {
        let a: A = params("pcb.route.remove_loops", v)?;
        let b = board_mut(s, a.board)?;
        let mut removed = vec![];
        for net in nets_of(b, &a.net)? {
            removed.extend(loops(b, net));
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
        let mut s = Session::default();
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
