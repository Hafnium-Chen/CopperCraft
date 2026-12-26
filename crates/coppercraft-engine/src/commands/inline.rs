//! Parts in line with a wire: a two-pin part that lands on a wire with both pins, or has a wire
//! drawn through it, would be shorted out by it, so the piece of wire between the pins goes. Only
//! commands given `inline: true` cut; without it they say in `warnings` that the part is shorted.

use super::break_wire::leave_pieces;
use super::sheet_mut;
use crate::{Result, Sel, Session};
use coppercraft_model::contact::{CONTACT_REACH, ROUNDING, terminals};
use coppercraft_model::geom::{Point, distance_to_segment};
use coppercraft_model::{Id, Project, sch};
use serde_json::{Value, json};
use std::collections::HashSet;

/// The two pin ends of a part that has two pins and no more, when both can join a wire.
fn two_pins(item: &sch::Item) -> Option<(Point, Point)> {
    let sch::Kind::Component(c) = &item.kind else { return None };
    match terminals(item)[..] {
        [a, b] if a != b && c.symbol.pins.len() == 2 && c.part_count <= 1 => Some((a, b)),
        _ => None,
    }
}

/// What is left of a wire's `points` with the straight run between `a` and `b` taken out, for each
/// place the wire makes that run; a piece with no length is empty.
fn without_run(points: &[Point], a: Point, b: Point) -> Vec<[Vec<Point>; 2]> {
    let on = |p: Point, k: usize| distance_to_segment(p, points[k - 1], points[k]) <= ROUNDING;
    // The wire up to segment `k` and on to `end`; None when that is no length at all.
    let piece = |mut v: Vec<Point>, end: Point| {
        while v.last().is_some_and(|p| p.distance(end) <= ROUNDING) { v.pop(); }
        if !v.is_empty() { v.push(end) }
        v
    };
    let mut out: Vec<[Vec<Point>; 2]> = vec![];
    for (p, q) in [(a, b), (b, a)] {
        for i in (1..points.len()).filter(|&i| on(p, i)) {
            for j in (i..points.len()).filter(|&j| on(q, j)) {
                let ahead = i < j || (points[i] - points[i - 1]).dot(q - p) > 0;
                if !ahead || points[i..j].iter().any(|v| distance_to_segment(*v, p, q) > ROUNDING) {
                    continue;
                }
                let mut second = piece(points[j..].iter().rev().copied().collect(), q);
                second.reverse();
                let left = [piece(points[..i].to_vec(), p), second];
                if !out.contains(&left) { out.push(left) }
            }
        }
    }
    out
}

/// The wire to cut for the part `id`, by index, and the pieces to leave of it: the one wire that
/// runs straight from pin to pin, one of `wires`, with nothing else joined to it between them.
fn cut_for(sheet: &sch::Sheet, id: Id, wires: &HashSet<Id>) -> Option<(usize, [Vec<Point>; 2])> {
    let (a, b) = two_pins(sheet.items.iter().find(|i| i.id == id)?)?;
    let mut found = None;
    for (ii, item) in sheet.items.iter().enumerate() {
        let sch::Kind::Wire { points, .. } = &item.kind else { continue };
        for left in without_run(points, a, b) {
            // A second wire, or a second pass of this one, would still join the pins.
            if found.replace((ii, left)).is_some() { return None }
        }
    }
    let (ii, left) = found.filter(|f| wires.contains(&sheet.items[f.0].id))?;
    let sch::Kind::Wire { points: cut, .. } = &sheet.items[ii].kind else { return None };
    let between = |p: &Point| distance_to_segment(*p, a, b) <= CONTACT_REACH && p.distance(a).min(p.distance(b)) > CONTACT_REACH;
    let joined = sheet.items.iter().enumerate().any(|(jj, item)| match &item.kind {
        _ if jj == ii || item.id == id => false,
        // A wire joins by its ends, and by a corner on a corner; one that only crosses does not.
        sch::Kind::Wire { points, .. } => [points.first(), points.last()].into_iter().flatten().any(between) || points.iter().any(|p| between(p) && cut.iter().any(|c| c.distance(*p) <= ROUNDING)),
        sch::Kind::Junction { at } => between(at),
        sch::Kind::BusEntry { a, b } => between(a) || between(b),
        _ => terminals(item).iter().any(between),
    });
    (!joined).then_some((ii, left))
}

/// Cut the wire under each of `parts` on sheet `si`, or with `inline` false only warn of it. What
/// was done goes into the command's reply `out`.
fn cut(s: &mut Session, si: usize, parts: &[Id], wires: &mut HashSet<Id>, inline: bool, out: &mut Value) -> Result<()> {
    let mut add = |key: &str, v: Value| match out[key].as_array_mut() {
        Some(list) => list.push(v),
        None => out[key] = json!([v]),
    };
    for &id in parts {
        let sheet = sheet_mut(s, si)?;
        let Some((ii, left)) = cut_for(sheet, id, wires) else { continue };
        let name = sheet.items.iter().find_map(|i| if let sch::Kind::Component(c) = &i.kind { (i.id == id).then(|| c.designator.clone()) } else { None });
        let name = name.unwrap_or_default();
        if !inline {
            add("warnings", json!(format!("a wire joins both pins of {name}, so the part is shorted out: undo this and run it again with `inline`: true, which takes out the wire between the pins, or cut the wire there with edit.break_wire")));
            continue;
        }
        let wire = sheet.items[ii].id;
        let ids = leave_pieces(s, si, ii, left);
        wires.extend(ids.iter().map(|i| Id(*i)));
        add("wires_split", json!({"sheet": si, "wire": wire.0, "part": id.0, "designator": name, "wires": ids}));
    }
    Ok(())
}

/// After a command put `parts` where they are: set each in line with the wire it landed on. Only
/// wires that are as they were in `before` count, not ones that came, moved or stretched with it.
pub(super) fn landed(s: &mut Session, before: &Project, parts: &[Sel], inline: bool, out: &mut Value) -> Result<()> {
    let sheets: std::collections::BTreeSet<usize> = parts.iter().filter_map(|p| if let Sel::Sheet { sheet, .. } = p { Some(*sheet) } else { None }).collect();
    for si in sheets {
        let (Some(old), Some(now)) = (before.sheets.get(si), s.project.sheets.get(si)) else { continue };
        let here: Vec<Id> = parts.iter().filter_map(|p| match *p { Sel::Sheet { sheet, id } if sheet == si => Some(Id(id)), _ => None }).collect();
        if !now.items.iter().any(|i| here.contains(&i.id) && two_pins(i).is_some()) { continue }
        let was: std::collections::HashMap<Id, &sch::Kind> = old.items.iter().filter(|i| matches!(i.kind, sch::Kind::Wire { .. })).map(|i| (i.id, &i.kind)).collect();
        let mut wires = now.items.iter().filter(|i| was.get(&i.id) == Some(&&i.kind)).map(|i| i.id).collect();
        cut(s, si, &here, &mut wires, inline, out)?;
    }
    Ok(())
}

/// After `wire` was drawn on sheet `si`: end it at the pins of every part it runs through. A wire
/// that starts or ends on the part itself is left, as it was drawn to that pin.
pub(super) fn drawn(s: &mut Session, si: usize, wire: Id, inline: bool, out: &mut Value) -> Result<()> {
    let sheet = sheet_mut(s, si)?;
    let Some(sch::Kind::Wire { points, .. }) = sheet.items.iter().find(|i| i.id == wire).map(|i| &i.kind) else { return Ok(()) };
    let through = |i: &sch::Item| two_pins(i).is_some_and(|(a, b)| without_run(points, a, b).iter().any(|left| left.iter().all(|p| !p.is_empty())));
    let parts: Vec<Id> = sheet.items.iter().filter(|i| through(i)).map(|i| i.id).collect();
    cut(s, si, &parts, &mut HashSet::from([wire]), inline, out)
}
