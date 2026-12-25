//! Push Obstacles while dragging: after `pcb.drag` moves copper, other nets' tracks and vias that
//! it now runs into are pushed aside the way the interactive router shoves them, or the drag is
//! refused naming what will not move.

use super::board_mut;
use crate::{Error, Result, Session};
use coppercraft_model::geom::Point;
use coppercraft_model::{Id, pcb};
use std::collections::HashMap;

/// The board's free tracks and vias by id, to see afterwards what a drag changed.
pub(super) fn snapshot(s: &Session, board: usize) -> HashMap<Id, pcb::Kind> {
    s.project.boards.get(board).map_or_else(HashMap::new, |b| b.items.iter().filter(|i| matches!(i.kind, pcb::Kind::Track { .. } | pcb::Kind::Via(_))).map(|i| (i.id, i.kind.clone())).collect())
}

/// Push other nets' copper clear of every track and via that changed since `before`; returns how
/// many lines and vias moved. What is pushed goes ahead of the drag `d`, as in Altium.
pub(super) fn push_changed(s: &mut Session, board: usize, before: &HashMap<Id, pcb::Kind>, d: Point) -> Result<usize> {
    let b = board_mut(s, board)?;
    let keep: Vec<coppercraft_route::Dragged> = b.items.iter().filter(|i| matches!(i.kind, pcb::Kind::Track { .. } | pcb::Kind::Via(_)) && before.get(&i.id) != Some(&i.kind)).map(|i| (i.id, before.get(&i.id).and_then(coppercraft_route::ends))).collect();
    if keep.is_empty() {
        return Ok(0);
    }
    let moved = coppercraft_route::push_aside(b, &keep, d).map_err(|r| {
        let what = r.map_or_else(|| "the board edge or a keepout".to_string(), |r| super::pcb_route::name_of(b, &r));
        Error::Refused(format!("{what} is in the way and cannot be pushed (pads, parts and the board edge never move): drag less far, or turn Push Obstacles off with Shift+R"))
    })?;
    let n = moved.len();
    let ch = coppercraft_route::Proposal { net: None, tracks: vec![], arcs: vec![], vias: vec![], moved, blocked: vec![], reached: true, end: Point::ZERO, layer: pcb::Layer::Copper(0) };
    let ids: Vec<Id> = (0..ch.ids_needed()).map(|_| s.project.new_id()).collect();
    ch.apply(board_mut(s, board)?, &mut ids.into_iter());
    Ok(n)
}
