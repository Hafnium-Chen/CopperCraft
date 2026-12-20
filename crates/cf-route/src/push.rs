//! Push after a drag: copper that was just moved by hand (a dragged track segment or via, and the
//! tracks that stretched with it) stays where it was put, and other nets' free tracks and vias it
//! now runs into are pushed aside the same way the interactive router shoves them.

use crate::index::{Field, Key, Ob, Wall};
use crate::shove::DEPTH;
use crate::{InteractiveRoute, ItemRef, Mode, Moved, Options, Pushed, Start};
use cf_model::Id;
use cf_model::pcb::{self, Board};
use std::collections::HashSet;

/// Push other nets' tracks and vias clear of the items `keep` (tracks and vias already at their new
/// place on `board`). Returns what moved, ready for [`crate::Proposal::apply`] as its `moved`, or
/// the item that is in the way and cannot be pushed (a pad, a part, the board edge, or copper with
/// no room to go); `None` for the board edge or a keepout.
pub fn push_aside(board: &Board, keep: &[Id]) -> Result<Vec<Moved>, Option<ItemRef>> {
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
    let walls = r.walls_of(&r.moved);
    let none = HashSet::new();
    let mut victims: Vec<usize> = vec![];
    for &i in &idx {
        let net = board.items[i].net;
        let Some(info) = r.info_of(i) else { continue };
        // Each piece: (layer, width, from, to). A via is a dot on every layer it spans.
        let pieces: Vec<(usize, i64, cf_geom::Point, cf_geom::Point)> = match &board.items[i].kind {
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
        }
        for h in hits {
            if !victims.contains(&h) {
                victims.push(h);
            }
        }
    }
    let mut own: Vec<Wall> = walls;
    let mut done = Pushed::default();
    r.shove(&mut own, &victims, &mut done, &none, DEPTH).map_err(|it| Some(ItemRef::Item(board.items[it].id)))?;
    Ok(done.list.into_iter().map(|(_, m)| m).collect())
}
