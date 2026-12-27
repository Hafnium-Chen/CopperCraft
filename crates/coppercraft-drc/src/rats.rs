//! The ratsnest: per net, the shortest set of lines that joins the copper islands holding its
//! pads (a minimum spanning tree between islands, pad centre to pad centre).

use super::*;

/// One unrouted connection: a line from a pad on one copper island to a pad on another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Rat {
    pub net: NetId,
    pub a: Point,
    pub b: Point,
}

/// The connections still to route on a board, shortest first within each net.
pub fn ratsnest(board: &Board) -> Vec<Rat> {
    lines(board, None)
}

/// [`ratsnest`] while a drag is under way that started at `before`. The fills on `board` are still
/// the ones of before the drag, with the old gaps in them, so what has moved inside a pour of its
/// own net counts as joined to the nearest piece of it, as it will be once the pour is filled again.
pub fn ratsnest_in_drag(board: &Board, before: &Board) -> Vec<Rat> {
    lines(board, Some(before))
}

/// What to tell the user before `board` goes to a fab with connections still to route: how many
/// nets are open, and a few of them.
pub fn open_nets(board: &Board) -> Option<String> {
    let mut nets: Vec<NetId> = ratsnest(board).into_iter().map(|r| r.net).collect();
    nets.dedup();
    let named: Vec<&str> = nets.iter().take(5).map(|n| board.net_name(*n).unwrap_or("?")).collect();
    let more = if nets.len() > 5 { format!(" and {} more", nets.len() - 5) } else { String::new() };
    (!nets.is_empty()).then(|| format!("{} net(s) are not fully connected: {}{more}. A board made from these files has those connections open: route them (pcb.drc lists each place), then make the files again", nets.len(), named.join(", ")))
}

/// The piece of a pour each moved object will join: pairs of objects.
fn refilled(cx: &Ctx, before: &Board) -> Vec<(usize, usize)> {
    let board = cx.board;
    let old: HashMap<Id, &coppercraft_model::Shared<Item>> = before.items.iter().map(|i| (i.id, i)).collect();
    let parts: HashMap<Id, &coppercraft_model::Shared<Component>> = before.components.iter().map(|c| (c.id, c)).collect();
    // An object's owner is its place among the free items, then the items of each part.
    let mut moved: Vec<bool> = board.items.iter().map(|i| old.get(&i.id).is_none_or(|o| *o != i)).collect();
    for c in &board.components {
        let gone = parts.get(&c.id).is_none_or(|o| *o != c);
        moved.extend(c.footprint.items.iter().map(|_| gone));
    }
    let mut pieces: HashMap<usize, Vec<usize>> = HashMap::new();
    for (i, o) in cx.objs.iter().enumerate().filter(|(_, o)| cx.infos[o.info].kind == ObjectKind::Polygon) {
        pieces.entry(o.owner).or_default().push(i);
    }
    let mut out = vec![];
    for (owner, item) in board.items.iter().enumerate() {
        let (pcb::Kind::Pour(p), Some(pieces)) = (&item.kind, pieces.get(&owner)) else { continue };
        let outline = Polygon::new(p.outline.clone());
        let (layer, net) = (cx.objs[pieces[0]].layer, cx.objs[pieces[0]].net);
        for (i, o) in cx.objs.iter().enumerate().filter(|(_, o)| moved[o.owner] && cx.infos[o.info].kind != ObjectKind::Polygon && o.layer == layer && o.net == net && net.is_some()) {
            if outline.contains(o.geo.bbox.centre()) {
                let far = |k: &usize| geom::distance(&o.geo, &cx.objs[*k].geo).0;
                out.extend(pieces.iter().min_by(|a, b| far(a).total_cmp(&far(b))).map(|k| (i, *k)));
            }
        }
    }
    out
}

/// The joined copper a pad, via or other object is part of.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Joined {
    /// The same for all that is joined.
    pub group: usize,
    /// How far the largest piece of a pour in the group reaches, in nanometres: 0 without one.
    pub reach: Coord,
}

/// What each object of `board` is joined to by copper of its net, on any layer: the free objects in
/// their order, then those of each part. None for an object without a net or copper, for a pour, whose
/// pieces can be apart, and for a pad with a hole that is not plated.
pub(crate) fn joined(board: &Board) -> Vec<Option<Joined>> {
    let cx = Ctx::flatten(board, &[]);
    let mut uf = touching(&cx, cx.copper_islands());
    let mut reach: HashMap<usize, Coord> = HashMap::new();
    for (i, o) in cx.objs.iter().enumerate().filter(|(_, o)| cx.infos[o.info].kind == ObjectKind::Polygon) {
        let (r, b) = (reach.entry(uf.find(i)).or_default(), o.geo.bbox);
        *r = (*r).max(b.max.x - b.min.x + b.max.y - b.min.y);
    }
    let mut out = vec![None; cx.owners];
    for (i, o) in cx.objs.iter().enumerate() {
        if o.net.is_some() && cx.infos[o.info].kind != ObjectKind::Polygon && !cx.unplated.contains(&o.owner) {
            let group = uf.find(i);
            out[o.owner] = Some(Joined { group, reach: reach.get(&group).copied().unwrap_or(0) });
        }
    }
    out
}

/// `uf` with the copper of one net that touches joined, layer by layer.
fn touching(cx: &Ctx, mut uf: Uf) -> Uf {
    let objs = &cx.objs;
    for layer in 0..cx.copper.count() {
        let mut idx: Vec<usize> = (0..objs.len()).filter(|&i| objs[i].layer == layer && objs[i].net.is_some()).collect();
        idx.sort_by_key(|&i| objs[i].geo.bbox.min.x);
        for (k, &i) in idx.iter().enumerate() {
            let bi = objs[i].geo.bbox.inflate(TOUCH as Coord);
            for &j in &idx[k + 1..] {
                let bj = objs[j].geo.bbox;
                if bj.min.x > bi.max.x {
                    break;
                }
                if bj.min.y > bi.max.y || bj.max.y < bi.min.y || objs[i].net != objs[j].net || uf.find(i) == uf.find(j) {
                    continue;
                }
                if geom::touches(&objs[i].geo, &objs[j].geo, TOUCH) {
                    uf.union(i, j);
                }
            }
        }
    }
    uf
}

/// The closest pair of points between two islands, as its squared distance and the two points.
fn closest(a: &[Point], b: &[Point]) -> Option<(i128, Point, Point)> {
    let mut best: Option<(i128, Point, Point)> = None;
    for &pa in a {
        for &pb in b {
            let (dx, dy) = ((pa.x - pb.x) as i128, (pa.y - pb.y) as i128);
            let d = dx * dx + dy * dy;
            if best.is_none_or(|(bd, ..)| d < bd) {
                best = Some((d, pa, pb));
            }
        }
    }
    best
}

/// Joins the islands of one net into a spanning tree of rats, shortest first.
pub(crate) fn join(net: NetId, islands: &[(usize, Vec<Point>)], out: &mut Vec<Rat>) {
    // Prim's algorithm over islands; the cost of joining two is their closest pad pair.
    let n = islands.len();
    let Some(first) = islands.first() else { return };
    let mut joined = vec![false; n];
    joined[0] = true;
    let mut best: Vec<Option<(i128, Point, Point)>> = vec![None; n];
    let consider = |to: usize, from: &[Point], best: &mut Vec<Option<(i128, Point, Point)>>| {
        if let Some((d, pa, pb)) = closest(from, &islands[to].1)
            && best[to].is_none_or(|(bd, ..)| d < bd)
        {
            best[to] = Some((d, pa, pb));
        }
    };
    for b in 1..n {
        consider(b, &first.1, &mut best);
    }
    for _ in 1..n {
        let mut pick: Option<(usize, i128, Point, Point)> = None;
        for b in 0..n {
            if joined[b] {
                continue;
            }
            let Some((d, pa, pb)) = best[b] else { continue };
            if pick.is_none_or(|(pd, ..)| d < pd) {
                pick = Some((b, d, pa, pb));
            }
        }
        let Some((b, _, pa, pb)) = pick else { break };
        joined[b] = true;
        out.push(Rat { net, a: pa, b: pb });
        for other in 0..n {
            if !joined[other] {
                consider(other, &islands[b].1, &mut best);
            }
        }
    }
}

fn lines(board: &Board, before: Option<&Board>) -> Vec<Rat> {
    let cx = Ctx::flatten(board, &[]);
    let objs = &cx.objs;
    let mut uf = cx.copper_islands();
    for (i, k) in before.map(|b| refilled(&cx, b)).unwrap_or_default() {
        uf.union(i, k);
    }
    let mut uf = touching(&cx, uf);
    // Per net, the pad centres of each island, with a map from root to its place in the list.
    let mut nets: HashMap<NetId, (Vec<(usize, Vec<Point>)>, HashMap<usize, usize>)> = HashMap::new();
    for (root, i) in cx.pad_islands(&mut uf) {
        let o = &objs[i];
        let Some(net) = o.net else { continue };
        let (list, index) = nets.entry(net).or_default();
        let at = o.geo.bbox.centre();
        match index.get(&root) {
            Some(&k) => list[k].1.push(at),
            None => {
                index.insert(root, list.len());
                list.push((root, vec![at]));
            }
        }
    }
    let mut nets: Vec<_> = nets.into_iter().map(|(net, (islands, _))| (net, islands)).collect();
    nets.sort_by_key(|(n, _)| *n);
    let mut out = vec![];
    for (net, islands) in nets {
        join(net, &islands, &mut out);
    }
    out
}
