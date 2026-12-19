//! Push and shove: the head walks around what cannot move (pads, footprint copper, arcs, the
//! board edge, anything that failed to move), and other nets' free tracks and vias in its way are
//! rerouted around it with their ends kept, in 45 degree segments.

use crate::index::{Field, Key, Mov, Ob, Wall};
use crate::search::{self, Found};
use crate::{Corner, Head, InteractiveRoute, Moved};
use cf_drc::world::Shape;
use cf_geom::{Coord, Point, pt};
use cf_model::pcb;
use std::collections::{BTreeMap, HashSet};

/// How many times a failed push turns into a fixed obstacle before giving up on shoving.
const ATTEMPTS: usize = 6;
/// How deep a push may chain into further pushes.
const DEPTH: usize = 3;

fn length(p: &[Point]) -> f64 {
    p.windows(2).map(|w| w[0].distance(w[1])).sum()
}

impl InteractiveRoute {
    pub(crate) fn plan_shove(&self, p: Point) -> Head {
        let corner = self.opts.corner;
        let walls = self.walls_of(&self.moved);
        let moved = self.all_moved();
        let mut stuck: HashSet<usize> = HashSet::new();
        for _ in 0..ATTEMPTS {
            let skip = |o: &Ob| o.src.is_some_and(|s| moved.contains(&s) || (o.movable.is_some() && !stuck.contains(&s)));
            let f = Field::new(&self.ix, self.layer, self.width, &self.infos[self.layer], self.net, &skip, &walls);
            let mut found = search::walkaround(&f, self.anchor, p, corner);
            found.path = search::gloss(&f, &found.path, corner);
            // Movable copper the head runs over.
            let see = |o: &Ob| o.src.is_some_and(|s| moved.contains(&s));
            let f2 = Field::new(&self.ix, self.layer, self.width, &self.infos[self.layer], self.net, &see, &walls);
            let mut victims: Vec<usize> = vec![];
            for w in found.path.windows(2) {
                for k in f2.hits(w[0], w[1]) {
                    if let Key::Ob(i) = k
                        && let Some(s) = self.ix.obs[i].src
                        && self.ix.obs[i].movable.is_some()
                        && !victims.contains(&s)
                    {
                        victims.push(s);
                    }
                }
            }
            if victims.is_empty() {
                return self.head_from(&f, found, BTreeMap::new());
            }
            let mut own = self.own_walls(&found.path);
            own.extend(walls.iter().cloned());
            let mut done = BTreeMap::new();
            match self.shove(&mut own, &victims, &mut done, &stuck, DEPTH) {
                Ok(()) => return self.head_from(&f, found, done),
                Err(it) => {
                    stuck.insert(it);
                }
            }
        }
        // Too crowded to push: walk around everything.
        let skip = |o: &Ob| o.src.is_some_and(|s| moved.contains(&s));
        let f = Field::new(&self.ix, self.layer, self.width, &self.infos[self.layer], self.net, &skip, &walls);
        let mut found = search::walkaround(&f, self.anchor, p, corner);
        found.path = search::gloss(&f, &found.path, corner);
        self.head_from(&f, found, BTreeMap::new())
    }

    /// Push each victim clear of `walls`; on failure returns the item that would not move.
    fn shove(&self, walls: &mut Vec<Wall>, victims: &[usize], done: &mut BTreeMap<usize, Moved>, stuck: &HashSet<usize>, depth: usize) -> Result<(), usize> {
        for &it in victims {
            if done.contains_key(&it) {
                continue;
            }
            if stuck.contains(&it) {
                return Err(it);
            }
            let item = &self.board.items[it];
            let next = match &item.kind {
                pcb::Kind::Track { layer, a, b, width } => self.shove_track(walls, it, *layer, *a, *b, *width, done, stuck)?,
                pcb::Kind::Via(v) => self.shove_via(walls, it, v, done, stuck)?,
                _ => return Err(it),
            };
            if !next.is_empty() {
                if depth == 0 {
                    return Err(next[0]);
                }
                self.shove(walls, &next, done, stuck, depth - 1)?;
            }
        }
        Ok(())
    }

    fn info_of(&self, it: usize) -> Option<cf_drc::Info> {
        self.ix.obs.iter().find(|o| o.src == Some(it)).and_then(|o| o.info).map(|i| self.ix.world.infos[i].clone())
    }

    /// Reroute one track from end to end around the walls. Returns movable tracks it now hits.
    #[allow(clippy::too_many_arguments)]
    fn shove_track(&self, walls: &mut Vec<Wall>, it: usize, layer: pcb::Layer, a: Point, b: Point, width: Coord, done: &mut BTreeMap<usize, Moved>, stuck: &HashSet<usize>) -> Result<Vec<usize>, usize> {
        let lp = self.ix.world.layer_pos(layer).ok_or(it)?;
        let info = self.info_of(it).ok_or(it)?;
        let net = self.board.items[it].net;
        let path = {
            let gone: HashSet<usize> = done.keys().copied().chain(self.moved.keys().copied()).collect();
            let skip = |o: &Ob| o.src.is_some_and(|s| s == it || gone.contains(&s) || (o.movable == Some(Mov::Track) && !stuck.contains(&s)));
            let f = Field::new(&self.ix, lp, width, &info, net, &skip, walls);
            if !f.clear(a, a) || !f.clear(b, b) {
                return Err(it);
            }
            let found: Found = search::walkaround(&f, a, b, Corner::D45);
            if !found.reached {
                return Err(it);
            }
            let path = search::gloss(&f, &found.path, Corner::D45);
            // A push is local: refuse long detours (the head then walks around this track instead).
            let slack = 8.0 * (width + self.width + 2 * self.ix.max_gap) as f64;
            if length(&path) > a.distance(b) + slack {
                return Err(it);
            }
            path
        };
        let hit = self.movables_hit(lp, width, &info, net, &path, it, done, walls);
        done.insert(it, Moved::Track { id: self.board.items[it].id, layer, width, path: path.clone() });
        for w in path.windows(2) {
            walls.push(Wall { layer: Some(lp), shape: Shape::capsule(w[0], w[1], width), info: info.clone(), net });
        }
        Ok(hit)
    }

    /// Movable tracks a new path of item `it` would hit.
    #[allow(clippy::too_many_arguments)]
    fn movables_hit(&self, lp: usize, width: Coord, info: &cf_drc::Info, net: Option<pcb::NetId>, path: &[Point], it: usize, done: &BTreeMap<usize, Moved>, walls: &[Wall]) -> Vec<usize> {
        let skip = |o: &Ob| o.src.is_some_and(|s| s == it || done.contains_key(&s) || self.moved.contains_key(&s));
        let f = Field::new(&self.ix, lp, width, info, net, &skip, walls);
        let mut out = vec![];
        for w in path.windows(2) {
            for k in f.hits(w[0], w[1]) {
                if let Key::Ob(i) = k
                    && let Some(s) = self.ix.obs[i].src
                    && self.ix.obs[i].movable.is_some()
                    && !out.contains(&s)
                {
                    out.push(s);
                }
            }
        }
        out
    }

    /// Move a via the shortest way (in one of 8 directions) clear of the walls, and reroute its
    /// tracks to the new spot.
    fn shove_via(&self, walls: &mut Vec<Wall>, it: usize, v: &pcb::Via, done: &mut BTreeMap<usize, Moved>, stuck: &HashSet<usize>) -> Result<Vec<usize>, usize> {
        let info = self.info_of(it).ok_or(it)?;
        let net = self.board.items[it].net;
        let n = self.ix.world.layers.len();
        let span = match (self.ix.world.layer_pos(v.from), self.ix.world.layer_pos(v.to)) {
            (Some(x), Some(y)) => x.min(y)..=x.max(y),
            _ => 0..=n - 1,
        };
        // Tracks of the via's net that end on it.
        let conns: Vec<usize> = self.board.items.iter().enumerate().filter(|(i, t)| *i != it && t.net == net && !done.contains_key(i) && matches!(t.kind, pcb::Kind::Track { a, b, .. } if a == v.at || b == v.at)).map(|(i, _)| i).collect();
        // Push away from our nearest copper.
        let away = walls.iter().filter(|w| w.net == self.net).flat_map(|w| w.shape.segs.iter()).map(|&(a, b)| closest(v.at, a, b)).min_by_key(|q| (v.at - *q).length() as i64).map_or(pt(1, 0), |q| v.at - q);
        let mut dirs: Vec<Point> = [pt(1, 0), pt(1, 1), pt(0, 1), pt(-1, 1), pt(-1, 0), pt(-1, -1), pt(0, -1), pt(1, -1)].to_vec();
        dirs.sort_by(|p, q| {
            let s = |d: Point| -(d.x as f64 * away.x as f64 + d.y as f64 * away.y as f64) / (d.length());
            s(*p).total_cmp(&s(*q))
        });
        let step = (v.diameter / 4).max(10_000);
        let gone: HashSet<usize> = done.keys().copied().chain(self.moved.keys().copied()).chain(conns.iter().copied()).chain([it]).collect();
        for d in dirs.into_iter().take(3) {
            for k in 1..=24 {
                let at = v.at + d * (k * step);
                let skip = |o: &Ob| o.src.is_some_and(|s| gone.contains(&s));
                let clear = span.clone().all(|l| Field::new(&self.ix, l, v.diameter, &info, net, &skip, walls).clear(at, at));
                if !clear {
                    continue;
                }
                // Reroute the via's tracks to the new spot.
                let mut moves = vec![];
                for &c in &conns {
                    let pcb::Kind::Track { layer, a, b, width } = self.board.items[c].kind else { continue };
                    let far = if a == v.at { b } else { a };
                    let Some(lp) = self.ix.world.layer_pos(layer) else { break };
                    let Some(ci) = self.info_of(c) else { break };
                    let skip = |o: &Ob| o.src.is_some_and(|s| gone.contains(&s));
                    let f = Field::new(&self.ix, lp, width, &ci, net, &skip, walls);
                    let found = search::walkaround(&f, far, at, Corner::D45);
                    if !found.reached {
                        break;
                    }
                    let path = search::gloss(&f, &found.path, Corner::D45);
                    if length(&path) > far.distance(at) + 8.0 * (width + 2 * self.ix.max_gap) as f64 {
                        break;
                    }
                    moves.push((c, lp, layer, width, ci, path));
                }
                if moves.len() != conns.len() {
                    continue;
                }
                done.insert(it, Moved::Via { id: self.board.items[it].id, at });
                walls.push(Wall { layer: None, shape: Shape::capsule(at, at, v.diameter), info: info.clone(), net });
                for (c, lp, layer, width, ci, path) in moves {
                    for w in path.windows(2) {
                        walls.push(Wall { layer: Some(lp), shape: Shape::capsule(w[0], w[1], width), info: ci.clone(), net });
                    }
                    done.insert(c, Moved::Track { id: self.board.items[c].id, layer, width, path });
                }
                return Ok(vec![]);
            }
        }
        Err(it)
    }
}

fn closest(p: Point, a: Point, b: Point) -> Point {
    let d = b - a;
    let len2 = (d.x as f64).powi(2) + (d.y as f64).powi(2);
    if len2 == 0.0 {
        return a;
    }
    let t = (((p.x - a.x) as f64 * d.x as f64 + (p.y - a.y) as f64 * d.y as f64) / len2).clamp(0.0, 1.0);
    pt(a.x + (d.x as f64 * t).round() as Coord, a.y + (d.y as f64 * t).round() as Coord)
}
