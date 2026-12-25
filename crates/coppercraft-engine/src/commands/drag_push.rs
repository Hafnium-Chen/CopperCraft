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
/// tracks that stretched too close to another piece of the drag go round it, or it is refused.
pub(super) fn push_changed(s: &mut Session, board: usize, was: &pcb::Board, d: Point, apart: bool) -> Result<usize> {
    let before: HashMap<Id, &pcb::Kind> = was.items.iter().filter(|i| free(i)).map(|i| (i.id, &i.kind)).collect();
    let b = board_mut(s, board)?;
    let keep: Vec<coppercraft_route::Dragged> = b.items.iter().filter(|i| free(i) && before.get(&i.id) != Some(&&i.kind)).map(|i| (i.id, before.get(&i.id).and_then(|k| coppercraft_route::ends(k)))).collect();
    if keep.is_empty() {
        return Ok(0);
    }
    // One net alone cannot clash with itself.
    let net_of: HashMap<Id, _> = b.items.iter().map(|i| (i.id, i.net)).collect();
    let apart = apart && keep.iter().any(|k| net_of[&k.0] != net_of[&keep[0].0]);
    let dragged = apart.then(|| b.clone());
    let n = push(s, board, &keep, d, false)?;
    let Some(dragged) = dragged else { return Ok(n) };
    let Some(clash) = own_clash(was, board_mut(s, board)?, &before) else { return Ok(n) };
    // Two pieces of the drag are too close: once more, and what only stretched goes round the other.
    *board_mut(s, board)? = dragged;
    match push(s, board, &keep, d, true) {
        Ok(n) if own_clash(was, board_mut(s, board)?, &before).is_none() => Ok(n),
        _ => Err(Error::Refused(clash)),
    }
}

/// Push what is in the way of `keep`; `apart` as for [`coppercraft_route::push_aside`].
fn push(s: &mut Session, board: usize, keep: &[coppercraft_route::Dragged], d: Point, apart: bool) -> Result<usize> {
    let b = board_mut(s, board)?;
    let moved = coppercraft_route::push_aside(b, keep, d, apart).map_err(|r| {
        let what = r.map_or_else(|| "the board edge or a keepout".to_string(), |r| super::pcb_route::name_of(b, &r));
        Error::Refused(format!("{what} is in the way and cannot be pushed (pads, parts and the board edge never move): drag less far, or turn Push Obstacles off with Shift+R"))
    })?;
    let n = moved.len();
    let ch = coppercraft_route::Proposal { net: None, tracks: vec![], arcs: vec![], vias: vec![], moved, blocked: vec![], reached: true, end: Point::ZERO, layer: pcb::Layer::Copper(0) };
    let ids: Vec<Id> = (0..ch.ids_needed()).map(|_| s.project.new_id()).collect();
    ch.apply(board_mut(s, board)?, &mut ids.into_iter());
    Ok(n)
}

/// Why the drag from `was` (its tracks and vias: `before`) to `b` cannot stay: two pieces that it
/// brought too close to each other. Asked after the push, which may have made room between them.
fn own_clash(was: &pcb::Board, b: &pcb::Board, before: &HashMap<Id, &pcb::Kind>) -> Option<String> {
    let after: HashMap<Id, &pcb::Kind> = b.items.iter().filter(|i| free(i)).map(|i| (i.id, &i.kind)).collect();
    // What the drag used up counts too, as it may have had the fault before.
    let changed = after.keys().chain(before.keys()).copied().filter(|id| after.get(id) != before.get(id)).collect();
    let (p, q) = coppercraft_route::new_clash(was, b, &changed)?;
    let name = |id: Id| format!("{}{}", if before.contains_key(&id) { "" } else { "the new " }, super::pcb_route::name_of(b, &coppercraft_route::ItemRef::Item(id)));
    Some(format!("{} and {} both move or stretch in this drag and would end up too close to each other or touching: drag less far, or drag one net at a time", name(p), name(q)))
}

fn free(i: &pcb::Item) -> bool {
    matches!(i.kind, pcb::Kind::Track { .. } | pcb::Kind::Via(_))
}
