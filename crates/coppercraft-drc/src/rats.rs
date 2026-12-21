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
    let mut layers: Vec<Layer> = board.stack.layers.iter().filter(|l| matches!(l.kind, StackKind::Signal | StackKind::Plane)).filter_map(|l| l.layer).collect();
    if layers.is_empty() {
        layers = vec![Layer::Copper(0), Layer::Copper(1)];
    }
    let mut cx = Ctx { board, rules: &[], profile_widths: Default::default(), infos: vec![], layers, objs: vec![], out: vec![], owners: 0 };
    for item in &board.items {
        cx.item(item, Xf(None), None);
    }
    for comp in &board.components {
        for item in &comp.footprint.items {
            cx.item(item, Xf(Some(comp.placement.xf())), Some(comp));
        }
    }
    let objs = &cx.objs;
    // Copper islands: one owner's copies, and same-net copper that touches on a layer.
    let mut uf = Uf::new(objs.len());
    let mut first: HashMap<usize, usize> = HashMap::new();
    for (i, o) in objs.iter().enumerate() {
        match first.get(&o.owner) {
            Some(&j) => uf.union(i, j),
            None => {
                first.insert(o.owner, i);
            }
        }
    }
    for layer in 0..cx.layers.len() {
        let mut idx: Vec<usize> = (0..objs.len()).filter(|&i| objs[i].layer == layer && objs[i].net.is_some()).collect();
        idx.sort_by_key(|&i| objs[i].geo.bbox.min.x);
        for (k, &i) in idx.iter().enumerate() {
            let bi = objs[i].geo.bbox;
            for &j in &idx[k + 1..] {
                let bj = objs[j].geo.bbox;
                if bj.min.x > bi.max.x {
                    break;
                }
                if bj.min.y > bi.max.y || bj.max.y < bi.min.y || objs[i].net != objs[j].net || uf.find(i) == uf.find(j) {
                    continue;
                }
                if distance(&objs[i].geo, &objs[j].geo).0 <= TOUCH {
                    uf.union(i, j);
                }
            }
        }
    }
    // Per net, the pad centres of each island.
    let mut nets: HashMap<NetId, Vec<(usize, Vec<Point>)>> = HashMap::new();
    let mut seen: HashSet<usize> = HashSet::new();
    for (i, o) in objs.iter().enumerate() {
        let (true, Some(net)) = (o.is_pad, o.net) else { continue };
        if !seen.insert(o.owner) {
            continue;
        }
        let root = uf.find(i);
        let list = nets.entry(net).or_default();
        let at = o.geo.bbox.centre();
        match list.iter_mut().find(|(r, _)| *r == root) {
            Some((_, pts)) => pts.push(at),
            None => list.push((root, vec![at])),
        }
    }
    let mut nets: Vec<_> = nets.into_iter().collect();
    nets.sort_by_key(|(n, _)| *n);
    let mut out = vec![];
    for (net, islands) in nets {
        // Prim's algorithm over islands; the cost of joining two is their closest pad pair.
        let mut joined = vec![false; islands.len()];
        joined[0] = true;
        for _ in 1..islands.len() {
            let mut best: Option<(i128, usize, Point, Point)> = None;
            for (_, ia) in islands.iter().enumerate().filter(|(a, _)| joined[*a]) {
                for (b, ib) in islands.iter().enumerate().filter(|(b, _)| !joined[*b]) {
                    for &pa in &ia.1 {
                        for &pb in &ib.1 {
                            let (dx, dy) = ((pa.x - pb.x) as i128, (pa.y - pb.y) as i128);
                            let d = dx * dx + dy * dy;
                            if best.is_none_or(|(bd, ..)| d < bd) {
                                best = Some((d, b, pa, pb));
                            }
                        }
                    }
                }
            }
            let Some((_, b, pa, pb)) = best else { break };
            joined[b] = true;
            out.push(Rat { net, a: pa, b: pb });
        }
    }
    out
}
