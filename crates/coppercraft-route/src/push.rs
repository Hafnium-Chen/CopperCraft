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

/// Push other nets' tracks and vias clear of the items `keep` (tracks and vias already at their new
/// place on `board`). Returns what moved, ready for [`crate::Proposal::apply`] as its `moved`, or
/// the item that is in the way and cannot be pushed (a pad, a part, the board edge, or copper with
/// no room to go); `None` for the board edge or a keepout. `dir` is the drag (zero: unknown): what
/// is pushed goes that way, or to the nearer side when there is no room ahead.
pub fn push_aside(board: &Board, keep: &[Id], dir: Point) -> Result<Vec<Moved>, Option<ItemRef>> {
    let idx: Vec<usize> = keep.iter().filter_map(|id| board.items.iter().position(|i| i.id == *id && matches!(i.kind, pcb::Kind::Track { .. } | pcb::Kind::Via(_)))).collect();
    let Some(&first) = idx.first() else { return Ok(vec![]) };
    let width = if let pcb::Kind::Track { width, .. } = board.items[first].kind { Some(width) } else { None };
    let opts = Options { mode: Mode::Shove, net: board.items[first].net, width, ..Default::default() };
    let mut r = InteractiveRoute::start(board, Start::Item(board.items[first].id), None, opts).map_err(|_| Some(ItemRef::Item(board.items[first].id)))?;
    // What was dragged counts as already moved: it is a wall, never a victim.
    let mut kept = Pushed::default();
    for &i in &idx {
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
    let mut victims: Vec<usize> = vec![];
    for &i in &idx {
        let net = board.items[i].net;
        let Some(info) = r.info_of(i) else { continue };
        // Each piece: (layer, width, from, to). A via is a dot on every layer it spans.
        let pieces: Vec<(usize, i64, coppercraft_geom::Point, coppercraft_geom::Point)> = match &board.items[i].kind {
            pcb::Kind::Track { layer, a, b, width } => r.ix.world.layer_pos(*layer).map(|lp| (lp, *width, *a, *b)).into_iter().collect(),
            pcb::Kind::Via(v) => {
                let span = match (r.ix.world.layer_pos(v.from), r.ix.world.layer_pos(v.to)) {
                    (Some(x), Some(y)) => x.min(y)..=x.max(y),
                    _ => 0..=r.ix.world.layers.len().saturating_sub(1),
                };
                span.map(|lp| (lp, v.diameter, v.at, v.at)).collect()
            }
            _ => vec![],
        };
        let mut hits = vec![];
        for (lp, w, a, b) in pieces {
            // What cannot move (pads, parts' copper, arcs, the edge) stops the drag.
            let fixed = |o: &Ob| o.movable.is_some() || o.src.is_some_and(|s| r.moved.items.contains(&s));
            let f = Field::new(&r.ix, lp, w, &info, net, &fixed, &[]);
            if let Some(Key::Ob(o)) = f.hits(a, b).into_iter().find(|k| matches!(k, Key::Ob(_))) {
                return Err(r.ix.obs[o].key.clone());
            }
            hits.extend(r.movables_hit(lp, w, &info, net, &[a, b], &none, &walls));
            // And what it swept over on the way: a drag right past a track pushes it ahead too,
            // it never jumps over it.
            let len = dir.length();
            let step = (w / 2).max(1) as f64;
            for k in 1..=(len / step).ceil() as usize {
                let t = (k as f64 * step).min(len);
                let o = pt(-(dir.x as f64 * t / len).round() as Coord, -(dir.y as f64 * t / len).round() as Coord);
                hits.extend(r.movables_hit(lp, w, &info, net, &[a + o, b + o], &none, &walls));
            }
        }
        for h in hits {
            if !victims.contains(&h) {
                victims.push(h);
            }
        }
    }
    // First with the swept ground walled off, so what is pushed goes ahead; then the nearer side.
    let behind = swept(&r, &idx, dir);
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

/// Walls over the ground the kept tracks and vias swept to get where they are (from their place
/// back along `dir`, a millimetre past where they started).
fn swept(r: &InteractiveRoute, idx: &[usize], dir: Point) -> Vec<Wall> {
    let len = dir.length();
    if len == 0.0 {
        return vec![];
    }
    let back = |t: f64| pt(-(dir.x as f64 * t / len).round() as Coord, -(dir.y as f64 * t / len).round() as Coord);
    let mut out = vec![];
    for &i in idx {
        let (Some(info), net) = (r.info_of(i), r.board.items[i].net) else { continue };
        let (layer, w, a, b) = match &r.board.items[i].kind {
            pcb::Kind::Track { layer, a, b, width } => (r.ix.world.layer_pos(*layer), *width, *a, *b),
            pcb::Kind::Via(v) => (None, v.diameter, v.at, v.at),
            _ => continue,
        };
        let step = (w / 2).max(1) as f64;
        let n = ((len + 1_000_000.0) / step).ceil() as usize;
        for k in 1..=n {
            let o = back(k as f64 * step);
            out.push(Wall { layer, shape: Shape::capsule(a + o, b + o, w), info: info.clone(), net });
        }
    }
    out
}
