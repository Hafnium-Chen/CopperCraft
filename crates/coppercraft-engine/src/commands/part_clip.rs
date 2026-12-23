//! Copy and paste in the library editors: pins and graphics of a symbol, or pads and graphics of a
//! footprint, within one part or from one open part to another.

use super::part::{self, next_item_id, next_number, pads};
use super::part_items::Items;
use super::{P, part_fp};
use crate::{Command, Error, Result, params};
use coppercraft_model::geom::{Coord, Point, Rect, pt};
use coppercraft_model::{Id, pcb, sch};
use coppercraft_parts::Part;
use serde::Deserialize;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::HashMap;

pub fn all() -> Vec<&'static Command> {
    vec![&PART_ITEM_COPY, &PART_ITEM_PASTE]
}

#[derive(Deserialize)]
struct Clip {
    kind: String,
    at: P,
    #[serde(default)]
    pins: Vec<sch::Pin>,
    #[serde(default)]
    shapes: Vec<sch::Shape>,
    #[serde(default)]
    items: Vec<pcb::Item>,
    cut: Option<Cut>,
}

/// What `part.item.copy` with `cut` notes: the part, and how many of its pins or pads had each
/// number copied. Pasting back keeps a number that is short of them.
#[derive(Deserialize)]
struct Cut {
    part: String,
    had: HashMap<String, usize>,
}

/// How many times each number comes up.
fn tally<'a>(numbers: impl Iterator<Item = &'a str>) -> HashMap<String, usize> {
    numbers.fold(HashMap::new(), |mut out, n| {
        *out.entry(n.to_string()).or_default() += 1;
        out
    })
}

/// The middle of what is copied, on the editor's own grid (50 mil on a symbol, 0.05 mm on a
/// footprint), so that a copy pasted on the grid keeps its pins on it.
fn middle(pins: &[sch::Pin], shapes: &[sch::Shape], items: &[pcb::Item]) -> Point {
    let points = RefCell::new(vec![]);
    let see = |q: Point| {
        points.borrow_mut().push(q);
        q
    };
    points.borrow_mut().extend(pins.iter().flat_map(|p| [p.at, p.hot()]));
    shapes.iter().for_each(|s| s.clone().map(&see, 0.0));
    items.iter().for_each(|i| part_fp::shift_item(&mut i.kind.clone(), &see));
    let mid = points.into_inner().into_iter().collect::<Rect>().centre();
    let grid: Coord = if items.is_empty() { 1_270_000 } else { 50_000 };
    let round = |c: Coord| (c as f64 / grid as f64).round() as Coord * grid;
    pt(round(mid.x), round(mid.y))
}

/// New numbers for pasted pins or pads. One that is free stays; a taken one becomes the next free
/// number, and everything pasted with the same number gets the same new one. A number that was
/// `cut` from here goes back as it was, beside the others that share it.
fn renumber<'a>(taken: impl Iterator<Item = &'a str>, clip: impl Iterator<Item = &'a str>, cut: Option<&Cut>) -> HashMap<String, String> {
    let taken = tally(taken);
    let mut used: Vec<String> = taken.keys().cloned().collect();
    let mut clip: Vec<&str> = clip.filter(|n| !n.is_empty()).collect();
    let new = tally(clip.iter().copied());
    let back = |n: &str| cut.and_then(|c| c.had.get(n)).is_some_and(|had| taken[n] + new[n] <= *had);
    // Lowest first, whatever order they were drawn in: 1, 2, 3 become 4, 5, 6.
    clip.sort_by_key(|n| n.parse::<u64>().unwrap_or(u64::MAX));
    used.extend(clip.iter().map(|n| n.to_string()));
    let mut out = HashMap::new();
    for n in clip {
        if !out.contains_key(n) {
            let new = if taken.contains_key(n) && !back(n) { next_number(used.iter().map(String::as_str)) } else { n.to_string() };
            used.push(new.clone());
            out.insert(n.to_string(), new);
        }
    }
    out
}

fn pad_names(items: &[pcb::Item]) -> impl Iterator<Item = &str> {
    items.iter().filter_map(|i| if let pcb::Kind::Pad(q) = &i.kind { Some(q.name.as_str()) } else { None })
}

/// Put `clip` on `p` with its middle at `at`; what was made, by the names part.item.move takes.
fn insert(p: &mut Part, clip: Clip, at: Point, unit: Option<u32>) -> Result<Value> {
    let by = at - clip.at.pt();
    let cut = clip.cut.as_ref().filter(|c| c.part == p.id);
    if clip.kind == "symbol" {
        let numbers = renumber(p.pins().map(|q| q.number.as_str()), clip.pins.iter().map(|q| q.number.as_str()), cut);
        return part::on_unit(p, unit, |u| {
            let (mut pins, first) = (vec![], u.shapes.len());
            for mut q in clip.pins {
                let new = numbers.get(&q.number).cloned().unwrap_or_default();
                // A pin with no name of its own is named by its number.
                if q.name == q.number {
                    q.name.clone_from(&new);
                }
                (q.number, q.at) = (new, q.at + by);
                pins.push(json!({"pin": q.number, "index": u.pins.len()}));
                u.pins.push(q);
            }
            for mut s in clip.shapes {
                s.map(&|q| q + by, 0.0);
                u.shapes.push(s);
            }
            Ok(json!({"unit": unit.unwrap_or(1), "pins": pins, "shapes": (first..u.shapes.len()).collect::<Vec<_>>()}))
        });
    }
    let there = tally(pads(&p.footprint).map(|q| q.name.as_str()));
    let numbers = renumber(there.keys().flat_map(|n| std::iter::repeat_n(n.as_str(), there[n])), pad_names(&clip.items), cut);
    let (mut names, mut ids) = (vec![], vec![]);
    for mut i in clip.items {
        part_fp::shift_item(&mut i.kind, &|q| q + by);
        i.id = Id(next_item_id(&p.footprint));
        match &mut i.kind {
            pcb::Kind::Pad(q) if !q.name.is_empty() => {
                q.name = numbers.get(&q.name).cloned().unwrap_or_default();
                // A name shared with pads already there would stand for those too.
                if there.contains_key(&q.name) {
                    ids.push(i.id.0);
                } else if !names.contains(&q.name) {
                    names.push(q.name.clone());
                }
            }
            _ => ids.push(i.id.0),
        }
        p.footprint.items.push(i);
    }
    Ok(json!({"pads": names, "ids": ids}))
}

fn clip_of(v: Value) -> Result<Clip> {
    // `part.item.copy`'s whole reply is accepted as well as its `clipboard` field.
    let raw = v.get("clipboard").cloned().unwrap_or(v);
    if !matches!(raw["kind"].as_str(), Some("symbol" | "footprint")) {
        return Err(Error::Refused("this clipboard is not from a symbol or a footprint: copy with part.item.copy (edit.paste takes objects copied from a sheet or a board)".into()));
    }
    params("part.item.paste", raw)
}

/// `p` with `clipboard` pasted at `at`, to draw it under the cursor before the click.
pub fn pasted(mut p: Part, clipboard: &Value, at: Point, unit: u32) -> Part {
    if let Ok(clip) = clip_of(clipboard.clone()) {
        let _ = insert(&mut p, clip, at, Some(unit));
    }
    p
}

cmd!(PART_ITEM_COPY, "part.item.copy", "Copy Part Items", "Copy several things of an open part and return them as a `clipboard` for part.item.paste, on this part or another open one. From the symbol: `pins` (numbers, or {\"pin\": \"1\", \"index\": 0} for one row) and `shapes` (indexes) of unit `unit` (from 1, default 1). Or from the footprint: `pads` (names) and `ids` (any footprint items). part.get lists them all. Nothing in the part changes. To cut, add `cut: true` and take them away with part.item.remove: pasted back on the same part, a pin or pad that shares its number with others keeps it.", edits: false, effect: Reads,
    example: json!({"part": "RES-0603-WIDE", "pads": ["1"]}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { part: String, #[serde(default)] cut: bool, #[serde(flatten)] items: Items }
        let a: A = params("part.item.copy", v)?;
        let mut p = part::open_part(s, &a.part)?.clone();
        let found = a.items.find(&mut p)?;
        if a.items.symbol() && !found.ids.is_empty() {
            return Err(Error::Refused("copy from the symbol (`pins`, `shapes`) or from the footprint (`pads`, `ids`), not both at once".into()));
        }
        let (pins, shapes) = if a.items.symbol() {
            part::on_unit(&mut p, a.items.unit, |u| Ok((found.pins.iter().map(|i| u.pins[*i].clone()).collect::<Vec<_>>(), found.shapes.iter().map(|i| u.shapes[*i].clone()).collect::<Vec<_>>())))?
        } else {
            Default::default()
        };
        let items: Vec<_> = p.footprint.items.iter().filter(|i| found.ids.contains(&i.id.0)).cloned().collect();
        let at = middle(&pins, &shapes, &items);
        let count = pins.len() + shapes.len() + items.len();
        let mut clip = if a.items.symbol() { json!({"kind": "symbol", "at": [at.x, at.y], "pins": pins, "shapes": shapes}) } else { json!({"kind": "footprint", "at": [at.x, at.y], "items": items}) };
        if a.cut {
            let mut had = if a.items.symbol() { tally(p.pins().map(|q| q.number.as_str())) } else { tally(pads(&p.footprint).map(|q| q.name.as_str())) };
            had.retain(|n, _| pins.iter().any(|q| q.number == *n) || pad_names(&items).any(|q| q == n));
            clip["cut"] = json!({"part": p.id, "had": had});
        }
        Ok(json!({"count": count, "clipboard": clip}))
    });

cmd!(PART_ITEM_PASTE, "part.item.paste", "Paste Part Items", "Paste a `clipboard` from part.item.copy on an open part, in one step: on its symbol (unit `unit`, from 1, default 1) or on its footprint, wherever it was copied from. Its middle lands on `at`; or give `offset` [dx, dy] to put it that far from where it was copied. A pin or pad number the part already has becomes the next free number, and a free one is kept, as is one that was cut from this part (`cut` in part.item.copy). The result names what was made, as part.item.move takes it: `pins` and `shapes`, or `pads` and `ids`.", edits: true,
    example: json!({"part": "RES-0603-WIDE", "clipboard": {"kind": "symbol", "at": [0, 0], "shapes": []}, "at": ["400mil", 0]}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { part: String, clipboard: Value, at: Option<P>, offset: Option<P>, unit: Option<u32> }
        let a: A = params("part.item.paste", v)?;
        let clip = clip_of(a.clipboard)?;
        let at = match (a.at, a.offset) {
            (Some(at), None) => at.pt(),
            (None, Some(by)) => clip.at.pt() + by.pt(),
            _ => return Err(Error::Refused("say where it goes: `at` [x, y] for its middle, or `offset` [dx, dy] from where it was copied".into())),
        };
        let p = if clip.kind == "symbol" {
            super::footprint::needs_part(&a.part)?;
            part::edit(s, &a.part)?
        } else {
            part::draw(s, &a.part)?
        };
        insert(p, clip, at, a.unit)
    });

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Session;

    const MIL: Coord = 25_400;

    /// Two resistors open, A and B.
    fn open() -> Session {
        let mut s = crate::session();
        for id in ["A", "B"] {
            s.run("part.open", json!({"part": "RES-0603", "as": id})).unwrap();
        }
        s
    }

    #[test]
    fn copied_pins_and_shapes_take_free_numbers_and_undo_in_one_step() {
        let mut s = open();
        let before = s.editing[0].symbol.clone();
        let clip = s.run("part.item.copy", json!({"part": "A", "pins": ["1", "2"], "shapes": [0]})).unwrap();
        assert_eq!((clip["count"].as_u64(), &s.editing[0].symbol), (Some(3), &before));
        let r = s.run("part.item.paste", json!({"part": "A", "clipboard": clip, "offset": [0, "-500mil"]})).unwrap();
        assert_eq!(r["pins"], json!([{"pin": "3", "index": 2}, {"pin": "4", "index": 3}]));
        let now = &s.editing[0].symbol;
        let by = pt(0, -500 * MIL);
        assert!((0..2).all(|i| now.pins[i + 2].at == before.pins[i].at + by));
        assert_eq!(now.shapes.last().unwrap().bbox().min, before.shapes[0].bbox().min + by);
        assert_eq!((&now.pins[..2], &now.shapes[..before.shapes.len()]), (&before.pins[..], &before.shapes[..]));
        s.run("edit.undo", json!({})).unwrap();
        assert_eq!(s.editing[0].symbol, before);
    }

    #[test]
    fn a_copy_goes_to_another_part_and_keeps_numbers_that_are_free() {
        let mut s = open();
        s.run("part.pin.set", json!({"part": "A", "pin": "2", "number": "9", "name": "9"})).unwrap();
        let clip = s.run("part.item.copy", json!({"part": "A", "pins": ["1", "9"]})).unwrap();
        s.run("part.item.paste", json!({"part": "B", "clipboard": clip["clipboard"], "at": [0, "1000mil"]})).unwrap();
        let numbers: Vec<_> = s.editing[1].symbol.pins.iter().map(|p| p.number.as_str()).collect();
        assert_eq!(numbers, ["1", "2", "10", "9"]);
        assert_eq!(s.editing[0].symbol.pins.len(), 2);
    }

    #[test]
    fn new_numbers_follow_the_old_ones_not_the_drawing_order() {
        let new = renumber(["3", "1", "2"].into_iter(), ["3", "1", "2", "A1"].into_iter(), None);
        assert_eq!(["1", "2", "3", "A1"].map(|n| new[n].as_str()), ["4", "5", "6", "A1"]);
    }

    #[test]
    fn pads_paste_with_free_names_and_new_ids() {
        let mut s = open();
        let before = s.editing[1].footprint.clone();
        let ids: Vec<u64> = before.items.iter().filter(|i| !matches!(i.kind, pcb::Kind::Pad(_))).map(|i| i.id.0).take(1).collect();
        let clip = s.run("part.item.copy", json!({"part": "A", "pads": ["1", "2"], "ids": ids})).unwrap();
        let r = s.run("part.item.paste", json!({"part": "B", "clipboard": clip, "at": [0, "5mm"]})).unwrap();
        assert_eq!((&r["pads"], r["ids"].as_array().unwrap().len()), (&json!(["3", "4"]), 1));
        let now = &s.editing[1].footprint.items;
        assert_eq!(now.len(), before.items.len() + 3);
        let ids: std::collections::HashSet<_> = now.iter().map(|i| i.id.0).collect();
        assert_eq!(ids.len(), now.len(), "every item has an id of its own");
    }

    #[test]
    fn a_cut_pad_or_pin_goes_back_under_the_number_it_shared() {
        let mut s = open();
        for x in 0..3 {
            s.run("part.pad.add", json!({"part": "A", "name": "17", "at": [format!("{x}mm"), "5mm"], "size": ["0.5mm", "0.5mm"]})).unwrap();
        }
        let named = |s: &Session, part: usize| pads(&s.editing[part].footprint).filter(|p| p.name == "17").count();
        let id = s.editing[0].footprint.items.last().unwrap().id.0;
        let copy = |s: &mut Session, cut: bool| s.run("part.item.copy", json!({"part": "A", "ids": [id], "cut": cut})).unwrap();
        let paste = |s: &mut Session, part: &str, clip: &Value| s.run("part.item.paste", json!({"part": part, "clipboard": clip, "at": [0, "8mm"]})).unwrap();
        let (copied, cut) = (copy(&mut s, false), copy(&mut s, true));
        // Still there, it is a duplicate, whatever the clipboard says.
        assert_eq!(paste(&mut s, "A", &cut)["pads"], json!(["18"]));
        s.run("edit.undo", json!({})).unwrap();
        s.run("part.item.remove", json!({"part": "A", "ids": [id]})).unwrap();
        assert_eq!(paste(&mut s, "A", &copied)["pads"], json!(["18"]));
        s.run("edit.undo", json!({})).unwrap();
        let r = paste(&mut s, "A", &cut);
        assert_eq!((named(&s, 0), &r["pads"], r["ids"].as_array().unwrap().len()), (3, &json!([]), 1), "{r}");
        // A second paste of it, and one on a part with a 17 of its own, are duplicates.
        assert_eq!(paste(&mut s, "A", &cut)["pads"], json!(["18"]));
        s.run("part.pad.add", json!({"part": "B", "name": "17", "at": [0, "5mm"], "size": ["0.5mm", "0.5mm"]})).unwrap();
        assert_eq!(paste(&mut s, "B", &cut)["pads"], json!(["18"]));
        assert_eq!(named(&s, 1), 1);

        s.editing[0].symbol.pins[1].number = "1".into();
        let cut = s.run("part.item.copy", json!({"part": "A", "pins": [{"pin": "1", "index": 1}], "cut": true})).unwrap();
        s.run("part.item.remove", json!({"part": "A", "pins": [{"pin": "1", "index": 1}]})).unwrap();
        for new in ["1", "2"] {
            let r = s.run("part.item.paste", json!({"part": "A", "clipboard": cut, "offset": [0, 0]})).unwrap();
            assert_eq!(r["pins"][0]["pin"], new);
        }
    }

    #[test]
    fn a_clipboard_from_a_sheet_and_a_mixed_copy_are_refused() {
        let mut s = open();
        let e = s.run("part.item.paste", json!({"part": "A", "clipboard": {"kind": "sheet", "at": [0, 0]}, "at": [0, 0]})).unwrap_err().to_string();
        assert!(e.contains("part.item.copy"), "{e}");
        assert!(s.run("part.item.copy", json!({"part": "A", "pins": ["1"], "pads": ["1"]})).is_err());
        assert!(s.run("part.item.paste", json!({"part": "A", "clipboard": {"kind": "symbol", "at": [0, 0]}})).is_err());
    }
}
