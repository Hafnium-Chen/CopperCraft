//! How long a net is, as Altium's length rules count it: the shortest copper from pad to pad.
//! Copper drawn twice, loops and loose ends add nothing, a via adds the height between the layers
//! it is used on, and a track that stops inside a pad counts on to the pad's centre.

use super::*;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// Ends this close are drawn to meet. Imported ends are rounded, and arcs of a tuned track
/// overlap their neighbours by a few microns.
const MEET: f64 = 5_000.0;

/// A place on one copper layer.
struct Node {
    at: Point,
    layer: usize,
    /// How far copper reaches around it.
    reach: f64,
}

/// A track or arc, from node `ends.0` to node `ends.1`.
struct Path<'a> {
    kind: &'a pcb::Kind,
    ends: (usize, usize),
    half: f64,
    len: f64,
}

impl Path<'_> {
    /// How far along the path the spot nearest `p` is, and how far `p` is from it.
    fn along(&self, p: Point) -> Option<(f64, f64)> {
        match self.kind {
            pcb::Kind::Track { a, b, .. } if self.len > 0.0 => {
                let (d, q) = (*b - *a, p - *a);
                let t = d.dot(q) as f64 / self.len;
                (0.0..=self.len).contains(&t).then(|| (t, d.cross(q) as f64 / self.len)).map(|(t, off)| (t, off.abs()))
            }
            pcb::Kind::Arc { arc, .. } => {
                let q = p - arc.centre;
                let turn = (((q.y as f64).atan2(q.x as f64).to_degrees() - arc.start) * arc.sweep.signum()).rem_euclid(360.0);
                (turn <= arc.sweep.abs()).then(|| (turn.to_radians() * arc.radius as f64, (q.length() - arc.radius as f64).abs()))
            }
            _ => None,
        }
    }

    /// The spot on the path beside `c`, square to it.
    fn beside(&self, c: Point) -> Option<Point> {
        let (t, _) = self.along(c)?;
        let from = |o: Point, d: Point, f: f64| pt(o.x + (d.x as f64 * f).round() as Coord, o.y + (d.y as f64 * f).round() as Coord);
        match self.kind {
            pcb::Kind::Track { a, b, .. } => Some(from(*a, *b - *a, t / self.len)),
            pcb::Kind::Arc { arc, .. } if c != arc.centre => Some(from(arc.centre, c - arc.centre, arc.radius as f64 / c.distance(arc.centre))),
            _ => None,
        }
    }

    /// Where a straight path leaves the circle around `c`, once: its other end is inside.
    fn leaves(&self, c: Point, radius: f64) -> Option<Point> {
        let pcb::Kind::Track { a, b, .. } = self.kind else { return None };
        let (a, b) = if a.distance(c) <= radius { (*a, *b) } else { (*b, *a) };
        if a.distance(c) > radius || b.distance(c) <= radius {
            return None;
        }
        let (d, q) = (b - a, a - c);
        let (dd, dq) = (d.dot(d) as f64, d.dot(q) as f64);
        let t = (-dq + (dq * dq - dd * (q.dot(q) as f64 - radius * radius)).max(0.0).sqrt()) / dd;
        Some(pt(a.x + (d.x as f64 * t).round() as Coord, a.y + (d.y as f64 * t).round() as Coord))
    }
}

/// How long a join is, and how wide the copper it runs along.
type Hop = (f64, f64);

/// A stretch of a net's way from pad to pad.
struct Step {
    /// None through the board, in a via or plated pad.
    layer: Option<usize>,
    width: f64,
    len: f64,
}

#[derive(Default)]
struct Net<'a> {
    nodes: Vec<Node>,
    paths: Vec<Path<'a>>,
    /// Joins of known length: up a via or plated pad, and across a pad.
    links: Vec<(usize, usize, Hop)>,
    /// Joins of a pad to copper that only overlaps it.
    laps: Vec<(usize, usize, Hop)>,
    /// One node for each pad.
    pads: Vec<usize>,
}

impl<'a> Net<'a> {
    fn node(&mut self, at: Point, layer: usize, reach: f64) -> usize {
        self.nodes.push(Node { at, layer, reach });
        self.nodes.len() - 1
    }

    /// A node on each of `layers` at one spot, joined through the board.
    fn barrel(&mut self, at: Point, layers: impl Iterator<Item = usize>, reach: f64, heights: &[f64]) -> Vec<usize> {
        let on: Vec<usize> = layers.map(|l| self.node(at, l, reach)).collect();
        for w in on.windows(2) {
            let (a, b) = (self.nodes[w[0]].layer, self.nodes[w[1]].layer);
            self.links.push((w[0], w[1], ((heights[a] - heights[b]).abs(), 0.0)));
        }
        on
    }

    fn of(board: &'a Board, net: NetId, copper: &Copper) -> Net<'a> {
        let heights = heights(board, copper);
        let mut n = Net::default();
        for i in board.items.iter().filter(|i| i.net == Some(net)) {
            let (layer, a, b, width, len) = match &i.kind {
                pcb::Kind::Track { layer, a, b, width } => (*layer, *a, *b, *width, a.distance(*b)),
                pcb::Kind::Arc { layer, arc, width } => (*layer, arc.start_point(), arc.end_point(), *width, arc.radius as f64 * arc.sweep.abs().to_radians()),
                pcb::Kind::Via(v) => {
                    if let Some((a, b)) = copper.via(v, Place::FREE) {
                        n.barrel(v.at, a..=b, v.diameter as f64 / 2.0, &heights);
                    }
                    continue;
                }
                _ => continue,
            };
            let Some(layer) = copper.pos(layer) else { continue };
            let half = width as f64 / 2.0;
            let ends = (n.node(a, layer, half), n.node(b, layer, half));
            n.paths.push(Path { kind: &i.kind, ends, half, len });
        }
        let free = board.items.iter().map(|i| (&**i, Place::FREE));
        let placed = board.components.iter().flat_map(|c| c.footprint.items.iter().map(|i| (i, Place::of(c))));
        for (i, place) in free.chain(placed) {
            let pcb::Kind::Pad(p) = &i.kind else { continue };
            if p.net.or(i.net) == Some(net) {
                n.pad(p, place, copper, &heights);
            }
        }
        n
    }

    /// A pad, with everything that ends on it joined straight to its centre.
    fn pad(&mut self, p: &Pad, place: Place, copper: &Copper, heights: &[f64]) {
        let (at, angle) = (place.p(p.at), place.angle(p.angle));
        let mut on: Vec<_> = copper.pad(p, place).filter(|o| o.here).map(|o| (o.at, o.size, pad_geo(at, angle, o.shape, o.size))).collect();
        on.sort_unstable_by_key(|o| o.0);
        let others = self.nodes.len();
        let mine = self.barrel(at, on.iter().map(|o| o.0), 0.0, heights);
        self.pads.extend(mine.first());
        for (m, (layer, size, geo)) in mine.into_iter().zip(on) {
            let Some(geo) = geo else { continue };
            // How far a spot is from the pad's copper, when that is within `reach`.
            let off = |q: Point, reach: f64| geo.bbox.inflate(reach.ceil() as Coord).contains(q).then(|| distance(&Geo::capsule(q, q, 0), &geo).0).filter(|d| *d <= reach);
            for k in 0..others {
                let n = &self.nodes[k];
                if n.layer == layer && let Some(d) = off(n.at, n.reach.max(MEET)) {
                    let to = if d <= MEET { &mut self.links } else { &mut self.laps };
                    to.push((m, k, (n.at.distance(at), n.reach * 2.0)));
                }
            }
            let short = size.x.min(size.y) as f64 / 2.0;
            for k in 0..self.paths.len() {
                let p = &self.paths[k];
                if self.nodes[p.ends.0].layer != layer {
                    continue;
                }
                // A track that crosses the pad at a slant can miss it square to its centre.
                let slant = || match p.kind {
                    pcb::Kind::Track { a, b, .. } if Rect::new(*a, *b).intersects(&geo.bbox) => Some(distance(&Geo::capsule(*a, *b, 0), &geo)).filter(|(d, _)| *d <= 0.0).map(|(_, q)| q),
                    _ => None,
                };
                let wide = p.half * 2.0;
                let across = p.beside(at).filter(|q| off(*q, MEET).is_some()).or_else(slant);
                for q in [p.leaves(at, short), across].into_iter().flatten() {
                    let e = self.node(q, layer, 0.0);
                    self.links.push((m, e, (q.distance(at), wide)));
                }
            }
        }
    }

    /// What each node is joined to, and how far away that is. Given the `pieces` found so far,
    /// copper that only overlaps joins two of them too.
    fn joins(&self, by_x: &[usize], pieces: Option<&[usize]>) -> Vec<Vec<(usize, Hop)>> {
        let mut out = vec![vec![]; self.nodes.len()];
        let mut join = |a: usize, b: usize, d: Hop| {
            out[a].push((b, d));
            out[b].push((a, d));
        };
        let joined = |a: usize, b: usize, d: f64, reach: f64| d <= MEET || d <= reach && pieces.is_some_and(|p| p[a] != p[b]);
        for &(a, b, d) in &self.links {
            join(a, b, d);
        }
        for &(a, b, d) in self.laps.iter().filter(|l| pieces.is_some_and(|p| p[l.0] != p[l.1])) {
            join(a, b, d);
        }
        // The nodes from `lo` to `hi` across.
        let within = |lo: f64, hi: f64| {
            let first = by_x.partition_point(|&k| (self.nodes[k].at.x as f64) < lo);
            by_x[first..].iter().copied().take_while(move |&k| self.nodes[k].at.x as f64 <= hi)
        };
        for p in &self.paths {
            let (a, b) = (&self.nodes[p.ends.0], &self.nodes[p.ends.1]);
            let reach = p.half.max(MEET);
            let (lo, hi) = match p.kind {
                pcb::Kind::Arc { arc, .. } => (arc.centre.x - arc.radius, arc.centre.x + arc.radius),
                _ => (a.at.x.min(b.at.x), a.at.x.max(b.at.x)),
            };
            let mut on = vec![(0.0, p.ends.0), (p.len, p.ends.1)];
            for k in within(lo as f64 - reach, hi as f64 + reach).filter(|&k| self.nodes[k].layer == a.layer && k != p.ends.0 && k != p.ends.1) {
                if let Some((t, off)) = p.along(self.nodes[k].at) && joined(p.ends.0, k, off, p.half) {
                    on.push((t, k));
                }
            }
            on.sort_by(|a, b| a.0.total_cmp(&b.0));
            for w in on.windows(2) {
                join(w[0].1, w[1].1, (w[1].0 - w[0].0, p.half * 2.0));
            }
        }
        let widest = self.nodes.iter().map(|n| n.reach).fold(MEET, f64::max);
        for (i, a) in self.nodes.iter().enumerate() {
            for k in within(a.at.x as f64, a.at.x as f64 + widest).filter(|&k| k != i && self.nodes[k].layer == a.layer) {
                let d = a.at.distance(self.nodes[k].at);
                let reach = a.reach.max(self.nodes[k].reach);
                if joined(i, k, d, reach) {
                    join(i, k, (d, reach * 2.0));
                }
            }
        }
        out
    }

    /// The copper that joins every pad by the shortest way: none when it does not join them all,
    /// or there are not two of them.
    fn pad_to_pad(&self) -> Option<Vec<Step>> {
        if self.pads.len() < 2 {
            return None;
        }
        let mut by_x: Vec<usize> = (0..self.nodes.len()).collect();
        by_x.sort_by_key(|&k| self.nodes[k].at.x);
        let joins = self.joins(&by_x, Some(&pieces(&self.joins(&by_x, None))));
        let whole = pieces(&joins);
        if self.pads.iter().any(|&p| whole[p] != whole[self.pads[0]]) {
            return None;
        }
        // Grow from the first pad: each time, add the way to the nearest pad not reached yet.
        let mut left: HashSet<usize> = self.pads[1..].iter().copied().collect();
        let mut tree = vec![self.pads[0]];
        let mut way = vec![];
        while !left.is_empty() {
            let mut best = vec![(f64::INFINITY, usize::MAX, 0.0); self.nodes.len()];
            let mut queue = BinaryHeap::new();
            for &t in &tree {
                best[t].0 = 0.0;
                queue.push(Reverse((0, t)));
            }
            let mut found = None;
            while let Some(Reverse((d, k))) = queue.pop() {
                if d > key(best[k].0) {
                    continue;
                }
                if left.remove(&k) {
                    found = Some(k);
                    break;
                }
                for &(to, (step, width)) in &joins[k] {
                    let far = best[k].0 + step;
                    if far < best[to].0 {
                        best[to] = (far, k, width);
                        queue.push(Reverse((key(far), to)));
                    }
                }
            }
            let mut k = found?;
            while best[k].1 != usize::MAX {
                tree.push(k);
                let (far, from, width) = best[k];
                let layer = Some(self.nodes[k].layer).filter(|l| *l == self.nodes[from].layer);
                way.push(Step { layer, width, len: far - best[from].0 });
                k = from;
            }
        }
        Some(way)
    }

    /// What counts as the net's length: every track and arc while they do not join all its pads.
    fn way(&self) -> Vec<Step> {
        self.pad_to_pad().unwrap_or_else(|| self.paths.iter().map(|p| Step { layer: Some(self.nodes[p.ends.0].layer), width: p.half * 2.0, len: p.len }).collect())
    }
}

/// A length to order by: whole thousandths of a nanometre.
fn key(d: f64) -> u64 {
    (d * 1000.0) as u64
}

/// Which piece each node is in.
fn pieces(joins: &[Vec<(usize, Hop)>]) -> Vec<usize> {
    let mut uf = Uf::new(joins.len());
    for (a, to) in joins.iter().enumerate() {
        for &(b, _) in to {
            uf.union(a, b);
        }
    }
    (0..joins.len()).map(|k| uf.find(k)).collect()
}

/// How deep the middle of each copper layer is in the board.
fn heights(board: &Board, copper: &Copper) -> Vec<f64> {
    let mut out = vec![0.0; copper.count()];
    let mut depth = 0.0;
    for s in &board.stack.layers {
        let thick = s.thickness as f64;
        if matches!(s.kind, pcb::StackKind::Signal | pcb::StackKind::Plane) && let Some(p) = s.layer.and_then(|l| copper.pos(l)) {
            out[p] = depth + thick / 2.0;
        }
        depth += thick;
    }
    out
}

/// The length of `net` as MatchedLengths and Length rules count it: the shortest way along its
/// copper that joins all its pads, from centre to centre, with the height of each via between
/// the layers it is used on. A net whose tracks do not join all its pads yet has no such way: it
/// counts all its tracks and arcs.
pub fn net_length(board: &Board, net: NetId) -> Coord {
    length_of(board, net).round() as Coord
}

pub(crate) fn length_of(board: &Board, net: NetId) -> f64 {
    Net::of(board, net, &Copper::of(board)).way().iter().map(|s| s.len).sum()
}

/// How long a signal takes along a net.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Delay {
    pub ps: f64,
    /// The length it takes that time over (nm): the net's, without the height of its vias.
    pub routed: f64,
}

impl Delay {
    /// How far the signal gets in a picosecond, which turns time the net lacks into length.
    pub fn nm_per_ps(&self) -> f64 {
        if self.ps > 0.0 { self.routed / self.ps } else { 0.0 }
    }
}

/// How long a signal takes along each of `nets`, over the copper [`net_length`] counts, each
/// stretch at the speed of its layer and width. A via adds no time: Altium's delay has only what
/// the user types in for one. The error says what the stack lacks.
pub fn net_delays(board: &Board, nets: impl IntoIterator<Item = NetId>) -> Result<Vec<Delay>, String> {
    let copper = Copper::of(board);
    let mut speeds: HashMap<(Layer, Coord), f64> = HashMap::new();
    let mut delay = |net| {
        let mut out = Delay { ps: 0.0, routed: 0.0 };
        for s in Net::of(board, net, &copper).way().iter().filter(|s| s.len > 0.0) {
            let Some(layer @ Layer::Copper(_)) = s.layer.map(|l| copper.0[l]) else { continue };
            let width = s.width.round() as Coord;
            let ps_per_mm = match speeds.get(&(layer, width)) {
                Some(v) => *v,
                None => *speeds.entry((layer, width)).or_insert(coppercraft_model::impedance::ps_per_mm(&board.stack, layer, width)?),
            };
            out.ps += s.len / 1e6 * ps_per_mm;
            out.routed += s.len;
        }
        Ok(out)
    };
    nets.into_iter().map(&mut delay).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const N: NetId = NetId(0);

    fn board(items: Vec<pcb::Kind>) -> Board {
        let mut b = Board { nets: vec![pcb::Net { name: "A".into() }], ..Default::default() };
        b.items = items.into_iter().enumerate().map(|(i, kind)| Item { id: Id(i as u64 + 1), origin: None, net: Some(N), kind }.into()).collect();
        b
    }

    fn pad(x: f64, y: f64, layer: Layer) -> pcb::Kind {
        pcb::Kind::Pad(Pad { name: "1".into(), at: pt(mm(x), mm(y)), angle: 0.0, layer, shape: PadShape::Round, size: pt(mm(1.0), mm(1.0)), bottom: None, mid: None, expansion: Default::default(), hole: None, net: None })
    }

    fn track(layer: u8, a: (f64, f64), b: (f64, f64)) -> pcb::Kind {
        pcb::Kind::Track { layer: Layer::Copper(layer), a: pt(mm(a.0), mm(a.1)), b: pt(mm(b.0), mm(b.1)), width: mm(0.2) }
    }

    fn length(items: Vec<pcb::Kind>) -> f64 {
        (net_length(&board(items), N) as f64 / 1e3).round() / 1e3
    }

    const TOP: Layer = Layer::Copper(0);

    #[test]
    fn copper_that_is_not_on_the_way_from_pad_to_pad_adds_nothing() {
        let ends = || vec![pad(0.0, 0.0, TOP), pad(10.0, 0.0, TOP)];
        let with = |more: Vec<pcb::Kind>| length(ends().into_iter().chain(more).collect());
        assert_eq!(with(vec![track(0, (0.0, 0.0), (10.0, 0.0))]), 10.0);
        // Drawn twice, and in pieces that overlap.
        assert_eq!(with(vec![track(0, (0.0, 0.0), (10.0, 0.0)), track(0, (0.0, 0.0), (10.0, 0.0))]), 10.0);
        assert_eq!(with(vec![track(0, (0.0, 0.0), (6.0, 0.0)), track(0, (4.0, 0.0), (10.0, 0.0))]), 10.0);
        // A loose end off the middle, and a loop beside the track.
        assert_eq!(with(vec![track(0, (0.0, 0.0), (10.0, 0.0)), track(0, (5.0, 0.0), (5.0, 3.0))]), 10.0);
        assert_eq!(with(vec![track(0, (0.0, 0.0), (10.0, 0.0)), track(0, (3.0, 0.0), (3.0, 2.0)), track(0, (3.0, 2.0), (7.0, 2.0)), track(0, (7.0, 2.0), (7.0, 0.0))]), 10.0);
        // Tracks that stop inside the pads count on to the centres.
        assert_eq!(with(vec![track(0, (0.4, 0.0), (9.7, 0.0))]), 10.0);
        // A third pad on a branch: the branch is on the way to it.
        assert_eq!(with(vec![track(0, (0.0, 0.0), (10.0, 0.0)), track(0, (5.0, 0.0), (5.0, 3.0)), pad(5.0, 3.0, TOP)]), 13.0);
    }

    /// A rectangular pad, `w` by `h`, turned by `angle`.
    fn bar(x: f64, y: f64, w: f64, h: f64, angle: f64) -> pcb::Kind {
        let pcb::Kind::Pad(p) = pad(x, y, TOP) else { unreachable!() };
        pcb::Kind::Pad(Pad { shape: PadShape::Rect, size: pt(mm(w), mm(h)), angle, ..p })
    }

    #[test]
    fn a_pad_takes_in_only_what_ends_on_its_copper() {
        // A track that comes back past a long pad, 2 mm to its side.
        let back = || vec![pad(10.0, 2.8, TOP), track(0, (0.0, 0.0), (5.0, 0.0)), track(0, (5.0, 0.0), (5.0, 2.0)), track(0, (5.0, 2.0), (0.0, 2.0)), track(0, (0.0, 2.0), (0.0, 2.8)), track(0, (0.0, 2.8), (10.0, 2.8))];
        for long in [bar(0.0, 0.0, 6.0, 0.5, 0.0), bar(0.0, 0.0, 0.5, 6.0, 90.0)] {
            assert_eq!(length(back().into_iter().chain([long]).collect()), 22.8);
        }
        // The same pad across the way back takes it in.
        assert_eq!(length(back().into_iter().chain([bar(0.0, 0.0, 6.0, 0.5, 90.0)]).collect()), 12.8);
        // Copper that overlaps the pad without ending on it still joins: past its end, or across it.
        let to = |a, b| length(vec![bar(0.0, 0.0, 0.5, 6.0, 0.0), pad(10.0, 0.0, TOP), track(0, a, b), track(0, b, (10.0, 0.0))]);
        assert_eq!(to((0.3, 0.0), (5.0, 0.0)), 10.0);
        assert_eq!(length(vec![bar(0.0, 0.0, 0.5, 6.0, 0.0), pad(10.0, 2.0, TOP), track(0, (-3.0, 2.0), (10.0, 2.0))]), 12.0);
    }

    #[test]
    fn corners_are_not_cut_and_arcs_count_their_whole_length() {
        let wide = |a: (f64, f64), b: (f64, f64)| match track(0, a, b) {
            pcb::Kind::Track { layer, a, b, .. } => pcb::Kind::Track { layer, a, b, width: mm(1.0) },
            k => k,
        };
        // A step shorter than the track is wide.
        assert_eq!(length(vec![pad(0.0, 0.0, TOP), pad(10.0, 0.3, TOP), wide((0.0, 0.0), (5.0, 0.0)), wide((5.0, 0.0), (5.0, 0.3)), wide((5.0, 0.3), (10.0, 0.3))]), 10.3);
        let arc = pcb::Kind::Arc { layer: TOP, arc: coppercraft_geom::Arc { centre: pt(mm(5.0), 0), radius: mm(5.0), start: 0.0, sweep: 180.0 }, width: mm(0.2) };
        assert_eq!(length(vec![pad(0.0, 0.0, TOP), pad(10.0, 0.0, TOP), arc]), 15.708);
    }

    /// Two copper layers of 35 um with 1.5 mm between them.
    fn two_layers() -> pcb::LayerStack {
        let sl = |layer, kind, thickness| pcb::StackLayer { layer, name: String::new(), kind, thickness, material: String::new(), dielectric_constant: None, ply: None, altium: None };
        pcb::LayerStack { layers: vec![sl(Some(TOP), pcb::StackKind::Signal, 35_000), sl(None, pcb::StackKind::Dielectric, mm(1.5)), sl(Some(Layer::Copper(1)), pcb::StackKind::Signal, 35_000)] }
    }

    #[test]
    fn a_via_adds_the_height_between_the_layers_it_is_used_on() {
        let via = |x: f64| pcb::Kind::Via(Via { at: pt(mm(x), 0), diameter: mm(0.6), hole: mm(0.3), from: TOP, to: Layer::Copper(1), mask: Default::default() });
        let mut b = board(vec![pad(0.0, 0.0, TOP), pad(10.0, 0.0, Layer::Copper(1)), track(0, (0.0, 0.0), (4.0, 0.0)), via(4.0), track(1, (4.0, 0.0), (10.0, 0.0))]);
        b.stack = two_layers();
        // From the middle of one copper layer to the middle of the other.
        assert_eq!(net_length(&b, N), mm(11.535));
        // Passing a via without changing layer adds nothing.
        let mut b = board(vec![pad(0.0, 0.0, TOP), pad(10.0, 0.0, TOP), track(0, (0.0, 0.0), (10.0, 0.0)), via(4.0)]);
        b.stack = two_layers();
        assert_eq!(net_length(&b, N), mm(10.0));
    }

    #[test]
    fn a_net_not_routed_right_through_counts_all_its_tracks() {
        assert_eq!(length(vec![track(0, (0.0, 0.0), (4.0, 0.0)), track(0, (6.0, 0.0), (10.0, 0.0))]), 8.0);
        assert_eq!(length(vec![pad(0.0, 0.0, TOP), pad(10.0, 0.0, TOP), track(0, (0.0, 0.0), (4.0, 0.0)), track(0, (6.0, 0.0), (10.0, 0.0))]), 8.0);
    }

    #[test]
    fn a_delay_follows_the_same_copper_without_the_height_of_vias() {
        let mut stack = two_layers();
        stack.layers[1].dielectric_constant = Some(4.2);
        let of = |items| {
            let b = Board { stack: stack.clone(), ..board(items) };
            (length_of(&b, N), net_delays(&b, [N]).unwrap()[0])
        };
        let (len, plain) = of(vec![pad(0.0, 0.0, TOP), pad(10.0, 0.0, TOP), track(0, (0.0, 0.0), (10.0, 0.0))]);
        assert!(len == plain.routed && plain.ps > 50.0 && plain.ps < 65.0, "{plain:?}");
        // A loose end, a track drawn twice and ones that stop short of the middle of the pads.
        let (_, messy) = of(vec![pad(0.0, 0.0, TOP), pad(10.0, 0.0, TOP), track(0, (0.3, 0.0), (9.7, 0.0)), track(0, (0.3, 0.0), (9.7, 0.0)), track(0, (5.0, 0.0), (5.0, 3.0))]);
        assert!((messy.ps - plain.ps).abs() < 1e-6, "{messy:?} {plain:?}");
        // Half of it on the other side: the length has the via's height, the delay does not.
        let via = pcb::Kind::Via(Via { at: pt(mm(5.0), 0), diameter: mm(0.6), hole: mm(0.3), from: TOP, to: Layer::Copper(1), mask: Default::default() });
        let (len, down) = of(vec![pad(0.0, 0.0, TOP), pad(10.0, 0.0, Layer::Copper(1)), track(0, (0.0, 0.0), (5.0, 0.0)), via, track(1, (5.0, 0.0), (10.0, 0.0))]);
        assert!((len - down.routed - 1_535_000.0).abs() < 1.0 && (down.ps - plain.ps).abs() < 1e-3, "{len} {down:?}");
    }
}
