//! Several pins, graphics and pads of an open part at once, as a box selection in the library
//! editors: move them together, or delete them together, in one undo step.

use super::{P, part, part_fp};
use crate::{Command, Error, Result, params};
use coppercraft_model::geom::Point;
use coppercraft_model::pcb;
use coppercraft_parts::Part;
use serde::Deserialize;
use serde_json::{Value, json};

pub fn all() -> Vec<&'static Command> {
    vec![&PART_ITEM_MOVE, &PART_ITEM_REMOVE]
}

#[derive(Deserialize)]
#[serde(untagged)]
enum PinRef {
    Number(String),
    Row { pin: String, index: Option<usize> },
}

/// What a command acts on: pins and shapes of one unit's symbol, pads by name, footprint items by id.
#[derive(Deserialize)]
pub(super) struct Items {
    pub unit: Option<u32>,
    #[serde(default)]
    pins: Vec<PinRef>,
    #[serde(default)]
    shapes: Vec<usize>,
    #[serde(default)]
    pads: Vec<String>,
    #[serde(default)]
    ids: Vec<u64>,
}

/// [`Items`] found in a part: places in the unit's pins and shapes, and footprint item ids. Each
/// list is sorted with no repeats.
pub(super) struct Found {
    pub pins: Vec<usize>,
    pub shapes: Vec<usize>,
    pub ids: Vec<u64>,
}

impl Items {
    pub fn symbol(&self) -> bool {
        !self.pins.is_empty() || !self.shapes.is_empty()
    }

    /// Find everything first, so one bad name changes nothing.
    pub fn find(&self, p: &mut Part) -> Result<Found> {
        if !self.symbol() && self.pads.is_empty() && self.ids.is_empty() {
            return Err(Error::Refused("give what to act on: `pins` (numbers), `shapes` (indexes), `pads` (names) or `ids` (footprint items); part.get lists them".into()));
        }
        let id = p.id.clone();
        let (mut pins, mut shapes) = (vec![], self.shapes.clone());
        if self.symbol() {
            let unit = self.unit.unwrap_or(1);
            pins = part::on_unit(p, self.unit, |u| {
                if let Some(bad) = shapes.iter().find(|i| **i >= u.shapes.len()) {
                    return Err(Error::Refused(format!("`{id}` has no symbol shape {bad} on unit {unit}, which has {} (counted from 0; part.get lists them)", u.shapes.len())));
                }
                self.pins.iter().map(|r| {
                    let (n, index) = match r {
                        PinRef::Number(n) => (n, None),
                        PinRef::Row { pin, index } => (pin, *index),
                    };
                    part::pin_row(u, n, index).ok_or_else(|| Error::Refused(format!("`{id}` has no matching pin {n} on unit {unit} (part.get lists them)")))
                }).collect()
            })?;
        }
        let items = &p.footprint.items;
        let mut ids = self.ids.clone();
        if let Some(bad) = ids.iter().find(|id| !items.iter().any(|i| i.id.0 == **id)) {
            return Err(Error::Refused(format!("`{id}` has no footprint item {bad} (part.get lists them)")));
        }
        for name in &self.pads {
            let n = ids.len();
            ids.extend(items.iter().filter(|i| matches!(&i.kind, pcb::Kind::Pad(q) if q.name == *name)).map(|i| i.id.0));
            if ids.len() == n {
                return Err(Error::Refused(format!("`{id}` has no pad {name} (part.get lists them)")));
            }
        }
        for v in [&mut pins, &mut shapes] {
            v.sort_unstable();
            v.dedup();
        }
        ids.sort_unstable();
        ids.dedup();
        Ok(Found { pins, shapes, ids })
    }
}

fn shift(p: &mut Part, items: &Items, by: Point) -> Result<usize> {
    let found = items.find(p)?;
    if items.symbol() {
        part::on_unit(p, items.unit, |u| {
            found.pins.iter().for_each(|i| u.pins[*i].at = u.pins[*i].at + by);
            found.shapes.iter().for_each(|i| u.shapes[*i].map(&|q| q + by, 0.0));
            Ok(())
        })?;
    }
    for i in p.footprint.items.iter_mut().filter(|i| found.ids.contains(&i.id.0)) {
        part_fp::shift_item(&mut i.kind, &|q| q + by);
    }
    Ok(found.pins.len() + found.shapes.len() + found.ids.len())
}

/// `p` with `items` (part.item.move's params) moved by `by`, to draw a drag before it is let go.
pub fn moved(mut p: Part, items: Value, by: Point) -> Part {
    if let Ok(items) = serde_json::from_value::<Items>(items) {
        let _ = shift(&mut p, &items, by);
    }
    p
}

cmd!(PART_ITEM_MOVE, "part.item.move", "Move Part Items", "Move several things of an open part together `by` [dx, dy], in one step, as dragging a selection in the symbol or footprint editor does. On the symbol: `pins` (numbers, or {\"pin\": \"1\", \"index\": 0} for one row) and `shapes` (indexes) of unit `unit` (from 1, default 1). On the footprint: `pads` (names) and `ids` (any footprint items). part.get lists them all.", edits: true,
    example: json!({"part": "RES-0603-WIDE", "pads": ["1", "2"], "by": ["0.1mm", 0]}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { part: String, by: P, #[serde(flatten)] items: Items }
        let a: A = params("part.item.move", v)?;
        if a.items.symbol() {
            super::footprint::needs_part(&a.part)?;
        }
        let moved = shift(part::edit(s, &a.part)?, &a.items, a.by.pt())?;
        Ok(json!({"moved": moved}))
    });

cmd!(PART_ITEM_REMOVE, "part.item.remove", "Delete Part Items", "Remove several things from an open part in one step. On the footprint: `ids` (pads, silk, courtyard lines, text) and `pads` (names). On the symbol: `pins` (numbers, or {\"pin\": \"1\", \"index\": 0} for one row) and `shapes` (indexes) of unit `unit` (from 1, default 1). part.get lists them all.", edits: true,
    example: json!({"part": "RES-0603-WIDE", "ids": [3]}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { part: String, #[serde(flatten)] items: Items }
        let a: A = params("part.item.remove", v)?;
        if a.items.symbol() {
            super::footprint::needs_part(&a.part)?;
        }
        let p = part::edit(s, &a.part)?;
        let found = a.items.find(p)?;
        if a.items.symbol() {
            part::on_unit(p, a.items.unit, |u| {
                // From the last back, so the places still to go stay right.
                found.pins.iter().rev().for_each(|i| drop(u.pins.remove(*i)));
                found.shapes.iter().rev().for_each(|i| drop(u.remove_shape(*i)));
                Ok(())
            })?;
        }
        p.footprint.items.retain(|i| !found.ids.contains(&i.id.0));
        Ok(json!({"removed": found.pins.len() + found.shapes.len() + found.ids.len(), "items": p.footprint.items.len()}))
    });

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Session;

    fn open() -> (Session, Part) {
        let mut s = crate::session();
        s.run("part.open", json!({"part": "RES-0603", "as": "R"})).unwrap();
        let p = s.editing[0].clone();
        (s, p)
    }

    #[test]
    fn pins_shapes_and_pads_go_together_in_one_step() {
        let (mut s, before) = open();
        // One bad name leaves the rest alone, and nothing named is refused.
        for bad in [json!({"part": "R", "pins": ["1", "9"]}), json!({"part": "R", "pins": ["1"], "shapes": [99]}), json!({"part": "R", "pads": ["1", "9"]}), json!({"part": "R"})] {
            assert!(s.run("part.item.remove", bad).is_err());
            assert_eq!(s.editing[0], before);
        }
        s.run("part.item.remove", json!({"part": "R", "pins": ["1", "2"], "shapes": [0], "pads": ["1"]})).unwrap();
        assert_eq!((s.editing[0].symbol.pins.len(), s.editing[0].symbol.shapes.len()), (0, before.symbol.shapes.len() - 1));
        s.run("edit.undo", json!({})).unwrap();
        assert_eq!(s.editing[0].symbol, before.symbol);
        assert_eq!(s.editing[0].footprint, before.footprint);
    }

    #[test]
    fn pins_shapes_and_pads_move_together_in_one_step() {
        let (mut s, before) = open();
        s.run("part.item.move", json!({"part": "R", "pins": ["1", {"pin": "2", "index": 1}], "shapes": [0], "pads": ["2"], "by": ["50mil", 0]})).unwrap();
        let by = Point { x: 1_270_000, y: 0 };
        let p = &s.editing[0];
        assert!((0..2).all(|i| p.symbol.pins[i].at == before.symbol.pins[i].at + by));
        assert_eq!(p.symbol.shapes[0].bbox().min, before.symbol.shapes[0].bbox().min + by);
        let pad = |p: &Part, n: &str| p.footprint.items.iter().find_map(|i| if let pcb::Kind::Pad(q) = &i.kind { (q.name == n).then_some(q.at) } else { None }).unwrap();
        assert_eq!((pad(p, "1"), pad(p, "2")), (pad(&before, "1"), pad(&before, "2") + by));
        s.run("edit.undo", json!({})).unwrap();
        assert_eq!((&s.editing[0].symbol, &s.editing[0].footprint), (&before.symbol, &before.footprint));
    }
}
