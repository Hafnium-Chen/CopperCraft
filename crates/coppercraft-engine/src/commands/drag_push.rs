//! Push Obstacles while dragging: after `pcb.drag` moves copper, other nets' tracks and vias that
//! it now runs into are pushed aside the way the interactive router shoves them, or the drag is
//! refused naming what will not move, or which two pieces of the drag itself would clash.

use super::board_mut;
use crate::{Error, Result, Session};
use coppercraft_model::geom::Point;
use coppercraft_model::{Id, pcb};
use std::collections::HashMap;

/// Push other nets' copper clear of every track and via that changed since `before`; returns how
/// many lines and vias moved. What is pushed goes ahead of the drag `d`, as in Altium. With `apart`
/// the drag is refused when it brings two of its own pieces too close to each other.
pub(super) fn push_changed(s: &mut Session, board: usize, was: &pcb::Board, d: Point, apart: bool) -> Result<usize> {
    let free = |i: &pcb::Item| matches!(i.kind, pcb::Kind::Track { .. } | pcb::Kind::Via(_));
    let before: HashMap<Id, &pcb::Kind> = was.items.iter().filter(|i| free(i)).map(|i| (i.id, &i.kind)).collect();
    let b = board_mut(s, board)?;
    let keep: Vec<coppercraft_route::Dragged> = b.items.iter().filter(|i| free(i) && before.get(&i.id) != Some(&&i.kind)).map(|i| (i.id, before.get(&i.id).and_then(|k| coppercraft_route::ends(k)))).collect();
    if keep.is_empty() {
        return Ok(0);
    }
    // One net alone cannot clash with itself.
    let net_of: HashMap<Id, _> = b.items.iter().map(|i| (i.id, i.net)).collect();
    let apart = apart && keep.iter().any(|k| net_of[&k.0] != net_of[&keep[0].0]);
    let moved = coppercraft_route::push_aside(b, &keep, d).map_err(|r| {
        let what = r.map_or_else(|| "the board edge or a keepout".to_string(), |r| super::pcb_route::name_of(b, &r));
        Error::Refused(format!("{what} is in the way and cannot be pushed (pads, parts and the board edge never move): drag less far, or turn Push Obstacles off with Shift+R"))
    })?;
    let n = moved.len();
    let ch = coppercraft_route::Proposal { net: None, tracks: vec![], arcs: vec![], vias: vec![], moved, blocked: vec![], reached: true, end: Point::ZERO, layer: pcb::Layer::Copper(0) };
    let ids: Vec<Id> = (0..ch.ids_needed()).map(|_| s.project.new_id()).collect();
    let b = board_mut(s, board)?;
    ch.apply(b, &mut ids.into_iter());
    if apart {
        // Only now: pushing a line may also have made room between two dragged pieces. What the drag
        // used up counts too, as it may have had the fault before.
        let after: HashMap<Id, &pcb::Kind> = b.items.iter().filter(|i| free(i)).map(|i| (i.id, &i.kind)).collect();
        let changed = after.keys().chain(before.keys()).copied().filter(|id| after.get(id) != before.get(id)).collect();
        if let Some((p, q)) = coppercraft_route::new_clash(was, b, &changed) {
            let name = |id: Id| format!("{}{}", if before.contains_key(&id) { "" } else { "the new " }, super::pcb_route::name_of(b, &coppercraft_route::ItemRef::Item(id)));
            return Err(Error::Refused(format!("{} and {} both move or stretch in this drag and would end up too close to each other or touching: drag less far, or drag one net at a time", name(p), name(q))));
        }
    }
    Ok(n)
}
