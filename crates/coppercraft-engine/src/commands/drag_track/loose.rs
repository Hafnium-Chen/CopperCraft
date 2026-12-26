//! Picked tracks or arcs of a differential pair that are no single stretch: they move whole, as
//! anything selected does, as far as there is room.

use coppercraft_model::geom::Point;
use coppercraft_model::{Id, pcb};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

use super::{Check, Line, TOUCH, half, in_the_way, pair, scaled};
use crate::{Result, Session};

type Copper = Vec<(Line, i64)>;

/// The tracks and arcs of `b` among `ids` on `net` and `layer`.
fn lines(b: &pcb::Board, ids: &HashSet<Id>, net: pcb::NetId, layer: pcb::Layer) -> Copper {
    b.items.iter().filter(|i| i.net == Some(net) && ids.contains(&i.id)).flat_map(|i| match &i.kind {
        pcb::Kind::Track { layer: l, a, b, width } if *l == layer => vec![((*a, *b), *width)],
        pcb::Kind::Arc { layer: l, arc, width } if *l == layer => arc.flatten(coppercraft_route::ARC_TOLERANCE).windows(2).map(|w| ((w[0], w[1]), *width)).collect(),
        _ => vec![],
    }).collect()
}

/// What the move from `was` to `now` brings too close to either half, or the halves to each other.
fn blocker(was: &pcb::Board, now: &pcb::Board, layer: pcb::Layer, check: Check, own: ([pcb::NetId; 2], i64)) -> Option<String> {
    let (nets, gap) = own;
    let [old, new] = [was, now].map(|b| b.items.iter().map(|i| (i.id, &i.kind)).collect::<HashMap<Id, &pcb::Kind>>());
    let changed: HashSet<Id> = old.keys().chain(new.keys()).copied().filter(|id| old.get(id) != new.get(id)).collect();
    let [before, after] = [was, now].map(|b| nets.map(|n| lines(b, &changed, n, layer)));
    for (net, (was_, now_)) in nets.into_iter().zip(before.iter().zip(&after)) {
        let Some(like) = was.items.iter().find(|i| i.net == Some(net) && changed.contains(&i.id)) else { continue };
        let Some(room) = coppercraft_route::Room::new(was, &[&was_[..], now_].concat()) else { continue };
        let push = (check == Check::Fixed).then_some(&nets[..]);
        let narrowed = half(Some(own), Some(net)).and_then(|h| room.narrowed(like.id, (was_, now_), &changed, h, pair::SLACK)).map(Some);
        if let Some(it) = narrowed.or_else(|| room.blocker(like.id, was_, now_, &changed, push)) {
            return Some(in_the_way(was, it.as_ref()));
        }
    }
    (pair::gap(&after) + pair::SLACK < pair::gap(&before).min(gap as f64)).then(|| "the two halves of the pair would come too close to each other any farther: drag one of them at a time".into())
}

/// Drag the tracks and arcs `picks` of `board` by `d` with `go`, as far as there is room; None when they
/// are not all of one pair on one layer.
pub(in crate::commands) fn drag_loose(s: &mut Session, board: usize, picks: &[Id], d: Point, check: Check, go: impl Fn(&mut Session, Point) -> Result<Value>) -> Result<Option<Value>> {
    let Some(was) = s.project.boards.get(board).cloned() else { return Ok(None) };
    let Some(at) = picks.iter().map(|id| was.items.iter().position(|i| i.id == *id)).collect::<Option<Vec<_>>>() else { return Ok(None) };
    let layer_of = |i: usize| if let pcb::Kind::Track { layer, .. } | pcb::Kind::Arc { layer, .. } = &was.items[i].kind { Some(*layer) } else { None };
    let Some((layer, (_, nets, gap))) = at.first().and_then(|i| Some((layer_of(*i)?, pair::pair_of(&was, *i)?))) else { return Ok(None) };
    if at.iter().any(|&i| layer_of(i) != Some(layer) || !was.items[i].net.is_some_and(|n| nets.contains(&n))) {
        return Ok(None);
    }
    let mut to = |t: f64| -> Result<std::result::Result<Value, String>> {
        s.project.boards[board] = was.clone();
        let out = go(s, scaled(d, t))?;
        Ok(blocker(&was, &s.project.boards[board], layer, check, (nets, gap)).map_or(Ok(out), Err))
    };
    let mut why = match to(1.0)? {
        Ok(out) => return Ok(Some(out)),
        Err(why) => why,
    };
    let (mut good, mut bad) = (0.0, 1.0);
    for _ in 0..24 {
        let t = f64::midpoint(good, bad);
        match to(t)? {
            Ok(_) => good = t,
            Err(w) => (bad, why) = (t, w),
        }
    }
    if scaled(d, good).length() <= (4 * TOUCH) as f64 {
        s.project.boards[board] = was;
        return Ok(Some(json!({"moved": 0, "note": why})));
    }
    let mut out = to(good)?.unwrap_or_default();
    out["note"] = json!(format!("stopped short: {why}"));
    Ok(Some(out))
}
