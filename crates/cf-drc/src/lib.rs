//! Design rule checks for a board: clearance, shorts, widths, holes, annular rings, board edge
//! distance and unrouted connections. Units are integer nanometres, Y up.

mod geom;

use cf_geom::{Arc, Coord, Placement, Point, Rect, mm, pt, to_mm};
use cf_model::Id;
use cf_model::pcb::{self, *};
use geom::{Geo, distance};
use serde::Serialize;
use std::collections::{HashMap, HashSet};

/// Overlap or contact tolerance in nanometres.
const TOUCH: f64 = 1.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rules {
    pub clearance: Coord,
    pub min_width: Coord,
    pub min_hole: Coord,
    pub min_annular: Coord,
    pub edge_clearance: Coord,
}

impl Default for Rules {
    fn default() -> Self {
        Rules { clearance: mm(0.2), min_width: mm(0.15), min_hole: mm(0.3), min_annular: mm(0.13), edge_clearance: mm(0.3) }
    }
}

impl Rules {
    /// The board's own rules where it has them (Clearance, Width, HoleSize, RoutingVias), else
    /// the defaults. Of several rules of one kind the board-wide one with the best priority wins.
    pub fn from_board(board: &Board) -> Rules {
        let mut rules = Rules::default();
        let mut rs: Vec<&Rule> = board.rules.iter().filter(|r| r.enabled).collect();
        rs.sort_by_key(|r| (!r.scope.iter().any(|s| s.eq_ignore_ascii_case("all")), r.priority));
        let (mut c, mut w, mut h, mut v) = (false, false, false, false);
        for r in rs {
            match r.kind {
                RuleKind::Clearance { min } if !c => {
                    rules.clearance = min;
                    c = true;
                }
                RuleKind::Width { min, .. } if !w => {
                    rules.min_width = min;
                    w = true;
                }
                RuleKind::HoleSize { min, .. } if !h => {
                    rules.min_hole = min;
                    h = true;
                }
                RuleKind::RoutingVia { min_diameter, min_hole, .. } if !v && min_diameter > min_hole => {
                    rules.min_annular = (min_diameter - min_hole) / 2;
                    v = true;
                }
                _ => {}
            }
        }
        rules
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Clearance,
    Short,
    Width,
    Hole,
    AnnularRing,
    EdgeClearance,
    Unrouted,
}

/// What a violation points at.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemRef {
    /// A free board item.
    Item(Id),
    /// A pad of a component.
    Pad { designator: String, pad: String },
    /// Another primitive inside a component's footprint.
    Part { designator: String, id: Id },
}

impl std::fmt::Display for ItemRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ItemRef::Item(id) => write!(f, "item {}", id.0),
            ItemRef::Pad { designator, pad } => write!(f, "{designator}.{pad}"),
            ItemRef::Part { designator, id } => write!(f, "{designator} item {}", id.0),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Violation {
    pub kind: Kind,
    pub message: String,
    pub at: Point,
    pub items: Vec<ItemRef>,
}

struct Obj {
    layer: usize,
    net: Option<NetId>,
    geo: Geo,
    /// Distinct per source primitive; the copies of one through pad on every layer share it.
    owner: usize,
    key: ItemRef,
    is_pad: bool,
}

struct Ctx<'a> {
    rules: &'a Rules,
    layers: Vec<Layer>,
    objs: Vec<Obj>,
    out: Vec<Violation>,
    owners: usize,
}

/// Footprint frame to world.
#[derive(Clone, Copy)]
struct Xf(Option<Placement>);

impl Xf {
    fn p(&self, p: Point) -> Point {
        self.0.map_or(p, |pl| pl.apply(p))
    }
    fn mirror(&self) -> bool {
        self.0.is_some_and(|p| p.mirror)
    }
    fn angle(&self, a: f64) -> f64 {
        self.0.map_or(a, |p| p.angle(a))
    }
    fn arc(&self, a: &Arc) -> Arc {
        match self.0 {
            None => *a,
            Some(pl) => Arc { centre: pl.apply(a.centre), radius: a.radius, start: pl.angle(a.start), sweep: if pl.mirror { -a.sweep } else { a.sweep } },
        }
    }
}

/// Run every check on a board.
pub fn check(board: &Board, rules: &Rules) -> Vec<Violation> {
    let mut layers: Vec<Layer> = board.stack.layers.iter().filter(|l| matches!(l.kind, StackKind::Signal | StackKind::Plane)).filter_map(|l| l.layer).collect();
    if layers.is_empty() {
        layers = vec![Layer::Copper(0), Layer::Copper(1)];
    }
    let mut cx = Ctx { rules, layers, objs: vec![], out: vec![], owners: 0 };
    for item in &board.items {
        cx.item(item, Xf(None), None);
    }
    for comp in &board.components {
        for item in &comp.footprint.items {
            cx.item(item, Xf(Some(comp.placement)), Some(&comp.designator));
        }
    }
    cx.pairs(board);
    cx.edges(board);
    cx.out
}

fn rotated(pts: &[Point], c: Point, angle: f64) -> Vec<Point> {
    pts.iter().map(|p| p.rotated(angle) + c).collect()
}

fn oval(at: Point, w: Coord, h: Coord, angle: f64) -> Geo {
    let (long, short) = (w.max(h), w.min(h));
    let half = (long - short) / 2;
    let dir = if w >= h { pt(half, 0) } else { pt(0, half) }.rotated(angle);
    Geo::capsule(at - dir, at + dir, short)
}

fn rounded_rect(c: Point, w: Coord, h: Coord, r: Coord, angle: f64) -> Vec<Point> {
    let (hw, hh) = (w / 2 - r, h / 2 - r);
    let mut pts = vec![];
    for (k, (sx, sy)) in [(1, 1), (-1, 1), (-1, -1), (1, -1)].into_iter().enumerate() {
        for i in 0..=6 {
            let a = k as f64 * 90.0 + 90.0 * i as f64 / 6.0;
            pts.push(pt(sx * hw, sy * hh) + Point::polar(Point::ZERO, r, a));
        }
    }
    rotated(&pts, c, angle)
}

fn pad_geo(at: Point, angle: f64, shape: PadShape, size: Point) -> Option<Geo> {
    let (w, h) = (size.x, size.y);
    if w <= 0 || h <= 0 {
        return None;
    }
    let (hw, hh) = (w / 2, h / 2);
    Some(match shape {
        PadShape::Round => oval(at, w, h, angle),
        PadShape::Rect => Geo::polygon(vec![rotated(&[pt(-hw, -hh), pt(hw, -hh), pt(hw, hh), pt(-hw, hh)], at, angle)]),
        PadShape::Octagon => {
            let k = w.min(h) / 4;
            Geo::polygon(vec![rotated(&[pt(hw - k, -hh), pt(hw, -hh + k), pt(hw, hh - k), pt(hw - k, hh), pt(-hw + k, hh), pt(-hw, hh - k), pt(-hw, -hh + k), pt(-hw + k, -hh)], at, angle)])
        }
        PadShape::RoundRect(pct) => {
            let r = (w.min(h) as f64 / 2.0 * f64::from(pct) / 100.0).round() as Coord;
            if r <= 0 {
                return pad_geo(at, angle, PadShape::Rect, size);
            }
            if 2 * r >= w.min(h) {
                return Some(oval(at, w, h, angle));
            }
            Geo::polygon(vec![rounded_rect(at, w, h, r, angle)])
        }
    })
}

impl Ctx<'_> {
    fn n(&self) -> usize {
        self.layers.len()
    }

    fn cu_pos(&self, l: Layer) -> Option<usize> {
        self.layers.iter().position(|x| *x == l).or(match l {
            Layer::Copper(i) if (i as usize) < self.n() => Some(i as usize),
            _ => None,
        })
    }

    /// World copper layer positions a primitive on `l` lands on.
    fn targets(&self, l: Layer, mirror: bool) -> Vec<usize> {
        match l {
            Layer::Copper(_) | Layer::Plane(_) => self.cu_pos(l).map(|p| if mirror { self.n() - 1 - p } else { p }).into_iter().collect(),
            Layer::MultiLayer => (0..self.n()).collect(),
            _ => vec![],
        }
    }

    fn add(&mut self, layer: usize, net: Option<NetId>, geo: Geo, owner: usize, key: &ItemRef, is_pad: bool) {
        self.objs.push(Obj { layer, net, geo, owner, key: key.clone(), is_pad });
    }

    fn item(&mut self, item: &Item, xf: Xf, designator: Option<&str>) {
        let owner = self.owners;
        self.owners += 1;
        let key = match (&item.kind, designator) {
            (pcb::Kind::Pad(p), Some(d)) => ItemRef::Pad { designator: d.to_string(), pad: p.name.clone() },
            (_, Some(d)) => ItemRef::Part { designator: d.to_string(), id: item.id },
            (_, None) => ItemRef::Item(item.id),
        };
        match &item.kind {
            pcb::Kind::Track { layer, a, b, width } => {
                self.width(*width, &key, xf.p(*a));
                for t in self.targets(*layer, xf.mirror()) {
                    self.add(t, item.net, Geo::capsule(xf.p(*a), xf.p(*b), *width), owner, &key, false);
                }
            }
            pcb::Kind::Arc { layer, arc, width } => {
                let arc = xf.arc(arc);
                let pts = arc.flatten(2000);
                self.width(*width, &key, arc.start_point());
                for t in self.targets(*layer, xf.mirror()) {
                    for w in pts.windows(2) {
                        self.add(t, item.net, Geo::capsule(w[0], w[1], *width), owner, &key, false);
                    }
                }
            }
            pcb::Kind::Via(v) => self.via(item, v, xf, owner, &key),
            pcb::Kind::Pad(p) => self.pad(item, p, xf, owner, &key),
            pcb::Kind::Fill { layer, a, b, angle } => {
                let c = pt((a.x + b.x) / 2, (a.y + b.y) / 2);
                let (hw, hh) = ((b.x - a.x).abs() / 2, (b.y - a.y).abs() / 2);
                let ring: Vec<Point> = [pt(-hw, -hh), pt(hw, -hh), pt(hw, hh), pt(-hw, hh)].iter().map(|p| xf.p(p.rotated(*angle) + c)).collect();
                for t in self.targets(*layer, xf.mirror()) {
                    self.add(t, item.net, Geo::polygon(vec![ring.clone()]), owner, &key, false);
                }
            }
            pcb::Kind::Region { layer, polygon, kind: RegionKind::Copper } => {
                let rings = std::iter::once(&polygon.outline).chain(polygon.holes.iter()).map(|r| r.iter().map(|p| xf.p(*p)).collect()).collect::<Vec<Vec<Point>>>();
                for t in self.targets(*layer, xf.mirror()) {
                    self.add(t, item.net, Geo::polygon(rings.clone()), owner, &key, false);
                }
            }
            pcb::Kind::Pour(p) => {
                for g in &p.fill {
                    let rings = std::iter::once(&g.outline).chain(g.holes.iter()).map(|r| r.iter().map(|q| xf.p(*q)).collect()).collect::<Vec<Vec<Point>>>();
                    for t in self.targets(p.layer, xf.mirror()) {
                        self.add(t, p.net.or(item.net), Geo::polygon(rings.clone()), owner, &key, false);
                    }
                }
            }
            _ => {}
        }
    }

    fn width(&mut self, width: Coord, key: &ItemRef, at: Point) {
        if width < self.rules.min_width {
            self.out.push(Violation { kind: Kind::Width, message: format!("{key}: width {:.3} mm is under the minimum {:.3} mm", to_mm(width), to_mm(self.rules.min_width)), at, items: vec![key.clone()] });
        }
    }

    fn hole(&mut self, dia: Coord, ring: Option<Coord>, key: &ItemRef, at: Point) {
        if dia < self.rules.min_hole {
            self.out.push(Violation { kind: Kind::Hole, message: format!("{key}: hole {:.3} mm is under the minimum {:.3} mm", to_mm(dia), to_mm(self.rules.min_hole)), at, items: vec![key.clone()] });
        }
        if let Some(copper) = ring {
            let ring = (copper - dia) / 2;
            if ring < self.rules.min_annular {
                self.out.push(Violation { kind: Kind::AnnularRing, message: format!("{key}: annular ring {:.3} mm is under the minimum {:.3} mm", to_mm(ring), to_mm(self.rules.min_annular)), at, items: vec![key.clone()] });
            }
        }
    }

    fn via(&mut self, item: &Item, v: &Via, xf: Xf, owner: usize, key: &ItemRef) {
        let at = xf.p(v.at);
        self.hole(v.hole, Some(v.diameter), key, at);
        let (Some(a), Some(b)) = (self.cu_pos(v.from), self.cu_pos(v.to)) else {
            return;
        };
        for p in a.min(b)..=a.max(b) {
            self.add(p, item.net, Geo::capsule(at, at, v.diameter), owner, key, false);
        }
    }

    fn pad(&mut self, item: &Item, pad: &Pad, xf: Xf, owner: usize, key: &ItemRef) {
        let n = self.n();
        let at = xf.p(pad.at);
        let angle = xf.angle(pad.angle);
        let net = pad.net.or(item.net);
        let positions: Vec<usize> = match pad.layer {
            Layer::MultiLayer => (0..n).collect(),
            l => self.cu_pos(l).into_iter().collect(),
        };
        for p in positions {
            let (shape, size) = if p + 1 == n && n > 1 { pad.bottom.unwrap_or((pad.shape, pad.size)) } else { (pad.shape, pad.size) };
            let wp = if xf.mirror() { n - 1 - p } else { p };
            if let Some(g) = pad_geo(at, angle, shape, size) {
                self.add(wp, net, g, owner, key, true);
            }
        }
        if let Some(h) = &pad.hole {
            let ring = (h.plated && h.slot.is_none()).then(|| pad.size.x.min(pad.size.y));
            self.hole(h.diameter, ring, key, at);
        }
    }

    /// Clearance, shorts and connectivity, from one sweep over each layer.
    fn pairs(&mut self, board: &Board) {
        let margin = self.rules.clearance.max(0);
        let mut uf = Uf::new(self.objs.len());
        let mut first: HashMap<usize, usize> = HashMap::new();
        for (i, o) in self.objs.iter().enumerate() {
            match first.get(&o.owner) {
                Some(&j) => uf.union(i, j),
                None => {
                    first.insert(o.owner, i);
                }
            }
        }
        let mut seen: HashSet<(Kind, ItemRef, ItemRef)> = HashSet::new();
        let mut found = vec![];
        for layer in 0..self.n() {
            let mut idx: Vec<usize> = (0..self.objs.len()).filter(|&i| self.objs[i].layer == layer).collect();
            idx.sort_by_key(|&i| self.objs[i].geo.bbox.min.x);
            for (a, &i) in idx.iter().enumerate() {
                let bi = self.objs[i].geo.bbox;
                for &j in &idx[a + 1..] {
                    let bj = self.objs[j].geo.bbox;
                    if bj.min.x > bi.max.x + margin {
                        break;
                    }
                    if bj.min.y > bi.max.y + margin || bj.max.y < bi.min.y - margin {
                        continue;
                    }
                    let (oi, oj) = (&self.objs[i], &self.objs[j]);
                    if oi.owner == oj.owner {
                        continue;
                    }
                    let same = oi.net.is_some() && oi.net == oj.net;
                    if !same && oi.net.is_none() && oj.net.is_none() {
                        continue;
                    }
                    let (d, at) = distance(&oi.geo, &oj.geo);
                    if same {
                        if d <= TOUCH {
                            uf.union(i, j);
                        }
                        continue;
                    }
                    let both = oi.net.is_some() && oj.net.is_some();
                    let kind = if both && d <= TOUCH {
                        Kind::Short
                    } else if d < self.rules.clearance as f64 {
                        Kind::Clearance
                    } else {
                        continue;
                    };
                    let (ka, kb) = if oi.key <= oj.key { (oi.key.clone(), oj.key.clone()) } else { (oj.key.clone(), oi.key.clone()) };
                    if !seen.insert((kind, ka.clone(), kb.clone())) {
                        continue;
                    }
                    let message = match kind {
                        Kind::Short => format!("{ka} and {kb} on different nets touch"),
                        _ => format!("{ka} and {kb} are {:.3} mm apart, minimum {:.3} mm", to_mm(d.max(0.0).round() as Coord), to_mm(self.rules.clearance)),
                    };
                    found.push(Violation { kind, message, at, items: vec![ka, kb] });
                }
            }
        }
        self.out.extend(found);
        self.unrouted(board, &mut uf);
    }

    fn unrouted(&mut self, board: &Board, uf: &mut Uf) {
        let mut islands: HashMap<NetId, Vec<(usize, usize)>> = HashMap::new();
        for (i, o) in self.objs.iter().enumerate() {
            let (true, Some(net)) = (o.is_pad, o.net) else { continue };
            let root = uf.find(i);
            let list = islands.entry(net).or_default();
            if !list.iter().any(|(r, _)| *r == root) {
                list.push((root, i));
            }
        }
        let mut nets: Vec<_> = islands.into_iter().collect();
        nets.sort_by_key(|(n, _)| *n);
        for (net, list) in nets {
            let name = board.net_name(net).unwrap_or("?");
            let (_, head) = list[0];
            for &(_, i) in &list[1..] {
                let o = &self.objs[i];
                let at = o.geo.bbox.centre();
                self.out.push(Violation { kind: Kind::Unrouted, message: format!("net {name}: {} is not connected to {}", o.key, self.objs[head].key), at, items: vec![self.objs[head].key.clone(), o.key.clone()] });
            }
        }
    }

    /// Copper too close to the board edge or a cutout.
    fn edges(&mut self, board: &Board) {
        let mut segs: Vec<(Point, Point)> = vec![];
        for e in board.outline.iter().chain(board.cutouts.iter().flatten()) {
            match e {
                Edge::Line { a, b } => segs.push((*a, *b)),
                Edge::Arc { arc } => segs.extend(arc.flatten(2000).windows(2).map(|w| (w[0], w[1]))),
            }
        }
        if segs.is_empty() {
            return;
        }
        let limit = self.rules.edge_clearance;
        let edge: Vec<Geo> = segs.iter().map(|(a, b)| Geo::capsule(*a, *b, 0)).collect();
        let mut seen: HashSet<ItemRef> = HashSet::new();
        let mut found = vec![];
        for o in &self.objs {
            if seen.contains(&o.key) {
                continue;
            }
            let probe: Rect = o.geo.bbox.inflate(limit);
            let mut best: Option<(f64, Point)> = None;
            for (e, (a, b)) in edge.iter().zip(&segs) {
                if !probe.intersects(&Rect::new(*a, *b)) {
                    continue;
                }
                let (d, at) = distance(&o.geo, e);
                if d < limit as f64 && best.is_none_or(|(bd, _)| d < bd) {
                    best = Some((d, at));
                }
            }
            if let Some((d, at)) = best {
                seen.insert(o.key.clone());
                found.push(Violation { kind: Kind::EdgeClearance, message: format!("{} is {:.3} mm from the board edge, minimum {:.3} mm", o.key, to_mm(d.max(0.0).round() as Coord), to_mm(limit)), at, items: vec![o.key.clone()] });
            }
        }
        self.out.extend(found);
    }
}

impl PartialOrd for ItemRef {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for ItemRef {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.to_string().cmp(&other.to_string())
    }
}

struct Uf(Vec<usize>);

impl Uf {
    fn new(n: usize) -> Uf {
        Uf((0..n).collect())
    }
    fn find(&mut self, mut i: usize) -> usize {
        while self.0[i] != i {
            self.0[i] = self.0[self.0[i]];
            i = self.0[i];
        }
        i
    }
    fn union(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        if a != b {
            self.0[a.max(b)] = a.min(b);
        }
    }
}

#[cfg(test)]
mod tests;
