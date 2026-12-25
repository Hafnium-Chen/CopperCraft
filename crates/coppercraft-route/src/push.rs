//! Push after a drag: copper that was just moved by hand (a dragged track segment or via, and the
//! tracks that stretched with it) stays where it was put, and other nets' free tracks and vias it
//! now runs into are pushed aside the same way the interactive router shoves them. As in Altium,
//! what is pushed goes ahead of the drag: the ground the dragged copper swept over stays empty.

use crate::index::{Field, Key, Ob, Wall};
use crate::shove::DEPTH;
use crate::{InteractiveRoute, ItemRef, Mode, Moved, Options, Pushed, Start};
use coppercraft_drc::world::Shape;
use coppercraft_geom::{Coord, Point, pt};
use coppercraft_model::Id;
use coppercraft_model::pcb::{self, Board};
use std::collections::HashSet;

/// A track or via the drag changed: its id and where its ends were before (a via's centre twice),
/// None for a piece the drag added.
pub type Dragged = (Id, Option<[Point; 2]>);

/// Push other nets' tracks and vias clear of the items `keep` (tracks and vias already at their new
/// place on `board`). Returns what moved, ready for [`crate::Proposal::apply`] as its `moved`, or
/// the item that is in the way and cannot be pushed (a pad, a part, the board edge, or copper with
/// no room to go); `None` for the board edge or a keepout. `dir` is the drag (zero: unknown): what
/// is pushed goes that way, or to the nearer side when there is no room ahead. Only what is too
/// close to `keep` where it is now is pushed, and what that runs into in turn.
pub fn push_aside(board: &Board, keep: &[Dragged], dir: Point) -> Result<Vec<Moved>, Option<ItemRef>> {
    let idx: Vec<(usize, Option<[Point; 2]>)> = keep.iter().filter_map(|(id, was)| board.items.iter().position(|i| i.id == *id && ends(&i.kind).is_some()).map(|i| (i, *was))).collect();
    let Some(&(first, _)) = idx.first() else { return Ok(vec![]) };
    let width = if let pcb::Kind::Track { width, .. } = board.items[first].kind { Some(width) } else { None };
    let opts = Options { mode: Mode::Shove, net: board.items[first].net, width, ..Default::default() };
    let mut r = InteractiveRoute::start(board, Start::Item(board.items[first].id), None, opts).map_err(|_| Some(ItemRef::Item(board.items[first].id)))?;
    // What was dragged counts as already moved: it is a wall, never a victim.
    let mut kept = Pushed::default();
    for &(i, _) in &idx {
        let m = match board.items[i].kind {
            pcb::Kind::Track { layer, a, b, width } => Moved::Line { ids: vec![board.items[i].id], layer, width, path: vec![a, b] },
            pcb::Kind::Via(ref v) => Moved::Via { id: board.items[i].id, at: v.at },
            _ => continue,
        };
        kept.add(vec![i], m);
    }
    r.moved = kept;
    r.push_dir = (dir != Point::ZERO).then_some(dir);
    let walls = r.walls_of(&r.moved);
    let none = HashSet::new();
    let behind = swept(&r, &idx);
    let mut victims: Vec<usize> = vec![];
    for &(i, _) in &idx {
        let net = board.items[i].net;
        let (Some(info), Some([a, b])) = (r.info_of(i), ends(&board.items[i].kind)) else { continue };
        // Each piece: (layer, width). A via is a dot on every layer it spans.
        let pieces: Vec<(usize, i64)> = match &board.items[i].kind {
            pcb::Kind::Track { layer, width, .. } => r.ix.world.layer_pos(*layer).map(|lp| (lp, *width)).into_iter().collect(),
            pcb::Kind::Via(v) => {
                let span = match (r.ix.world.layer_pos(v.from), r.ix.world.layer_pos(v.to)) {
                    (Some(x), Some(y)) => x.min(y)..=x.max(y),
                    _ => 0..=r.ix.world.layers.len().saturating_sub(1),
                };
                span.map(|lp| (lp, v.diameter)).collect()
            }
            _ => vec![],
        };
        for (lp, w) in pieces {
            // What cannot move (pads, parts' copper, arcs, the edge) stops the drag.
            let fixed = |o: &Ob| o.movable.is_some() || o.src.is_some_and(|s| r.moved.items.contains(&s));
            let f = Field::new(&r.ix, lp, w, &info, net, &fixed, &[]);
            if let Some(Key::Ob(o)) = f.hits(a, b).into_iter().find(|k| matches!(k, Key::Ob(_))) {
                return Err(r.ix.obs[o].key.clone());
            }
            let mut hits = r.movables_hit(lp, w, &info, net, &[a, b], &none, &walls);
            // A lone track takes along the tracks it was dragged right past. One with tracks joined
            // to it needs no such care: those now cross what it passed.
            if let [(_, Some(was))] = idx[..] {
                let lines = steps(was, [a, b], w, 0.0).flat_map(|q| r.movables_hit(lp, w, &info, net, &q, &none, &walls));
                hits.extend(lines.filter(|&h| [h, i].iter().all(|&t| matches!(board.items[t].kind, pcb::Kind::Track { .. }))));
            }
            for h in hits {
                if !victims.contains(&h) {
                    victims.push(h);
                }
            }
        }
    }
    // First with the swept ground walled off, so what is pushed goes ahead; then the nearer side.
    let mut last = None;
    for back in [true, false] {
        if !back && behind.is_empty() {
            break;
        }
        let mut own: Vec<Wall> = walls.clone();
        if back {
            own.extend(behind.iter().cloned());
        }
        let mut done = Pushed::default();
        match r.shove(&mut own, &victims, &mut done, &none, DEPTH) {
            Ok(()) => return Ok(done.list.into_iter().map(|(_, m)| m).collect()),
            Err(it) => last = Some(it),
        }
    }
    Err(last.map(|it| ItemRef::Item(board.items[it].id)))
}

/// The ends of a track, or a via's centre twice.
pub fn ends(k: &pcb::Kind) -> Option<[Point; 2]> {
    match k {
        pcb::Kind::Track { a, b, .. } => Some([*a, *b]),
        pcb::Kind::Via(v) => Some([v.at, v.at]),
        _ => None,
    }
}

/// The places copper `width` wide passed on its way from `was` to `now`, from the last to the first
/// and `past` further back. An end that did not move stays put.
fn steps(was: [Point; 2], now: [Point; 2], width: Coord, past: f64) -> impl Iterator<Item = [Point; 2]> {
    let lens = [0, 1].map(|e| was[e].distance(now[e]));
    let far = lens[0].max(lens[1]);
    let n = if far == 0.0 { 0 } else { ((far + past) / (width / 2).max(1) as f64).ceil() as usize };
    (1..=n).map(move |k| {
        let t = k as f64 / n as f64;
        [0, 1].map(|e| {
            let v = was[e] - now[e];
            let m = if lens[e] == 0.0 { 0.0 } else { t * (lens[e] + past) / lens[e] };
            now[e] + pt((v.x as f64 * m).round() as Coord, (v.y as f64 * m).round() as Coord)
        })
    })
}

/// Walls over the ground the kept tracks and vias swept to get where they are, a millimetre past
/// where they started.
fn swept(r: &InteractiveRoute, idx: &[(usize, Option<[Point; 2]>)]) -> Vec<Wall> {
    let mut out = vec![];
    for &(i, was) in idx {
        let item = &r.board.items[i];
        let (Some(was), Some(now), Some(info)) = (was, ends(&item.kind), r.info_of(i)) else { continue };
        let (layer, w) = match &item.kind {
            pcb::Kind::Track { layer, width, .. } => (r.ix.world.layer_pos(*layer), *width),
            pcb::Kind::Via(v) => (None, v.diameter),
            _ => continue,
        };
        out.extend(steps(was, now, w, 1_000_000.0).map(|[a, b]| Wall { layer, shape: Shape::capsule(a, b, w), info: info.clone(), net: item.net }));
    }
    out
}
