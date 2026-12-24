//! What a hole with no copper of its own does to the copper of its pad's net: Altium lets that
//! copper come up to the hole, and an area run over it, but the drill must not open the net.

use super::*;

/// How fine the copper in a hole is looked at (nm).
const STEP: f64 = 20_000.0;

/// Points in a hole: `n` round it on each of `rings` rings from its middle line out to its edge,
/// and the points of the middle line itself (one, unless the hole is a slot).
struct Points {
    middle: Vec<Point>,
    /// Ring by ring, the edge last.
    round: Vec<Point>,
    /// The point of the middle line that each direction starts from.
    from: Vec<usize>,
    rings: usize,
}

impl Points {
    fn of(hole: &Geo) -> Option<Points> {
        let &(a, b) = hole.segs.first()?;
        // Copper drawn along the edge is not in the hole.
        let r = hole.r - SLACK;
        let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
        let (length, along) = (dx.hypot(dy), dy.atan2(dx));
        let turns = (std::f64::consts::PI * r / STEP).ceil().max(8.0) as usize;
        let steps = (length / STEP).ceil() as usize;
        let part = |i: usize, d: f64| (d * i as f64 / steps.max(1) as f64).round() as Coord;
        let middle: Vec<Point> = (0..=steps).map(|i| pt(a.x + part(i, dx), a.y + part(i, dy))).collect();
        // Round the end at `a`, along one side, round the end at `b` and back along the other.
        let side = along - std::f64::consts::FRAC_PI_2;
        let mut out: Vec<(usize, f64)> = vec![];
        for (end, start) in [(0, along + std::f64::consts::FRAC_PI_2), (steps, side)] {
            out.extend((0..=turns).map(|i| (end, start + std::f64::consts::PI * i as f64 / turns as f64)));
            let between = 1..steps;
            let last = out[out.len() - 1].1;
            if end == 0 { out.extend(between.map(|i| (i, last))) } else { out.extend(between.rev().map(|i| (i, last))) }
        }
        let rings = (r / STEP).ceil().max(1.0) as usize;
        let at = |&(m, t): &(usize, f64), ring: usize| {
            let far = r * ring as f64 / rings as f64;
            pt(middle[m].x + (far * t.cos()).round() as Coord, middle[m].y + (far * t.sin()).round() as Coord)
        };
        let round = (1..=rings).flat_map(|ring| out.iter().map(move |o| (o, ring))).map(|(o, ring)| at(o, ring)).collect();
        Some(Points { from: out.iter().map(|o| o.0).collect(), round, middle, rings })
    }

    /// Which of `copper` is parted: the drill takes away the only place where two pieces of it
    /// that reach out of the hole meet. Pieces that meet beside the hole too, or never met in
    /// it, are not.
    fn parted(&self, copper: &[&Geo]) -> Vec<bool> {
        let on = |p: Point| copper.iter().any(|c| c.contains(p));
        let (n, inner) = (self.from.len(), self.round.len() - self.from.len());
        let edge: Vec<bool> = self.round[inner..].iter().map(|&p| on(p)).collect();
        let mut out = vec![false; copper.len()];
        // Where each stretch of the edge with copper on it ends.
        let ends: Vec<usize> = (0..n).filter(|&i| edge[i] && !edge[(i + 1) % n]).collect();
        if ends.len() < 2 {
            return out;
        }
        // The copper in the hole, joined point to point; the middle line comes after the rings.
        let all: Vec<bool> = self.round[..inner].iter().map(|&p| on(p)).chain(edge).chain(self.middle.iter().map(|&p| on(p))).collect();
        let mut uf = Uf::new(all.len());
        let mut join = |a: usize, b: usize| if all[a] && all[b] { uf.union(a, b) };
        for ring in 0..self.rings {
            for i in 0..n {
                let here = ring * n + i;
                join(here, ring * n + (i + 1) % n);
                join(here, if ring == 0 { self.round.len() + self.from[i] } else { here - n });
            }
        }
        for i in 1..self.middle.len() {
            join(self.round.len() + i - 1, self.round.len() + i);
        }
        let mut met: HashMap<usize, usize> = HashMap::new();
        for i in ends {
            *met.entry(uf.find(inner + i)).or_default() += 1;
        }
        for (i, p) in self.round.iter().chain(&self.middle).enumerate() {
            if all[i] && met.get(&uf.find(i)).is_some_and(|&n| n > 1) {
                copper.iter().zip(&mut out).for_each(|(c, cut)| *cut |= c.contains(*p));
            }
        }
        out
    }
}

/// Whether the drill leaves too little of a piece of copper: nothing outside the hole, or a pad
/// or via whose middle is in it.
fn gone(hole: &Geo, copper: &Geo, kind: ObjectKind) -> bool {
    let Some(&(a, b)) = hole.segs.first() else { return false };
    let deep = |p: Point| coppercraft_geom::distance_to_segment(p, a, b);
    let middle = pt((copper.core.min.x + copper.core.max.x) / 2, (copper.core.min.y + copper.core.max.y) / 2);
    matches!(kind, ObjectKind::Pad | ObjectKind::Via) && deep(middle) + SLACK < hole.r || copper.segs.iter().all(|s| deep(s.0).max(deep(s.1)) + copper.r <= hole.r + SLACK)
}

impl Ctx<'_> {
    /// The bare holes among the objects `on` a layer with the copper of their own net that they
    /// open: a track that runs into one, copper that is parted there, and copper with too little
    /// left. Pairs of objects, the lower index first.
    pub(super) fn opened(&self, on: &[usize]) -> HashSet<(usize, usize)> {
        let mut out = HashSet::new();
        for &h in on {
            let hole = &self.objs[h];
            let net = &self.infos[hole.info].net;
            if hole.net.is_some() || net.is_none() {
                continue;
            }
            // Every piece at the hole, with whether it goes in rather than round it or up to it.
            let near = on.iter().map(|&i| (i, &self.objs[i])).filter(|(_, o)| o.net.is_some() && o.owner != hole.owner && o.geo.bbox.intersects(&hole.geo.bbox) && self.infos[o.info].net == *net);
            let near: Vec<(usize, &Geo, bool)> = near.filter_map(|(i, o)| Some((i, &o.geo, distance_within(&o.geo, &hole.geo, TOUCH)?.0 + SLACK < 0.0))).collect();
            if !near.iter().any(|n| n.2) {
                continue;
            }
            let kind = |i: usize| self.infos[self.objs[i].info].kind;
            // A track in the hole is cut, so it holds nothing together.
            let (tracks, areas): (Vec<_>, Vec<_>) = near.into_iter().partition(|n| matches!(kind(n.0), ObjectKind::Track | ObjectKind::Arc));
            let shapes: Vec<&Geo> = areas.iter().map(|n| n.1).collect();
            let parted = Points::of(&hole.geo).map_or(vec![], |p| p.parted(&shapes));
            let areas = areas.iter().zip(parted).filter(|(n, parted)| n.2 && (*parted || gone(&hole.geo, n.1, kind(n.0)))).map(|(n, _)| n.0);
            out.extend(tracks.iter().filter(|n| n.2).map(|n| n.0).chain(areas).map(|i| (i.min(h), i.max(h))));
        }
        out
    }
}
