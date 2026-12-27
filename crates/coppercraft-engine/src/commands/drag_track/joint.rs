//! Which stretch of a differential pair moves when it has length matching bumps. A bump is a detour
//! of one half while the other runs straight on beside it; where both leave the line it is a turn,
//! and the stretch ends there. A via, a pad or a branch in one half ends the stretch of both.

use coppercraft_model::geom::Point;
use coppercraft_model::pcb;

use super::super::drag::{Port, TOUCH};
use super::Line;
use super::pair::{LEVEL, beside};
use super::run::{Chain, Cut, Net, Run, Span, along};

/// Both halves of the stretch, the same way whichever was picked, and the tracks to cut for it.
pub(in crate::commands) struct Whole {
    pub(super) runs: [Run; 2],
    pub(super) cuts: Vec<Cut>,
}

impl Whole {
    pub(super) fn items(&self) -> Vec<usize> {
        self.runs.iter().flat_map(|r| &r.items).copied().collect()
    }

    pub(in crate::commands) fn bumps(&self) -> usize {
        self.runs.iter().map(|r| r.bumps.len()).sum()
    }
}

/// What moves, or why nothing can, and all the items along that line.
pub(super) type Joint = (Result<Whole, String>, Vec<usize>);

type Stretch = ([Run; 2], Vec<Cut>);

/// One way out from the middle of the stretch: `sign` turns places along the line into distances
/// that grow on the way.
struct Way {
    /// How far each half goes on in one piece, and whether it stops short there for a turn.
    ends: [(f64, bool); 2],
    /// The feet of each half's detours, nearest first.
    bumps: [Vec<(f64, f64)>; 2],
    /// Whether a pad, via or branch is what ends each half.
    fixed: [bool; 2],
}

const EPS: f64 = TOUCH as f64;

impl Way {
    /// Stop each half where it takes a real turn. `pitch` is the distance between the halves: at a
    /// corner the inner one ends that much sooner at most.
    fn turns(&mut self, pitch: f64) {
        // The first place where both leave the line at once.
        let [a, b] = &self.bumps;
        let both = a.iter().find_map(|x| b.iter().find(|y| x.0 < y.1 - EPS && y.0 < x.1 - EPS).map(|y| [x.0, y.0]));
        if let Some(at) = both {
            self.ends = at.map(|t| (t, true));
        }
        // A detour where the other half is no more: past its end, or round it.
        loop {
            let first = [0, 1].into_iter().find_map(|h| {
                let (end, turned) = self.ends[1 - h];
                let room = if self.fixed[1 - h] && !turned { None } else { Some(end + if turned { 0.0 } else { pitch } + EPS) };
                let off = |x: &&(f64, f64)| x.0 < self.ends[h].0 - EPS && room.map_or(x.0 >= end - EPS, |r| x.1 > r);
                self.bumps[h].iter().find(off).map(|x| (h, x.0))
            });
            let Some((h, at)) = first else { return };
            self.ends[h] = (at, true);
        }
    }
}

/// The stretch round the track `i`, a half of the pair on `nets` (its own net first), and all the
/// items of both halves along that line. None when no bump is on it or `i` is part of one. The
/// halves are at most `most` apart.
pub(super) fn joint(b: &pcb::Board, lands: &[Port], i: usize, nets: [pcb::NetId; 2], most: f64) -> Option<Joint> {
    let pcb::Kind::Track { layer, .. } = b.items[i].kind else { return None };
    let (here, at) = Net::of(b, lands, layer, Some(nets[0])).chain(i)?;
    let mine = here.lay(at);
    // The picked track first.
    let own = here.line(at);
    let legs = |spans: &[Span], own: Line| -> Vec<Line> { std::iter::once(own).chain(spans.iter().filter(|s| !s.bump).map(|s| (s.from, s.to)).filter(|l| *l != own)).collect() };
    let on = legs(&mine, own);
    let found: Vec<_> = beside(b, i, &on, nets[1]).collect();
    let gap = found.iter().map(|f| f.1).min_by(f64::total_cmp).filter(|g| *g <= most)?;
    let j = found.iter().filter(|f| f.1 <= gap + LEVEL).max_by(|x, y| x.2.total_cmp(&y.2))?.0;
    let (mut there, mut to) = Net::of(b, lands, layer, Some(nets[1])).chain(j)?;
    let dir = own.1 - own.0;
    if (there.line(to).1 - there.line(to).0).dot(dir) < 0 {
        there.turn(&mut to);
    }
    let theirs = there.lay(to);
    if mine.iter().chain(&theirs).all(|s| !s.bump) {
        return None;
    }
    let pitch = ((there.line(to).0 - own.0).cross(dir) as f64 / dir.length()).abs();

    // Where on the picked track to start from: the middle of its longest part between two places
    // where either half is held.
    let (halves, place) = ([(&here, &mine), (&there, &theirs)], |q: Point| along(q - own.0, dir));
    let all: Vec<Point> = halves.iter().flat_map(|(c, s)| c.held(s)).collect();
    let (from, till) = (place(theirs.first()?.from).max(0.0), place(theirs.last()?.to).min(place(own.1)));
    let mut stops: Vec<f64> = all.iter().map(|q| place(*q)).filter(|t| *t > from && *t < till).chain([from, till]).collect();
    stops.sort_by(f64::total_cmp);
    let part = stops.windows(2).max_by(|x, y| (x[1] - x[0]).total_cmp(&(y[1] - y[0])))?;
    let middle = f64::midpoint(part[0], part[1]);
    if till - from <= EPS {
        return None;
    }

    // Out from there both ways: first the turns, then what holds either half.
    let mut lims = [[0.0; 2]; 2];
    let mut cuts: [[Option<Point>; 2]; 2] = [[None; 2]; 2];
    for (k, sign) in [(0, -1.0), (1, 1.0)] {
        let out = |q: Point| sign * place(q);
        let feet = |s: &Span| if k == 0 { (out(s.to), out(s.from)) } else { (out(s.from), out(s.to)) };
        let bumps = halves.map(|(_, spans)| {
            let mut all: Vec<(f64, f64)> = spans.iter().filter(|s| s.bump).map(feet).filter(|f| f.1 > sign * middle).collect();
            all.sort_by(|x, y| x.0.total_cmp(&y.0));
            all
        });
        let ends = halves.map(|(_, spans)| if k == 0 { out(spans[0].from) } else { out(spans[spans.len() - 1].to) });
        let fixed = [0, 1].map(|h| halves[h].0.held(halves[h].1).any(|q| (out(q) - ends[h]).abs() <= EPS));
        let mut way = Way { ends: ends.map(|t| (t, false)), bumps, fixed };
        way.turns(pitch);
        for h in [0, 1] {
            lims[h][k] = sign * way.ends[h].0;
        }
        let held = [0, 1].map(|h| halves[h].0.held(halves[h].1).filter(|q| out(*q) > sign * middle && out(*q) <= way.ends[h].0 + EPS).collect::<Vec<_>>());
        let first = held.iter().flatten().min_by(|p, q| out(**p).total_cmp(&out(**q))).copied();
        for h in [0, 1] {
            cuts[h][k] = first.filter(|q| way.ends[h].0 > out(*q) + EPS);
        }
    }
    let [mine, theirs] = [(mine, lims[0]), (theirs, lims[1])].map(|(spans, [lo, hi])| spans.into_iter().filter(|s| place(s.from) >= lo - EPS && place(s.to) <= hi + EPS).collect::<Vec<_>>());
    if mine.iter().chain(&theirs).all(|s| !s.bump) || here.tops(&mine) || there.tops(&theirs) {
        return None;
    }
    // On the top of a bump: its foot is nearer to the other half.
    if beside(b, j, &legs(&theirs, there.line(to)), nets[0]).any(|f| f.1 < gap - LEVEL) {
        return None;
    }
    let items = here.items(&mine).chain(there.items(&theirs)).collect();
    let runs = stretch([(&here, &mine, cuts[0]), (&there, &theirs, cuts[1])], place)?;
    // The same way and order whichever half was picked.
    Some((runs.map(|(mut runs, cuts)| {
        if (dir.x, dir.y) < (0, 0) {
            runs.iter_mut().for_each(Run::turn);
        }
        if nets[0] > nets[1] {
            runs.reverse();
        }
        Whole { runs, cuts }
    }), items))
}

/// A half: its chain, the part of it on the line, and where that is to be cut.
type Side<'a> = (&'a Chain<'a>, &'a [Span], [Option<Point>; 2]);

/// The runs of the two halves between their cuts, or why the stretch cannot move: that would pull
/// at a bump.
fn stretch(halves: [Side; 2], place: impl Fn(Point) -> f64) -> Option<Result<Stretch, String>> {
    let (mut runs, mut all) = (vec![], vec![]);
    for (chain, spans, cuts) in halves {
        let [lo, hi] = [(cuts[0], f64::NEG_INFINITY), (cuts[1], f64::INFINITY)].map(|(c, none)| c.map_or(none, &place));
        let moves = |s: &&Span| s.bump && place(s.to) > lo + EPS && place(s.from) < hi - EPS;
        if spans.iter().filter(moves).any(|s| place(s.from) < lo - EPS || place(s.to) > hi + EPS || chain.tied(s)) {
            return Some(Err("a via, pad or branch sits at a length matching bump, and the pair cannot move there without pulling the bump out of shape: move the via or the bump first, or pass pair: false to drag one half alone".into()));
        }
        let (run, cut) = chain.run(spans, cuts)?;
        runs.push(run);
        all.extend(cut);
    }
    Some(Ok((<[Run; 2]>::try_from(runs).ok()?, all)))
}
