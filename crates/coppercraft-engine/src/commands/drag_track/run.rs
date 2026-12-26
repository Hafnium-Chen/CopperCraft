//! The run of a net along one straight line, with the length matching bumps on it.

use coppercraft_model::{geom::Point, pcb};

use super::super::drag::{Port, TOUCH, nearest_on, on_arc, on_segment, wiring};
use super::{Line, Plan};

/// Joined tracks and arcs along one line, in order. A bump leaves the line and comes back to it
/// farther on; a pad, a via, a branch or a turn for good ends the run.
pub(in crate::commands) struct Run {
    pub(super) items: Vec<usize>,
    pub(super) ends: [Point; 2],
    /// The straight tracks on the line, each from its end nearer `ends[0]`.
    pub(super) legs: Vec<(usize, Line)>,
    /// Where the bumps leave the line and come back to it.
    pub(super) bumps: Vec<Line>,
}

/// The wiring a run is looked for in.
pub(super) struct Net<'a> {
    b: &'a pcb::Board,
    wiring: Vec<usize>,
    lands: Vec<&'a Port>,
    layer: pcb::Layer,
}

fn near(p: Point, q: Point) -> bool {
    (p.x - q.x).abs() <= TOUCH && (p.y - q.y).abs() <= TOUCH
}

/// How far `p` is along `dir`, for comparing.
fn along(p: Point, dir: Point) -> f64 {
    p.dot(dir) as f64 / dir.length()
}

impl<'a> Net<'a> {
    pub(super) fn of(b: &'a pcb::Board, lands: &'a [Port], layer: pcb::Layer, net: Option<pcb::NetId>) -> Net<'a> {
        Net { b, wiring: wiring(b, layer, net), lands: lands.iter().filter(|p| p.reaches(layer, net)).collect(), layer }
    }

    fn ends(&self, j: usize) -> Option<Line> {
        match &self.b.items[j].kind {
            pcb::Kind::Track { a, b, .. } => Some((*a, *b)),
            pcb::Kind::Arc { arc, .. } => Some((arc.start_point(), arc.end_point())),
            _ => None,
        }
    }

    /// Whether `q` lies on the track or arc `j`.
    fn on(&self, j: usize, q: Point) -> bool {
        match &self.b.items[j].kind {
            pcb::Kind::Track { a, b, .. } => on_segment(q, (*a, *b)),
            pcb::Kind::Arc { arc, .. } => on_arc(arc, q),
            _ => false,
        }
    }

    /// The one piece that carries on from the end `q` of `j`, with its near and far ends; None at
    /// a pad, a via, a branch or a loose end.
    fn next(&self, j: usize, q: Point) -> Option<(usize, Point, Point)> {
        if self.lands.iter().any(|p| p.holds(self.layer, None, q)) {
            return None;
        }
        let mut found = None;
        for &o in self.wiring.iter().filter(|o| **o != j) {
            let (a, b) = self.ends(o)?;
            let here = match (near(a, q), near(b, q)) {
                (true, false) => (o, a, b),
                (false, true) => (o, b, a),
                (true, true) => return None,
                (false, false) if self.on(o, q) => return None,
                _ => continue,
            };
            if found.replace(here).is_some() {
                return None;
            }
        }
        found
    }

    /// Whether anything is joined to the piece `j` of a bump between its ends.
    fn teed(&self, j: usize) -> bool {
        let Some((a, b)) = self.ends(j) else { return true };
        let mid = |q: Point| !near(q, a) && !near(q, b);
        let track = matches!(self.b.items[j].kind, pcb::Kind::Track { .. });
        self.wiring.iter().filter(|o| **o != j).filter_map(|&o| self.ends(o)).flat_map(|l| [l.0, l.1]).any(|q| mid(q) && self.on(j, q))
            || self.lands.iter().any(|p| {
                let q = if track { nearest_on(&[a, b], p.at) } else { p.at };
                mid(q) && self.on(j, q) && p.holds(self.layer, None, q)
            })
    }

    /// The run through the track `i`.
    pub(super) fn run(&self, i: usize) -> Option<Run> {
        let line = self.ends(i)?;
        let mut run = Run { items: vec![i], ends: line.into(), legs: vec![(i, line)], bumps: vec![] };
        for _ in 0..2 {
            // Grow at the far end, then turn round for the other one.
            self.grow(line, &mut run);
            run.turn();
        }
        Some(run)
    }

    /// Carry `run` on past `ends[1]`, along the line `from`.
    fn grow(&self, from: Line, run: &mut Run) {
        let dir = if (from.1 - from.0).dot(run.ends[1] - run.ends[0]) > 0 { from.1 - from.0 } else { from.0 - from.1 };
        // Rounding of the first track's ends tells more the farther off.
        let on = |q: Point| ((q - from.0).cross(dir) as f64 / dir.length()).abs() <= TOUCH as f64 * (1.0 + from.0.distance(q) / dir.length());
        let (mut last, mut foot) = (run.items[run.items.len() - 1], run.ends[1]);
        loop {
            let (mut away, mut q) = (vec![], foot);
            // Off the line and back to it, or just one straight track along it.
            let back = loop {
                let Some((j, a, b)) = self.next(last, q).filter(|n| !run.items.contains(&n.0) && !away.contains(&n.0)) else { break None };
                let straight = away.is_empty() && matches!(self.b.items[j].kind, pcb::Kind::Track { .. }) && on(b);
                if !straight && self.teed(j) {
                    break None;
                }
                (last, q) = (j, b);
                away.push(j);
                if on(b) {
                    break (along(b - foot, dir) > TOUCH as f64).then_some((straight, a));
                }
            };
            let Some((straight, a)) = back else { break };
            if straight { run.legs.push((last, (a, q))) } else { run.bumps.push((foot, q)) }
            run.items.extend(away);
            foot = q;
        }
        // What is joined to the end of an arc may be a rounding off it.
        let end = run.items[run.items.len() - 1];
        run.ends[1] = self.next(end, foot).map_or(foot, |n| n.1);
    }

    /// Whether the straight tracks of `run` are the tops of bumps: a run along the line between
    /// two of them goes on past both.
    pub(super) fn tops(&self, run: &Run) -> bool {
        let dir = run.ends[1] - run.ends[0];
        let level = |j: usize| matches!(self.b.items[j].kind, pcb::Kind::Track { a, b, .. } if a != b && (b - a).cross(dir).abs() as f64 <= 0.02 * (b - a).length() * dir.length());
        let between = run.items.iter().filter(|&&j| level(j) && !run.legs.iter().any(|l| l.0 == j));
        between.filter_map(|&j| self.run(j)).any(|r| r.items.len() > run.items.len() && run.items.iter().all(|j| r.items.contains(j)))
    }
}

impl Run {
    fn turn(&mut self) {
        self.items.reverse();
        self.ends.reverse();
        self.legs.reverse();
        self.bumps.reverse();
        for l in self.legs.iter_mut().map(|l| &mut l.1).chain(&mut self.bumps) {
            *l = (l.1, l.0);
        }
    }

    /// Whether `q` lies on one of the straight tracks.
    pub(super) fn holds(&self, q: Point) -> bool {
        self.legs.iter().any(|l| on_segment(q, l.1))
    }

    /// Whether `q`, on the line, is where a bump goes round.
    pub(super) fn open(&self, q: Point) -> bool {
        self.bumps.iter().any(|l| on_segment(q, *l))
    }

    /// Fit the run, moved by `off`, between the ends of `plan`: only the straight tracks before the
    /// first bump and after the last one change. False when an end would run into a bump.
    pub(super) fn fit(&self, off: Point, plan: &mut Plan) -> bool {
        plan.slid = self.items.clone();
        plan.off = off;
        for k in [0, 1] {
            let way = |l: Line| if k == 0 { l } else { (l.1, l.0) };
            let to = plan.ends[k];
            let ahead = way((self.ends[0], self.ends[1]));
            let left = |q: Point| along(q + off - to, ahead.1 - ahead.0);
            let bump = if k == 0 { self.bumps.first() } else { self.bumps.last() }.map(|l| way(*l).0);
            let mut legs: Vec<_> = self.legs.iter().map(|l| (l.0, way(l.1))).collect();
            if k == 1 {
                legs.reverse();
            }
            let before = |q: Point| bump.is_none_or(|f| along(q - f, ahead.1 - ahead.0) <= TOUCH as f64);
            let mut kept = false;
            for (j, (outer, inner)) in legs.into_iter().take_while(|l| before(l.1.1)) {
                if left(inner) > TOUCH as f64 {
                    plan.trim.push((j, outer + off, to));
                    kept = true;
                    break;
                }
                plan.gone.push(j);
            }
            if kept {
                continue;
            }
            // No straight track is left there: the bump starts at the corner.
            let Some(foot) = bump else { return false };
            if left(foot) < -TOUCH as f64 {
                return false;
            }
            if left(foot) > TOUCH as f64 {
                plan.add.push((to, foot + off));
            } else {
                plan.rejoin(to, foot + off);
                plan.ends[k] = foot + off;
            }
        }
        true
    }

    /// The copper of the run as lines; with a plan, as it will be.
    pub(super) fn lines(&self, b: &pcb::Board, plan: Option<&Plan>) -> Vec<Line> {
        let off = plan.map_or(Point::ZERO, |p| p.off);
        let mut out = vec![];
        for &j in self.items.iter().filter(|j| !plan.is_some_and(|p| p.gone.contains(j))) {
            match &b.items[j].kind {
                pcb::Kind::Track { a, b, .. } => {
                    let end = |q: Point| plan.and_then(|p| p.trim.iter().find(|t| t.0 == j && t.1 == q + off)).map_or(q + off, |t| t.2);
                    out.push((end(*a), end(*b)));
                }
                pcb::Kind::Arc { arc, .. } => out.extend(arc.flatten(1_000).windows(2).map(|w| (w[0] + off, w[1] + off))),
                _ => {}
            }
        }
        out
    }
}
