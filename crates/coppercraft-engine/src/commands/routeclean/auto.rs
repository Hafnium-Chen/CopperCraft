//! Automatically Remove Loops, as Altium's: a new route that joins two places an older route of the
//! net already joined takes the older one's place. Only what the new route makes redundant goes;
//! loops that were there before, such as a ground mesh, stay.

use super::blocks::Blocks;
use super::routes::{on_routes, quick};
use super::{Graph, Near, Node, Pads, Touching, find, graph, joins_of, links, loops_in, opens, part_way, usual};
use crate::commands::board_mut;
use crate::{Result, Sel, Session};
use coppercraft_drc::world::World;
use coppercraft_model::geom::{Point, Rect, distance_to_segment};
use coppercraft_model::{Id, copper, pcb};
use std::collections::{BTreeMap, BTreeSet, HashSet};

/// A split point this close to the line of the track it is on counts as on it.
const ON_LINE: f64 = 1_000.0;

/// What a track became: the pieces of it that are left, in order. None is all of it.
pub(super) type Cuts = BTreeMap<Id, Vec<[Point; 2]>>;

/// What a new route replaces.
pub(super) struct Plan {
    /// The older items that go, and the tracks of which only pieces are left.
    pub(super) gone: (BTreeSet<Id>, Cuts),
    /// That would cut pads of the net off from each other.
    pub(super) opens: bool,
}

/// Take out of board `board` the older routing the route `new` replaces. Returns the ids of the
/// tracks, arcs and vias removed or cut short, and whether they were all kept because the net would
/// have been left with more unrouted connections.
pub(in crate::commands) fn replaced(s: &mut Session, board: usize, new: &[Id]) -> Result<(Vec<u64>, bool)> {
    let Some(plan) = s.project.boards.get(board).and_then(|b| plan(b, new)) else { return Ok((vec![], false)) };
    if plan.opens {
        return Ok((vec![], true));
    }
    let (gone, cuts) = plan.gone;
    let extra: usize = cuts.values().map(|p| p.len() - 1).sum();
    let mut ids: Vec<Id> = (0..extra).map(|_| s.project.new_id()).collect();
    let b = board_mut(s, board)?;
    let mut more = vec![];
    for i in &mut b.items {
        let Some(left) = cuts.get(&i.id) else { continue };
        let item = pcb::Item::clone(i);
        for (k, at) in left.iter().enumerate() {
            let mut piece = item.clone();
            if let pcb::Kind::Track { a, b, .. } = &mut piece.kind {
                [*a, *b] = *at;
            }
            if k == 0 {
                *i = piece.into();
            } else if let Some(id) = ids.pop() {
                piece.id = id;
                piece.origin = None;
                more.push(piece.into());
            }
        }
    }
    b.items.extend(more);
    b.items.retain(|i| !gone.contains(&i.id));
    s.selection.retain(|x| !matches!(x, Sel::Board { board: k, id } if *k == board && gone.contains(&Id(*id))));
    Ok((gone.iter().chain(cuts.keys()).map(|i| i.0).collect(), false))
}

/// What the route `new` replaces, if anything.
pub(super) fn plan(b: &pcb::Board, new: &[Id]) -> Option<Plan> {
    let fresh: BTreeSet<Id> = new.iter().copied().collect();
    let routing = |k: &pcb::Kind| matches!(k, pcb::Kind::Track { .. } | pcb::Kind::Arc { .. });
    let net = b.items.iter().find(|i| fresh.contains(&i.id) && routing(&i.kind))?.net?;
    // Nothing older to replace, as when a net is routed for the first time.
    b.items.iter().find(|i| i.net == Some(net) && !fresh.contains(&i.id) && routing(&i.kind))?;
    // Only this net matters: its copper, and the pads its tracks may end in.
    let mut work = b.clone();
    work.items.retain(|i| i.net == Some(net) || matches!(i.kind, pcb::Kind::Pad(_)));
    let pieces = split(&mut work, net, &fresh);
    let world = World::new(&work);
    let pads = Pads::of(&world);
    let mut g = graph(&work, net, &pads);
    let mids = part_way(&world, net, &mut g);
    let joins = joins_of(&g, &mids);
    let is_new: Vec<bool> = g.edges.iter().map(|e| fresh.contains(&Id(e.0))).collect();
    if !closes(&g, &joins, &is_new) {
        return None;
    }
    g.loose = loose_vias(&work, net, &g, &fresh);
    let may = replaceable(&g, &joins, &is_new);
    let on = on_routes(&g, &joins, net, &quick);
    let gone = loops_in(&g, &joins, &|e| may[e] && on[e], &|e| !is_new[e] && on[e], &|| Touching::new(&work, &world, net, &g));
    if !gone.contains(&true) {
        return None;
    }
    // Vias that only led to what went.
    let left: BTreeSet<usize> = joins.iter().zip(&gone).filter(|(_, x)| !**x).flat_map(|(j, _)| j.iter().copied()).collect();
    let went: BTreeSet<usize> = joins.iter().zip(&gone).filter(|(_, x)| **x).flat_map(|(j, _)| j.iter().copied()).collect();
    let bare: BTreeSet<u64> = g.loose.iter().filter(|n| went.contains(n) && !left.contains(n)).filter_map(|&n| if let Node::Via(v) = g.nodes[n] { Some(v) } else { None }).collect();
    let mut out: BTreeSet<Id> = g.vias.iter().filter(|v| bare.contains(&v.node)).map(|v| Id(v.id)).collect();
    out.extend(g.edges.iter().zip(&gone).filter(|(e, x)| **x && !pieces.contains_key(&e.0)).map(|(e, _)| Id(e.0)));
    let without: HashSet<Id> = out.iter().copied().chain(g.edges.iter().zip(&gone).filter(|(_, x)| **x).map(|(e, _)| Id(e.0))).collect();
    let opens = opens(&world, net, &without);
    let mut cuts = Cuts::new();
    let mut whole = BTreeSet::new();
    for (e, x) in g.edges.iter().zip(&gone) {
        let (Some(id), Some(at)) = (pieces.get(&e.0), e.2) else { continue };
        let left = cuts.entry(*id).or_default();
        match left.last_mut() {
            _ if *x => { whole.insert(*id); }
            Some(last) if last[1] == at[0] => last[1] = at[1],
            _ => left.push(at),
        }
    }
    out.extend(cuts.iter().filter(|c| c.1.is_empty()).map(|c| *c.0));
    cuts.retain(|id, left| whole.contains(id) && !left.is_empty());
    Some(Plan { gone: (out, cuts), opens })
}

/// Split the older tracks of `net` where another track, a via or a pad of it joins them part-way,
/// so that a route that leaves one there replaces only the rest of it. Returns the track each
/// piece came from by the piece's own id.
fn split(b: &mut pcb::Board, net: pcb::NetId, fresh: &BTreeSet<Id>) -> BTreeMap<u64, Id> {
    let mut stops: Vec<(Option<pcb::Layer>, Point)> = crate::commands::selmore::pieces(b, 0).into_iter().filter_map(|(p, _)| Some((p.layer.filter(|l| *l != pcb::Layer::MultiLayer), p.pad?.centre()))).collect();
    let mut lines = vec![];
    for i in b.items.iter().filter(|i| i.net == Some(net)) {
        match &i.kind {
            pcb::Kind::Track { layer, a, b, .. } => {
                stops.extend([(Some(*layer), *a), (Some(*layer), *b)]);
                lines.push((*layer, *a, *b));
            }
            pcb::Kind::Arc { layer, arc, .. } => stops.extend([arc.start_point(), arc.end_point()].map(|p| (Some(*layer), p))),
            pcb::Kind::Via(v) => stops.push((None, v.at)),
            _ => {}
        }
    }
    let boxes: Vec<Rect> = lines.iter().map(|l| Rect::new(l.1, l.2)).collect();
    let near_stops = Near::new(stops.iter().map(|s| Rect::new(s.1, s.1)).collect(), usual(&boxes));
    let near_lines = Near::new(boxes, 0);
    let mut from = BTreeMap::new();
    let mut id = u64::MAX;
    let mut out = Vec::with_capacity(b.items.len());
    for i in std::mem::take(&mut b.items) {
        let pcb::Kind::Track { layer, a, b, .. } = i.kind else {
            out.push(i);
            continue;
        };
        if i.net != Some(net) || fresh.contains(&i.id) {
            out.push(i);
            continue;
        }
        let area = Rect::new(a, b).inflate(2 * ON_LINE as i64);
        let crossed = near_lines.touching(area).into_iter().map(|l| &lines[l]).filter(|l| l.0 == layer).filter_map(|l| super::crossing(a, b, l.1, l.2));
        let on = |p: &Point| !super::near(*p, a) && !super::near(*p, b) && distance_to_segment(*p, a, b) <= ON_LINE;
        let mut at: Vec<Point> = near_stops.touching(area).into_iter().map(|s| stops[s]).filter(|(l, _)| l.is_none_or(|l| l == layer)).map(|s| s.1).chain(crossed).filter(on).collect();
        at.sort_by(|p, q| a.distance(*p).total_cmp(&a.distance(*q)));
        at.dedup_by(|p, q| super::near(*p, *q));
        if at.is_empty() {
            out.push(i);
            continue;
        }
        let ends: Vec<Point> = std::iter::once(a).chain(at).chain([b]).collect();
        for w in ends.windows(2) {
            let mut piece = pcb::Item::clone(&i);
            piece.id = Id(id);
            from.insert(id, i.id);
            id -= 1;
            if let pcb::Kind::Track { a, b, .. } = &mut piece.kind {
                (*a, *b) = (w[0], w[1]);
            }
            out.push(piece.into());
        }
    }
    b.items = out;
    from
}

/// Whether the new route meets older routing that is all one piece in two places.
fn closes(g: &Graph, joins: &[Vec<usize>], is_new: &[bool]) -> bool {
    let mut parent: Vec<usize> = (0..g.nodes.len()).collect();
    for (j, _) in joins.iter().zip(is_new).filter(|(_, new)| !**new) {
        for &n in j {
            let (a, b) = (find(&mut parent, j[0]), find(&mut parent, n));
            parent[a] = b;
        }
    }
    let ends: BTreeSet<usize> = joins.iter().zip(is_new).filter(|(_, new)| **new).flat_map(|(j, _)| j.iter().copied()).collect();
    let roots: BTreeSet<usize> = ends.iter().map(|&n| find(&mut parent, n)).collect();
    roots.len() < ends.len()
}

/// The older vias that lead nowhere but to tracks: a pour or plane of the net may need the others.
fn loose_vias(b: &pcb::Board, net: pcb::NetId, g: &Graph, fresh: &BTreeSet<Id>) -> BTreeSet<usize> {
    let planes = b.stack.layers.iter().filter_map(|l| l.layer).any(|l| copper::plane(b, l).is_some());
    let areas: Vec<&pcb::Kind> = b.items.iter().filter(|i| i.net == Some(net) && matches!(i.kind, pcb::Kind::Pour(_) | pcb::Kind::Fill { .. } | pcb::Kind::Region { .. })).map(|i| &i.kind).collect();
    let held = |at: Point| planes || areas.iter().any(|k| match k {
        pcb::Kind::Pour(p) => coppercraft_model::outline::contains(&p.outline, at),
        _ => true,
    });
    let stay: BTreeSet<u64> = g.vias.iter().filter(|h| fresh.contains(&Id(h.id)) || held(h.at)).map(|h| h.node).collect();
    g.via_nodes.iter().filter(|(v, _)| !stay.contains(v)).map(|(_, n)| *n).collect()
}

/// The older edges the new route may replace: the only link between two parts of the older routing,
/// and routing with no branch, pad or held via between places the new route passes too (there may
/// be several such routes side by side).
fn replaceable(g: &Graph, joins: &[Vec<usize>], is_new: &[bool]) -> Vec<bool> {
    let old: Vec<usize> = (0..joins.len()).filter(|&e| !is_new[e]).collect();
    let on_new: BTreeSet<usize> = joins.iter().zip(is_new).filter(|(_, new)| **new).flat_map(|(j, _)| j.iter().copied()).collect();
    let passes = |n: usize| !on_new.contains(&n) && (matches!(g.nodes[n], Node::Free(..)) || g.loose.contains(&n));
    let mut group: Vec<usize> = (0..g.nodes.len() + joins.len()).collect();
    for &e in &old {
        for &n in joins[e].iter().filter(|n| passes(**n)) {
            let (a, b) = (find(&mut group, g.nodes.len() + e), find(&mut group, n));
            group[a] = b;
        }
    }
    let mut ends: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    for &e in &old {
        ends.entry(find(&mut group, g.nodes.len() + e)).or_default().extend(joins[e].iter().filter(|n| !passes(**n)));
    }
    ends.retain(|_, at| at.len() > 1 && at.iter().all(|n| on_new.contains(n)));
    // An old edge is the only link when it is where blocks of the older routing meet.
    let older: Vec<Vec<usize>> = joins.iter().zip(is_new).map(|(j, new)| if *new { vec![] } else { j.clone() }).collect();
    let mut ways = Blocks::new(g.nodes.len() + joins.len(), links(&older, g.nodes.len()));
    let mut may = vec![false; joins.len()];
    for &e in &old {
        let direct = ends.contains_key(&find(&mut group, g.nodes.len() + e));
        may[e] = direct || !ways.joined_without(g.nodes.len() + e, |_| true);
    }
    may
}

#[cfg(test)]
mod tests {
    use crate::Session;
    use coppercraft_model::geom::Point;
    use coppercraft_model::pcb;
    use serde_json::{Value, json};

    /// J1_CC2 of the USB hub as it was: down from the connector's pin, across at 45 degrees and
    /// along to R2.2. `old` are its corners in micrometres.
    fn board(old: &[[i64; 2]]) -> Session {
        let mut s = crate::session();
        s.run("pcb.board.add", json!({"name": "B"})).unwrap();
        s.run("pcb.outline.rect", json!({"a": [0, 0], "b": ["30mm", "30mm"]})).unwrap();
        pad(&mut s, "J", [15000, 20000]);
        pad(&mut s, "R", [10000, 12000]);
        line(&mut s, 0, old);
        s
    }

    fn pad(s: &mut Session, name: &str, at: [i64; 2]) {
        s.run("pcb.place.pad", json!({"at": um(at), "layer": 0, "name": name, "net": "N", "size": ["0.6mm", "0.6mm"]})).unwrap();
    }

    fn um(p: [i64; 2]) -> Value {
        json!([p[0] * 1000, p[1] * 1000])
    }

    fn line(s: &mut Session, layer: u8, pts: &[[i64; 2]]) {
        s.run("pcb.place.line", json!({"board": 0, "layer": layer, "points": pts.iter().map(|p| um(*p)).collect::<Vec<_>>(), "width": "0.25mm", "net": "N"})).unwrap();
    }

    fn route(s: &mut Session, pts: &[[i64; 2]]) -> Value {
        s.run("pcb.route.interactive", json!({"from": um(pts[0]), "layer": 0, "width": "0.25mm", "to_points": pts[1..].iter().map(|p| um(*p)).collect::<Vec<_>>(), "remove_loops": true})).unwrap()
    }

    fn unrouted(s: &mut Session) -> usize {
        let r = s.run("pcb.drc", json!({})).unwrap();
        r["violations"].as_array().unwrap().iter().filter(|v| v["kind"] == "unrouted").count()
    }

    /// The length of all the tracks, in micrometres.
    fn copper(s: &Session) -> i64 {
        let len = |p: Point, q: Point| p.distance(q);
        (s.project.boards[0].items.iter().filter_map(|i| if let pcb::Kind::Track { a, b, .. } = i.kind { Some(len(a, b)) } else { None }).sum::<f64>() / 1000.0).round() as i64
    }

    fn long(pts: &[[i64; 2]]) -> i64 {
        pts.windows(2).map(|w| ((w[0][0] - w[1][0]) as f64).hypot((w[0][1] - w[1][1]) as f64)).sum::<f64>().round() as i64
    }

    const HIGH: [[i64; 2]; 4] = [[15000, 20000], [15000, 14000], [13000, 12000], [10000, 12000]];
    const LOW: [[i64; 2]; 5] = [[15000, 20000], [15000, 12000], [13500, 10500], [11500, 10500], [10000, 12000]];

    #[test]
    fn a_new_route_replaces_the_old_one_it_lies_partly_on() {
        for (old, new) in [(HIGH.as_slice(), LOW.as_slice()), (LOW.as_slice(), HIGH.as_slice())] {
            for back in [false, true] {
                let mut s = board(old);
                let mut way = new.to_vec();
                if back {
                    way.reverse();
                }
                let r = route(&mut s, &way);
                assert_eq!(copper(&s), long(new), "{back}: {r}");
                assert_eq!(r["replaced"].as_array().unwrap().len(), old.len() - 1, "{r}");
                assert_eq!(unrouted(&mut s), 0);
                s.undo();
                assert_eq!(copper(&s), long(old), "one undo step brings the old route back");
            }
        }
    }

    #[test]
    fn a_route_that_leaves_and_joins_a_track_part_way_replaces_only_that_part() {
        // From the middle of a track to a pad: the pin keeps its end of that track.
        let mut s = board(&HIGH);
        let r = route(&mut s, &[[15000, 17000], [11000, 13000], [10000, 12000]]);
        assert_eq!(unrouted(&mut s), 0, "{r}");
        assert_eq!(copper(&s), 3000 + long(&[[15000, 17000], [10000, 12000]]), "{r}");
        // From a pad onto the middle of a track.
        let mut s = board(&HIGH);
        let r = route(&mut s, &[[10000, 12000], [15000, 17000]]);
        assert_eq!(unrouted(&mut s), 0, "{r}");
        assert_eq!(copper(&s), 3000 + long(&[[15000, 17000], [10000, 12000]]), "{r}");
        // Round the middle of one long track, which is left in two pieces.
        let mut s = board(&[[15000, 20000], [15000, 5000], [10000, 5000], [10000, 12000]]);
        let round = [[15000, 18000], [17000, 16000], [17000, 10000], [15000, 8000]];
        let r = route(&mut s, &round);
        assert_eq!(unrouted(&mut s), 0, "{r}");
        assert_eq!(copper(&s), 2000 + 3000 + 5000 + 7000 + long(&round), "{r}");
    }

    #[test]
    fn a_third_route_replaces_both_that_were_left_side_by_side() {
        let mut s = board(&HIGH);
        line(&mut s, 0, &LOW);
        let new = [[15000, 20000], [15000, 17000], [10000, 12000]];
        let r = route(&mut s, &new);
        assert_eq!(copper(&s), long(&new), "{r}");
        assert_eq!(unrouted(&mut s), 0);
    }

    #[test]
    fn a_route_replaced_takes_its_vias_along_unless_a_pour_needs_them() {
        for pour in [false, true] {
            let mut s = board(&[[15000, 20000], [18000, 20000]]);
            line(&mut s, 1, &[[18000, 20000], [18000, 12000]]);
            line(&mut s, 0, &[[18000, 12000], [10000, 12000]]);
            for at in [[18000, 20000], [18000, 12000]] {
                s.run("pcb.place.via", json!({"board": 0, "at": um(at), "diameter": "0.6mm", "hole": "0.3mm", "net": "N"})).unwrap();
            }
            if pour {
                s.run("pcb.pour.add", json!({"net": "N", "layer": "bottom", "points": [["16mm", "10mm"], ["20mm", "10mm"], ["20mm", "22mm"], ["16mm", "22mm"]]})).unwrap();
            }
            let r = route(&mut s, &HIGH);
            let vias = s.project.boards[0].items.iter().filter(|i| matches!(i.kind, pcb::Kind::Via(_))).count();
            assert_eq!(vias, if pour { 2 } else { 0 }, "{r}");
            assert!(pour || copper(&s) == long(&HIGH), "{r}");
            assert_eq!(unrouted(&mut s), 0, "{r}");
        }
    }

    #[test]
    fn what_was_there_on_purpose_stays() {
        // A branch to another pad keeps the part of the old route it needs.
        let mut s = board(&HIGH);
        pad(&mut s, "T", [20000, 12000]);
        line(&mut s, 0, &[[15000, 14000], [18000, 14000], [20000, 12000]]);
        let r = route(&mut s, &[[15000, 20000], [10000, 15000], [10000, 12000]]);
        assert_eq!(unrouted(&mut s), 0, "{r}");
        // A ring through pads is a loop already: a chord across it takes nothing away.
        let ring = [[15000, 20000], [15000, 12000], [10000, 12000], [10000, 20000], [15000, 20000]];
        let mut s = board(&ring);
        pad(&mut s, "A", [15000, 12000]);
        pad(&mut s, "C", [10000, 20000]);
        let chord = [[15000, 20000], [12000, 17000], [12000, 14000], [10000, 12000]];
        let r = route(&mut s, &chord);
        assert_eq!(copper(&s) - long(&chord), long(&ring), "{r}");
        // Turned off, both routes stay; left out, it is off.
        let (from, to): (_, Vec<_>) = (um(LOW[0]), LOW[1..].iter().map(|p| um(*p)).collect());
        for off in [json!({"remove_loops": false}), json!({})] {
            let mut p = json!({"from": from, "layer": 0, "width": "0.25mm", "to_points": to});
            p.as_object_mut().unwrap().extend(off.as_object().unwrap().clone());
            let mut s = board(&HIGH);
            let r = s.run("pcb.route.interactive", p).unwrap();
            assert_eq!(copper(&s), long(&HIGH) + long(&LOW), "{r}");
            assert_eq!(r["replaced"], json!([]));
        }
    }
}
