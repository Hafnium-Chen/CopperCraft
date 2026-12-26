//! The symbol and footprint editor: open a part as a working copy, change its pins, graphics and
//! pads, and save it back to a .cclib. Every edit marks the part Unverified, because what was
//! checked against the datasheet is no longer what is in the file.

use super::{Len, P};
use crate::{Command, Error, Result, Session, params};
use coppercraft_model::geom::{Arc, Coord, Point, Rect, mm, pt};
use coppercraft_model::{Id, Param, pcb, sch};
use coppercraft_parts::Part;
use serde::Deserialize;
use serde_json::{Value, json};

pub fn all() -> Vec<&'static Command> {
    vec![
        &PART_NEW, &PART_OPEN, &PART_CLOSE, &PART_GET, &PART_SET, &PART_SAVE, &PART_PIN_ADD, &PART_PIN_SET, &PART_PINS_SET, &PART_PIN_REMOVE, &PART_SHAPE_ADD, &PART_SHAPE_REMOVE,
        &PART_PAD_ADD, &PART_PAD_ARRAY, &PART_PAD_SET, &PART_PADS_SET, &PART_PAD_REMOVE, &PART_GRAPHIC_ADD, &PART_COURTYARD_FIT, &PART_FOOTPRINT_GENERATE, &PART_SYMBOL_FROM_PINS, &PART_COMPARE_LAND_PATTERN,
        &PART_UNIT_ADD, &PART_UNIT_REMOVE, &PART_PARAM_SET, &PART_PARAM_REMOVE,
    ]
}

/// The open part `id` (part.open or part.new first).
pub fn open_part<'a>(s: &'a mut Session, id: &str) -> Result<&'a mut Part> {
    let names = s.editing.iter().map(|p| p.id.clone()).collect::<Vec<_>>().join(", ");
    s.editing.iter_mut().find(|p| p.id.eq_ignore_ascii_case(id)).ok_or_else(|| {
        Error::Refused(if names.is_empty() { format!("part `{id}` is not open (part.open {{\"part\": \"{id}\"}} first)") } else { format!("part `{id}` is not open; open parts: {names}") })
    })
}

/// The open part, marked Unverified: an edited symbol or footprint has not been checked.
pub(super) fn edit<'a>(s: &'a mut Session, id: &str) -> Result<&'a mut Part> {
    let p = open_part(s, id)?;
    p.verified = None;
    p.checked_against.clear();
    Ok(p)
}

/// The open part, to draw its footprint. A part with none yet starts its own here, named after the
/// part, with a number added when another footprint has that name: sharing it would change that one.
pub(super) fn draw<'a>(s: &'a mut Session, id: &str) -> Result<&'a mut Part> {
    let p = open_part(s, id)?;
    if p.footprint.name.trim().is_empty() {
        let id = p.id.clone();
        let taken = |n: &str| s.library.parts.iter().chain(s.editing.iter().filter(|q| q.id != id)).any(|q| q.footprint.name.eq_ignore_ascii_case(n));
        let name = std::iter::once(id.clone()).chain((2..).map(|k| format!("{id}-{k}"))).find(|n| !taken(n)).expect("a free name");
        open_part(s, &id)?.footprint.name = name;
    }
    edit(s, id)
}

/// Every pin of every unit (the one symbol of an ordinary part).

/// Run `f` on unit `unit` (from 1; 1 for an ordinary part) of an open part's symbol. `symbol` is
/// kept equal to the first unit, as the .cclib format and placing expect.
pub(super) fn on_unit<T>(p: &mut Part, unit: Option<u32>, f: impl FnOnce(&mut sch::Symbol) -> Result<T>) -> Result<T> {
    let n = unit.unwrap_or(1);
    let count = p.unit_count();
    if n == 0 || n > count {
        return Err(Error::Refused(format!("`{}` has {count} unit{} (1 to {count}); add one with part.unit.add", p.id, if count == 1 { "" } else { "s" })));
    }
    if p.units.is_empty() {
        return f(&mut p.symbol);
    }
    let out = f(&mut p.units[n as usize - 1])?;
    p.symbol = p.units[0].clone();
    Ok(out)
}

/// Keep `symbol` equal to the first unit after editing the units.
fn sync(p: &mut Part) {
    if let Some(u) = p.units.first() {
        p.symbol = u.clone();
    }
}

/// A pin side as the angle from the body out to the pin's end: left 180, right 0, top 90, bottom 270.
fn side_angle(side: &str) -> Result<f64> {
    Ok(match side.to_ascii_lowercase().as_str() {
        "left" | "l" | "west" => 180.0,
        "right" | "r" | "east" => 0.0,
        "top" | "up" | "t" | "north" => 90.0,
        "bottom" | "down" | "b" | "south" => 270.0,
        s => return Err(Error::Refused(format!("`{s}` is not a side (use left, right, top or bottom)"))),
    })
}

fn pin_type(t: &str) -> Result<sch::PinType> {
    use sch::PinType::*;
    Ok(match t.to_ascii_lowercase().replace([' ', '-'], "_").as_str() {
        "in" | "input" => Input,
        "out" | "output" => Output,
        "bidir" | "io" | "inout" => Io,
        "power" | "power_in" | "pwr" => Power,
        "power_out" | "power_output" => PowerOutput,
        "passive" | "nc" | "" => Passive,
        "open_collector" | "oc" => OpenCollector,
        "open_emitter" | "oe" => OpenEmitter,
        "hiz" | "hi_z" | "tristate" => HiZ,
        t => return Err(Error::Refused(format!("`{t}` is not a pin type (use in, out, bidir, power, power_out, passive, open_collector, open_emitter or hiz)"))),
    })
}

fn pad_shape(s: &str) -> Result<pcb::PadShape> {
    Ok(match s.to_ascii_lowercase().as_str() {
        "rect" | "rectangle" | "square" => pcb::PadShape::Rect,
        "round" | "circle" | "oval" => pcb::PadShape::Round,
        "octagon" => pcb::PadShape::Octagon,
        "roundrect" | "rounded" => pcb::PadShape::RoundRect(25),
        s => return Err(Error::Refused(format!("`{s}` is not a pad shape (use rect, round, roundrect or octagon)"))),
    })
}

/// A footprint graphics layer by name: silk (top overlay), courtyard (Mechanical 15) and the rest.
pub(super) fn fp_layer(l: &str) -> Result<pcb::Layer> {
    Ok(match l.to_ascii_lowercase().replace([' ', '_', '-', '.'], "").as_str() {
        "silk" | "topsilk" | "topoverlay" | "overlay" => pcb::Layer::TopOverlay,
        "courtyard" | "mechanical15" | "mech15" => pcb::Layer::COURTYARD,
        "assembly" | "mechanical13" | "mech13" => pcb::Layer::Mechanical(13),
        "top" | "toplayer" | "copper" => pcb::Layer::Copper(0),
        "keepout" => pcb::Layer::KeepOut,
        "bottomoverlay" | "bottomsilk" => pcb::Layer::BottomOverlay,
        l if let Some(n) = l.strip_prefix("mechanical").or_else(|| l.strip_prefix("mech")).and_then(|n| n.parse::<u8>().ok()).filter(|n| (1..=32).contains(n)) => pcb::Layer::Mechanical(n),
        l => return Err(Error::Refused(format!("`{l}` is not a footprint layer (use silk, courtyard, assembly, mechanical1 to mechanical32, top or keepout)"))),
    })
}

pub(super) fn next_item_id(f: &pcb::Footprint) -> u64 {
    f.items.iter().map(|i| i.id.0).max().unwrap_or(0) + 1
}

/// Pins with no pad of the same number and named pads with no pin, and the warning that names
/// them (None when they match, or when the part has no pads yet).
fn pin_pad_mismatch(p: &Part) -> (Vec<String>, Vec<String>, Option<String>) {
    let pins: std::collections::BTreeSet<&str> = p.pins().map(|x| x.number.as_str()).collect();
    let names: std::collections::BTreeSet<&str> = pads(&p.footprint).map(|x| x.name.as_str()).filter(|n| !n.is_empty()).collect();
    let order = |v: &mut Vec<String>| v.sort_by_key(|n| (n.parse::<u64>().unwrap_or(u64::MAX), n.clone()));
    let mut no_pad: Vec<String> = pins.iter().filter(|n| !names.contains(*n)).map(|n| n.to_string()).collect();
    let mut no_pin: Vec<String> = names.iter().filter(|n| !pins.contains(*n)).map(|n| n.to_string()).collect();
    order(&mut no_pad);
    order(&mut no_pin);
    let mut said = vec![];
    if !no_pad.is_empty() {
        said.push(format!("pins with no pad: {} (the board has nothing to route them to)", no_pad.join(", ")));
    }
    if !no_pin.is_empty() {
        said.push(format!("pads with no pin: {} (they stay unconnected; renumber the pin or the pad so they match)", no_pin.join(", ")));
    }
    let warning = (!said.is_empty() && !names.is_empty()).then(|| said.join("; "));
    (no_pad, no_pin, warning)
}

pub(super) fn pads(f: &pcb::Footprint) -> impl Iterator<Item = &pcb::Pad> {
    f.items.iter().filter_map(|i| if let pcb::Kind::Pad(p) = &i.kind { Some(p) } else { None })
}

/// The next number after the highest numeric one (pins or pads), as Altium's auto-increment.
pub(super) fn next_number<'a>(names: impl Iterator<Item = &'a str>) -> String {
    next_number_by(names, 1)
}

/// Like [`next_number`] but `step` further on (Altium's Secondary increment); a negative step counts
/// down from the lowest number instead, and never goes below 0.
fn next_number_by<'a>(names: impl Iterator<Item = &'a str>, step: i64) -> String {
    let numbers: Vec<i64> = names.filter_map(|n| n.parse::<i64>().ok()).collect();
    let from = if step < 0 { numbers.iter().min() } else { numbers.iter().max() };
    let next = if numbers.is_empty() { step.abs().max(1) } else { from.copied().unwrap_or(0) + step };
    next.max(0).to_string()
}

fn make_pad(name: String, at: Point, size: Point, shape: Option<&str>, hole: Option<Coord>, angle: f64) -> Result<pcb::Pad> {
    if size.x <= 0 || size.y <= 0 {
        return Err(Error::Refused("pad size must be more than 0 both ways, such as [\"1mm\", \"1.5mm\"]".into()));
    }
    if let Some(h) = hole.filter(|h| *h >= size.x.min(size.y)) {
        return Err(Error::Refused(format!("a {:.2} mm hole does not fit in a {:.2} x {:.2} mm pad; make the pad bigger or the hole smaller", h as f64 / 1e6, size.x as f64 / 1e6, size.y as f64 / 1e6)));
    }
    let shape = match shape {
        Some(s) => pad_shape(s)?,
        None if hole.is_some() => pcb::PadShape::Round,
        None => pcb::PadShape::RoundRect(25),
    };
    Ok(pcb::Pad {
        name,
        at,
        angle,
        layer: if hole.is_some() { pcb::Layer::MultiLayer } else { pcb::Layer::Copper(0) },
        shape,
        size,
        bottom: None,
        mid: None,
        expansion: Default::default(),
        hole: hole.map(|d| pcb::Hole { diameter: d, slot: None, plated: true }),
        net: None,
    })
}

/// A pad's stack beyond its size and hole, as Altium's Pad properties: mask and paste
/// expansions, a slot, the rounded rectangle's corner, plating and a different size on the inner
/// layers and the bottom side (Altium's Top-Middle-Bottom stack).
#[derive(Deserialize, Default)]
struct Stack { mask: Option<Exp>, paste: Option<Exp>, slot: Option<Len>, corner: Option<u8>, plated: Option<bool>, mid_size: Option<P>, mid_shape: Option<String>, bottom_size: Option<P>, bottom_shape: Option<String> }

/// An expansion: a length (negative shrinks), or "rule" to follow the board's rules.
#[derive(Deserialize, Clone)]
#[serde(untagged)]
enum Exp { L(Len), S(String) }

impl Exp {
    fn get(&self, what: &str) -> Result<Option<Coord>> {
        match self {
            Exp::L(l) => Ok(Some(l.0)),
            Exp::S(s) if matches!(s.to_ascii_lowercase().as_str(), "rule" | "rules" | "auto" | "default") => Ok(None),
            Exp::S(s) => Err(Error::Refused(format!("`{s}` is not a {what} expansion: give a length such as \"0.05mm\" (negative shrinks it), or \"rule\" to follow the board rules"))),
        }
    }
}

impl Stack {
    /// Set the given fields on `pad` (`shape` is the one the caller asked for, if any), then check
    /// that the whole stack still fits together.
    fn apply(&self, pad: &mut pcb::Pad, shape: Option<&str>) -> Result<()> {
        if let Some(m) = &self.mask {
            pad.expansion.mask = m.get("solder mask")?;
        }
        if let Some(m) = &self.paste {
            pad.expansion.paste = m.get("paste")?;
        }
        if let Some(c) = self.corner {
            if c > 100 {
                return Err(Error::Refused(format!("a {c}% corner is more than round: give `corner` from 0 (square) to 100 (fully round ends)")));
            }
            if let Some(s) = shape {
                if !matches!(pad_shape(s)?, pcb::PadShape::RoundRect(_)) {
                    return Err(Error::Refused(format!("`corner` rounds a roundrect pad, not a {s} one: give `shape` \"roundrect\" or leave out `corner`")));
                }
            }
            pad.shape = pcb::PadShape::RoundRect(c);
        }
        let name = pad.name.clone();
        let th = |what: &str| Error::Refused(format!("pad {name} has no hole, so it has no {what}: give it a `hole` first"));
        if let Some(pl) = self.plated {
            pad.hole.as_mut().ok_or_else(|| th("plating"))?.plated = pl;
        }
        if let Some(l) = self.slot {
            let h = pad.hole.as_mut().ok_or_else(|| th("slot"))?;
            h.slot = match l.0 {
                l if l <= 0 => None,
                l if l <= h.diameter => return Err(Error::Refused(format!("a slot must be longer than its {:.2} mm hole; give a longer `slot`, or 0 for a round hole", h.diameter as f64 / 1e6))),
                l => Some(l),
            };
        }
        // The inner layers and the bottom side: their own size and shape, or [0, 0] for the top's.
        let top = (pad.shape, pad.size);
        for (what, size, shape, side) in [("inner layers", self.mid_size, &self.mid_shape, &mut pad.mid), ("bottom side", self.bottom_size, &self.bottom_shape, &mut pad.bottom)] {
            if size.is_none() && shape.is_none() {
                continue;
            }
            if pad.hole.is_none() {
                return Err(th(what));
            }
            let (now, z) = side.unwrap_or(top);
            let z = size.map_or(z, P::pt);
            *side = if z.x == 0 && z.y == 0 { None } else { Some((shape.as_deref().map_or(Ok(now), pad_shape)?, z)) };
        }
        if let Some(h) = &pad.hole {
            // A non-plated slot may be the whole pad; a plated one needs copper around its ends.
            let long = pad.size.x.max(pad.size.y);
            if let Some(l) = h.slot.filter(|l| *l > long || (h.plated && *l == long)) {
                return Err(Error::Refused(format!("a {:.2} mm slot does not fit in pad {name}; make the pad longer or the slot shorter", l as f64 / 1e6)));
            }
            for (what, key, side) in [("inner layers", "mid_size", pad.mid), ("bottom side", "bottom_size", pad.bottom)] {
                if side.is_some_and(|(_, z)| h.diameter >= z.x.min(z.y)) {
                    return Err(Error::Refused(format!("pad {name}'s {what} must be bigger than its {:.2} mm hole both ways; give a larger `{key}`, or [0, 0] for the same as the top", h.diameter as f64 / 1e6)));
                }
            }
        }
        Ok(())
    }
}

/// A radius as one length (round) or [x, y] (an ellipse, a corner).
#[derive(Deserialize, Clone, Copy)]
#[serde(untagged)]
enum Radius {
    One(Len),
    Two(P),
}

impl Radius {
    /// The radius as [x, y]; both must be more than 0.
    fn xy(self, what: &str) -> Result<Point> {
        let r = match self {
            Radius::One(l) => pt(l.0, l.0),
            Radius::Two(p) => p.pt(),
        };
        if r.x <= 0 || r.y <= 0 {
            return Err(Error::Refused(format!("`{what}` must be more than 0, such as \"50mil\" or [\"80mil\", \"40mil\"]")));
        }
        Ok(r)
    }
}

pub(super) fn summary(p: &Part) -> Value {
    json!({"part": p.id, "pins": p.pins().count(), "units": p.unit_count(), "shapes": p.symbol.shapes.len(), "pads": pads(&p.footprint).count(), "footprint": p.footprint.name, "verified": p.trust().label()})
}

cmd!(PART_NEW, "part.new", "New Component", "Start a new, empty part in the symbol and footprint editor. It has no footprint. Add pins (part.pin.add) and body graphics (part.shape.add), then choose a footprint from the library (part.footprint.use), generate one from the datasheet (part.footprint.generate) or draw one (part.pad.add, part.pad.array), then part.save. It can be saved and placed without one; Update PCB leaves it off the board until it has one.", edits: true,
    example: json!({"id": "MY-SENSOR", "prefix": "U", "description": "Humidity sensor"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { id: String, #[serde(default)] prefix: Option<String>, #[serde(default)] description: String, #[serde(default)] mpn: String }
        let a: A = params("part.new", v)?;
        let id = a.id.trim().to_string();
        if id.is_empty() || id.contains(['/', '\\']) || super::footprint::is_footprint(&id) {
            return Err(Error::Refused("give the part an `id` without slashes (or a `footprint:` in front), such as \"MY-SENSOR\"".into()));
        }
        if s.editing.iter().any(|p| p.id.eq_ignore_ascii_case(&id)) || s.library.get(&id).is_some() {
            return Err(Error::Refused(format!("a part `{id}` already exists; part.open it to edit it, or choose another id")));
        }
        let part = Part {
            id: id.clone(),
            mpn: a.mpn,
            prefix: a.prefix.unwrap_or_else(|| "U".into()),
            description: a.description,
            ..Default::default()
        };
        let out = summary(&part);
        s.editing.push(part);
        Ok(out)
    });

cmd!(PART_OPEN, "part.open", "Edit Component", "Open a part in the symbol and footprint editor: a library part by id (`part`), or a part inside a .cclib file (`path`, with `part` naming it unless the file holds one). A built-in part opens as an editable copy named `as` (default <id>-EDIT), since built-ins cannot change; when <id>-EDIT was saved before, that copy opens in place (`existing_copy_of`), so its edits are kept. A project part is edited in place. Nothing changes until part.save.", edits: true,
    example: json!({"part": "RES-0603", "as": "RES-0603-WIDE"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { part: Option<String>, path: Option<std::path::PathBuf>, #[serde(rename = "as")] new_id: Option<String> }
        let a: A = params("part.open", v)?;
        let builtin = |s: &Session, id: &String| !s.project_parts.contains(id) && !s.pinned.contains_key(id);
        // A built-in already edited: its saved copy, not a fresh one whose save would replace it.
        let edited = a.part.as_deref().filter(|_| a.path.is_none() && a.new_id.is_none()).and_then(|id| s.library.get(id)).filter(|p| builtin(s, &p.id))
            .and_then(|p| Some((p.id.clone(), s.library.get(&format!("{}-EDIT", p.id))?.id.clone())));
        let mut part = match (&a.part, &a.path) {
            (id, Some(path)) => {
                let mut all = coppercraft_parts::cclib::load(path).map_err(|e| Error::Refused(format!("cannot read {}: {e}", path.display())))?;
                let at = match id {
                    Some(id) => all.iter().position(|p| p.id.eq_ignore_ascii_case(id)).ok_or_else(|| Error::Refused(format!("{} has no part `{id}` (it has: {})", path.display(), all.iter().map(|p| p.id.as_str()).collect::<Vec<_>>().join(", "))))?,
                    None if all.len() == 1 => 0,
                    None => return Err(Error::Refused(format!("{} holds {} parts; say which with `part` ({})", path.display(), all.len(), all.iter().take(8).map(|p| p.id.as_str()).collect::<Vec<_>>().join(", ")))),
                };
                let p = all.swap_remove(at);
                s.record_part_file(&p.id, path);
                p
            }
            (Some(id), None) => s.library.get(edited.as_ref().map_or(id, |e| &e.1)).cloned().ok_or_else(|| Error::Refused(format!("no part `{id}` in the library (try library.search)")))?,
            (None, None) => return Err(Error::Refused("give `part` (a library id) or `path` (a .cclib file)".into())),
        };
        let pinned = (a.path.is_none() && !s.project_parts.contains(&part.id)).then(|| s.pinned.get(&part.id).cloned()).flatten();
        if let Some((_, file)) = &pinned {
            s.record_part_file(&part.id, file);
        }
        let builtin = a.path.is_none() && edited.is_none() && builtin(s, &part.id);
        if let Some(id) = a.new_id.clone().or_else(|| builtin.then(|| format!("{}-EDIT", part.id))) {
            if s.library.get(&id).is_some() && a.new_id.is_some() {
                return Err(Error::Refused(format!("the library already has `{id}`; pick another `as`")));
            }
            if builtin {
                s.copied_from.insert(id.clone(), part.id.clone());
            }
            part.id = id;
        }
        if let Some(open) = s.editing.iter().find(|p| p.id.eq_ignore_ascii_case(&part.id)) {
            return Ok(json!({"part": open.id, "already_open": true}));
        }
        if let Some(path) = &a.path {
            s.record_part_file(&part.id, path);
        }
        let mut out = summary(&part);
        out["copy"] = json!(builtin);
        if let Some((from, id)) = edited {
            out["note"] = json!(format!("{from} is a built-in part and the library already has your edited copy {id}, so that copy is open; give `as` to start another"));
            out["existing_copy_of"] = json!(from);
        }
        s.record_saved_part(&part);
        s.editing.push(part);
        Ok(out)
    });

cmd!(PART_CLOSE, "part.close", "Close Component", "Close a part in the editor without saving it (part.save first to keep the changes).", edits: true,
    example: json!({"part": "RES-0603-WIDE"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { part: String }
        let a: A = params("part.close", v)?;
        let id = open_part(s, &a.part)?.id.clone();
        s.editing.retain(|p| p.id != id);
        crate::autosave::parts_changed(s);
        Ok(json!({"closed": id}))
    });

cmd!(PART_GET, "part.get", "Component Details", "An open part as JSON: its pins, symbol shapes, pads and footprint items with their ids, to refer to in part.pin.set, part.pad.set and part.item.remove.", edits: false, effect: Reads,
    example: json!({"part": "RES-0603-WIDE"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { part: String }
        let a: A = params("part.get", v)?;
        let p = open_part(s, &a.part)?;
        Ok(serde_json::to_value(&*p).unwrap_or_default())
    });

cmd!(PART_SET, "part.set", "Component Properties", "Change an open part's fields: `id` (renames it), `prefix` (R, C, U), `value`, `mpn`, `manufacturer`, `description`, `datasheet`, `footprint` (a new name for this part's footprint, which then is its own copy; footprint.rename renames the one in the library for every part). Only the fields you give change.", edits: true,
    example: json!({"part": "RES-0603-WIDE", "description": "Resistor, 0603, wide pads", "value": "10k"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { part: String, id: Option<String>, prefix: Option<String>, value: Option<String>, mpn: Option<String>, manufacturer: Option<String>, description: Option<String>, datasheet: Option<String>, footprint: Option<String> }
        let a: A = params("part.set", v)?;
        super::footprint::needs_part(&a.part)?;
        if let Some(id) = &a.id
            && (s.library.get(id).is_some() || s.editing.iter().any(|p| p.id.eq_ignore_ascii_case(id)))
        {
            return Err(Error::Refused(format!("a part `{id}` already exists; choose another id")));
        }
        if a.id.as_deref().is_some_and(super::footprint::is_footprint) {
            return Err(Error::Refused("a part's id cannot start with `footprint:`, which names a footprint on its own; choose another id".into()));
        }
        if let Some(name) = &a.footprint {
            let p = open_part(s, &a.part)?;
            if p.symbol_only() {
                return Err(Error::Refused(format!("`{}` has no footprint to rename: choose one with part.footprint.use {{\"part\": \"{}\", \"from\": a footprint or part from library.search}}, generate one with part.footprint.generate, or draw one with part.pad.add", p.id, p.id)));
            }
            if name.trim().is_empty() {
                return Err(Error::Refused(format!("give `{}`'s footprint a name; it is {} now", p.id, p.footprint.name)));
            }
        }
        let p = edit(s, &a.part)?;
        for (f, v) in [(&mut p.prefix, a.prefix), (&mut p.mpn, a.mpn), (&mut p.manufacturer, a.manufacturer), (&mut p.description, a.description), (&mut p.datasheet, a.datasheet), (&mut p.footprint.name, a.footprint)] {
            if let Some(v) = v {
                *f = v;
            }
        }
        if let Some(v) = a.value {
            match p.params.iter_mut().find(|q| q.name.eq_ignore_ascii_case("Value")) {
                Some(q) => q.value = v,
                None => p.params.push(Param { name: "Value".into(), value: v }),
            }
        }
        if let Some(id) = a.id {
            let old = std::mem::replace(&mut p.id, id.clone());
            let out = summary(p);
            if let Some(from) = s.copied_from.get(&old).cloned() {
                s.copied_from.insert(id, from);
            }
            return Ok(out);
        }
        Ok(summary(p))
    });

/// Parameter names that are fields of the part itself: setting one sets the field, so the part
/// has one MPN, not a field and a parameter that disagree.
fn field_of<'a>(p: &'a mut Part, name: &str) -> Option<&'a mut String> {
    match name.to_ascii_lowercase().replace([' ', '_'], "").as_str() {
        "mpn" | "manufacturerpartnumber" => Some(&mut p.mpn),
        "manufacturer" => Some(&mut p.manufacturer),
        _ => None,
    }
}

fn params_json(p: &Part) -> Value {
    json!(p.params.iter().map(|q| json!({"name": q.name, "value": q.value})).collect::<Vec<_>>())
}

cmd!(PART_PARAM_SET, "part.param.set", "Component Parameter", "Set a parameter on an open part, as the component Parameters list does: `name` and `value` (\"Tolerance\": \"1%\", \"Voltage\": \"50V\", \"Package\": \"0603\"), or `params` as an object of several. Placed copies of the part carry its parameters. A name that is a field of the part (MPN, Manufacturer) sets that field, so the part keeps one MPN; changing one of those turns the part Unverified. An existing name (any case) changes in place; an empty `value` is allowed and keeps the name. part.get lists them, part.param.remove removes one.", edits: true,
    example: json!({"part": "RES-0603-WIDE", "name": "Tolerance", "value": "1%"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { part: String, name: Option<String>, value: Option<String>, params: Option<std::collections::BTreeMap<String, String>> }
        let a: A = params("part.param.set", v)?;
        super::footprint::needs_part(&a.part)?;
        let mut pairs: Vec<(String, String)> = a.params.unwrap_or_default().into_iter().collect();
        match (a.name, a.value) {
            (Some(n), Some(v)) => pairs.push((n, v)),
            (None, None) => {}
            _ => return Err(Error::Refused("give both `name` and `value`, or `params` as an object of name: value".into())),
        }
        if pairs.is_empty() {
            return Err(Error::Refused("nothing to set: give `name` and `value`, or `params` as an object of name: value".into()));
        }
        if let Some((n, _)) = pairs.iter().find(|(n, _)| n.trim().is_empty()) {
            return Err(Error::Refused(format!("a parameter needs a name (got \"{n}\")")));
        }
        let p = open_part(s, &a.part)?;
        let mut changed_field = false;
        for (name, value) in pairs {
            let name = name.trim().to_string();
            if let Some(f) = field_of(p, &name) {
                *f = value;
                changed_field = true;
            } else {
                match p.params.iter_mut().find(|q| q.name.eq_ignore_ascii_case(&name)) {
                    Some(q) => q.value = value,
                    None => p.params.push(Param { name, value }),
                }
            }
        }
        if changed_field {
            p.verified = None;
            p.checked_against.clear();
        }
        let mut out = summary(p);
        out["params"] = params_json(p);
        Ok(out)
    });

cmd!(PART_PARAM_REMOVE, "part.param.remove", "Remove Component Parameter", "Remove a parameter (`name`, any case) from an open part. Refuses and lists the names the part has when there is no such parameter.", edits: true,
    example: json!({"part": "RES-0603-WIDE", "name": "Tolerance"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { part: String, name: String }
        let a: A = params("part.param.remove", v)?;
        super::footprint::needs_part(&a.part)?;
        let p = open_part(s, &a.part)?;
        let Some(i) = p.params.iter().position(|q| q.name.eq_ignore_ascii_case(a.name.trim())) else {
            let names: Vec<&str> = p.params.iter().map(|q| q.name.as_str()).collect();
            return Err(Error::Refused(format!("`{}` has no parameter `{}`; it has: {}", p.id, a.name, if names.is_empty() { "none (add one with part.param.set)".to_string() } else { names.join(", ") })));
        };
        p.params.remove(i);
        let mut out = summary(p);
        out["params"] = params_json(p);
        Ok(out)
    });

cmd!(PART_SAVE, "part.save", "Save Component", "Save an open part into a .cclib library: the file it was opened from, `path` if given, or the project's own library (<project>.cclib). The library then holds the saved version, so the next sch.place.part uses it. Edited parts are saved Unverified. Other parts in that library naming the same footprint share it, so they take the saved footprint too and turn Unverified (`shared_updated`, open ones included unless their own footprint has edits; part.footprint.users lists them first, and part.footprint.copy keeps the change to this part). A footprint this part no longer uses stays in the library for other parts (`left_in_library`; footprint.delete removes it). Components already placed keep their copy until pcb.tools.update_footprint_from_library. Refuses when saving would give that file a second part with the same MPN (the library would hold one component twice; `allow_duplicate_mpn: true` saves anyway, for variants such as two packages under one MPN). Re-saving a part that already shared its MPN there, and a match in another library, only warn (`duplicate_mpn`).", edits: false, effect: Files,
    example: json!({"part": "RES-0603-WIDE"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { part: String, path: Option<std::path::PathBuf>, #[serde(default)] allow_duplicate_mpn: bool }
        let a: A = params("part.save", v)?;
        let part = open_part(s, &a.part)?.clone();
        if super::footprint::is_footprint(&part.id) {
            return super::footprint::save(s, &part.id, false);
        }
        if part.pins().next().is_none() {
            return Err(Error::Refused(format!("`{}` has no pins; add some with part.pin.add before saving", part.id)));
        }
        if let Some(n) = part.units.iter().position(|u| u.pins.is_empty()) {
            return Err(Error::Refused(format!("unit {} of `{}` has no pins; add some (part.pin.add with \"unit\": {}) or remove it (part.unit.remove)", n + 1, part.id, n + 1)));
        }
        let (missing, _, mismatch) = pin_pad_mismatch(&part);
        let path = match a.path.or_else(|| s.part_files.get(&part.id).cloned()) {
            Some(p) => p,
            None => s.project_lib_path().ok_or_else(|| Error::Refused("save the project first (project.save {\"path\": \"design.ccprj\"}), or give `path` (a .cclib file); parts are kept in <project>.cclib beside the project".into()))?,
        };
        if path.extension().is_none_or(|e| e != coppercraft_parts::cclib::EXT) {
            return Err(Error::Refused(format!("`path` is a library file ending in .cclib, not {}", path.display())));
        }
        let same_mpn = |q: &Part| !part.mpn.trim().is_empty() && !q.id.eq_ignore_ascii_case(&part.id) && q.mpn.trim().eq_ignore_ascii_case(part.mpn.trim());
        let on_disk = if path.exists() { coppercraft_parts::cclib::load(&path).unwrap_or_default() } else { vec![] };
        let in_file: Vec<String> = on_disk.iter().filter(|q| same_mpn(q)).map(|q| q.id.clone()).collect();
        // A part already in the file under this MPN adds no duplicate when saved again (a library
        // from elsewhere may hold variants): warn then, and refuse only a new one.
        let had_mpn = on_disk.iter().any(|q| q.id.eq_ignore_ascii_case(&part.id) && q.mpn.trim().eq_ignore_ascii_case(part.mpn.trim()));
        if let Some(other) = in_file.first().filter(|_| !a.allow_duplicate_mpn && !had_mpn) {
            return Err(Error::Refused(format!("`{}` and `{other}` in {} both have MPN {}: they are the same component. Place or edit `{other}` instead, give `{}` its own MPN (part.set), or save both anyway with \"allow_duplicate_mpn\": true", part.id, path.display(), part.mpn, part.id)));
        }
        let mut elsewhere: Vec<String> = s.library.parts.iter().filter(|q| same_mpn(q) && !in_file.contains(&q.id)).map(|q| q.id.clone()).collect();
        if had_mpn {
            elsewhere.extend(in_file.iter().cloned());
        }
        let pinned = super::libs::pinned_write_destination(s, &path)?;
        // Parts in the file that name the same footprint share it: they take this copy too.
        let mut shared = super::part_fp::sharing(&path, &part.id, &part.footprint.name);
        shared.retain(|q| q.footprint != part.footprint);
        // Those open with the footprint as the file had it follow; one with its own edits keeps them.
        let follow: Vec<usize> = super::footprint::open_from(s, &path).into_iter().filter(|&i| shared.iter().any(|q| q.id == s.editing[i].id && q.footprint == s.editing[i].footprint)).collect();
        for q in &mut shared {
            q.footprint = part.footprint.clone();
            q.verified = None;
            q.checked_against.clear();
        }
        let left = super::footprint::write_part(&path, &part, &shared)?;
        if pinned.is_some() || super::libs::is_added_file(s, &path) {
            // Edited in place in an added library or a pinned library's checkout: reload it, and commit there to review the change.
            s.load_project_parts();
        } else {
            s.add_project_part(part.clone());
            let listed: Vec<_> = shared.iter().filter(|q| s.project_parts.contains(&q.id)).cloned().collect();
            for q in listed {
                s.add_project_part(q);
            }
            s.set_project_footprints(&path);
        }
        s.record_part_file(&part.id, &path);
        let mut out = summary(&part);
        out["path"] = json!(path);
        if let Some(lib) = pinned {
            out["library"] = json!(lib);
            out["review"] = json!(format!("git -C {} diff, then commit and push to share the change", path.parent().map(|d| d.display().to_string()).unwrap_or_default()));
        }
        if !shared.is_empty() {
            out["shared_updated"] = json!(shared.iter().map(|q| &q.id).collect::<Vec<_>>());
        }
        if let Some(name) = left {
            out["left_in_library"] = json!(name);
        }
        if !elsewhere.is_empty() {
            out["duplicate_mpn"] = json!(format!("MPN {} is also the MPN of {} in the library; search for it (library.search) before placing, so one component is not two parts", part.mpn, elsewhere.join(", ")));
        }
        if part.symbol_only() {
            out["warning"] = json!(format!("{} has no footprint, so Update PCB leaves it off the board; choose one with part.footprint.use {{\"part\": \"{}\", \"from\": a footprint or part from library.search}}, generate one with part.footprint.generate, or draw one with part.pad.add, then save again", part.id, part.id));
        } else if let Some(w) = mismatch {
            out["warning"] = json!(w);
        } else if !missing.is_empty() {
            out["warning"] = json!(format!("pins with no pad: {} (add pads, or the board will have nothing to route them to)", missing.join(", ")));
        }
        s.record_saved_part(&part);
        for i in super::footprint::open_from(s, &path) {
            if let Some(affected) = shared.iter().find(|q| q.id == s.editing[i].id) {
                s.record_saved_part(affected);
            }
        }
        for i in follow {
            let open = &mut s.editing[i];
            open.footprint = part.footprint.clone();
            open.verified = None;
            open.checked_against.clear();
        }
        crate::autosave::parts_changed(s);
        Ok(out)
    });

/// Save every open part with unsaved edits; returns their ids.
pub fn save_open(s: &mut crate::Session) -> Result<Vec<String>> {
    let ids: Vec<String> = s.unsaved_parts().iter().map(|p| p.id.clone()).collect();
    save_for_tab_close(s, &ids.iter().cloned().collect())?;
    Ok(ids)
}

/// Save the parts selected by the tab close prompt. A symbol-only save must not
/// write an older version of a shared footprint over another selected part.
pub fn save_for_tab_close(s: &mut crate::Session, ids: &std::collections::BTreeSet<String>) -> Result<()> {
    if ids.is_empty() {
        return Ok(());
    }
    let changes = s.part_changes();
    let identity = |path: &std::path::Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let mut saves = Vec::new();
    for (i, part) in s.editing.iter().enumerate().filter(|(_, part)| ids.contains(&part.id)) {
        let path = super::part_fp::save_path(s, &part.id).ok_or_else(|| Error::Refused(format!("Save the project before saving {} to its project library", part.id)))?;
        let footprint_changed = changes.get(i).is_some_and(|&(_, footprint)| footprint);
        saves.push((part.clone(), identity(&path), path, footprint_changed));
    }
    for (i, (part, path, _, _)) in saves.iter().enumerate().filter(|(_, (_, _, _, changed))| *changed) {
        if let Some((other, ..)) = saves[i + 1..].iter().find(|(other, other_path, _, changed)| {
            *changed && path == other_path && !part.footprint.name.is_empty()
                && part.footprint.name.eq_ignore_ascii_case(&other.footprint.name) && part.footprint != other.footprint
        }) {
            return Err(Error::Refused(format!("{} and {} have different edits to shared footprint {}. Save one version or rename a footprint first", part.id, other.id, part.footprint.name)));
        }
    }
    saves.sort_by_key(|(_, _, _, changed)| *changed);
    for (part, _, path, _) in saves {
        s.run("part.save", json!({ "part": part.id, "path": path })).map_err(|e| {
            let e = e.to_string();
            Error::Refused(if e.contains(&part.id) { e } else { format!("{}: {e}", part.id) })
        })?;
    }
    Ok(())
}

// ---- symbol

cmd!(PART_PIN_ADD, "part.pin.add", "Place Pin", "Add a pin to an open part's symbol. `at` is the electrical end where wires connect; `side` (left, right, top, bottom) or `angle` says which way the pin points out of the body (0 right, 90 up, 180 left, 270 down). `number` defaults to the next free number (`increment`, default 1, is the step from the highest pin number; negative counts down from the lowest); `type` is in, out, bidir, power, passive (default), open_collector, open_emitter or hiz; `length` defaults to 200 mil; `hidden` hides a pin (such as a supply pin joined by name). `unit` (from 1) puts it on that unit of a multi-unit part.", edits: true,
    example: json!({"part": "RES-0603-WIDE", "at": ["-300mil", "0mil"], "side": "left", "name": "A", "type": "passive"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { part: String, at: P, angle: Option<f64>, side: Option<String>, number: Option<String>, #[serde(default)] name: String, #[serde(rename = "type", default)] kind: String, length: Option<Len>, #[serde(default)] hidden: bool, unit: Option<u32>, increment: Option<i64> }
        let a: A = params("part.pin.add", v)?;
        super::footprint::needs_part(&a.part)?;
        let electrical = pin_type(&a.kind)?;
        let angle = match (&a.side, a.angle) {
            (Some(side), None) => side_angle(side)?,
            (None, angle) => angle.unwrap_or(0.0),
            (Some(_), Some(_)) => return Err(Error::Refused("give `side` or `angle`, not both".into())),
        };
        let p = edit(s, &a.part)?;
        let number = a.number.unwrap_or_else(|| next_number_by(p.pins().map(|p| p.number.as_str()), a.increment.unwrap_or(1)));
        if p.pins().any(|q| q.number == number) {
            return Err(Error::Refused(format!("`{}` already has pin {number}; give another `number` or change that pin with part.pin.set", p.id)));
        }
        let length = a.length.map_or(coppercraft_parts::pintable::PIN_LENGTH, |l| l.0);
        if length <= 0 {
            return Err(Error::Refused("a pin's `length` must be more than 0, such as \"200mil\"".into()));
        }
        let hot = a.at.pt();
        // The pin is stored by its body end, `length` back from the electrical end.
        let at = Point::polar(hot, length, angle + 180.0);
        let name = if a.name.is_empty() { number.clone() } else { a.name };
        let pin = sch::Pin { number: number.clone(), name, at, length, angle: angle.rem_euclid(360.0), electrical, hidden: a.hidden, hide_number: false, hide_name: false, part: 0, number_size: 0, name_size: 0, hidden_net: None, no_connect: false, own_name: None };
        let index = on_unit(p, a.unit, |u| {
            let index = u.pins.len();
            u.pins.push(pin);
            Ok(index)
        })?;
        Ok(json!({"pin": number, "pins": p.pins().count(), "unit": a.unit.unwrap_or(1), "index": index}))
    });

/// The index of a pin in one unit. A table row supplies both its index and expected number.
pub(super) fn pin_row(symbol: &sch::Symbol, number: &str, index: Option<usize>) -> Option<usize> {
    match index {
        Some(index) => symbol.pins.get(index).filter(|pin| pin.number == number).map(|_| index),
        None => symbol.pins.iter().position(|pin| pin.number == number),
    }
}

/// The fields part.pin.set and part.pins.set change on one pin; unset ones stay as they are.
#[derive(Deserialize, Default, Clone)]
struct PinChange { number: Option<String>, name: Option<String>, #[serde(rename = "type")] kind: Option<String>, at: Option<P>, angle: Option<f64>, side: Option<String>, length: Option<Len>, hidden: Option<bool>, show_name: Option<bool>, show_number: Option<bool> }

impl PinChange {
    /// The fields `row` gives, over these.
    fn over(&self, row: PinChange) -> PinChange {
        let s = self.clone();
        PinChange { number: row.number.or(s.number), name: row.name.or(s.name), kind: row.kind.or(s.kind), at: row.at.or(s.at), angle: row.angle.or(s.angle), side: row.side.or(s.side), length: row.length.or(s.length), hidden: row.hidden.or(s.hidden), show_name: row.show_name.or(s.show_name), show_number: row.show_number.or(s.show_number) }
    }
}

/// Change pin `pin` of `p` (on `unit`, at row `index` when given); the pin's number afterwards.
fn set_pin(p: &mut Part, pin: &str, unit: Option<u32>, index: Option<usize>, mut a: PinChange) -> Result<String> {
    let electrical = a.kind.as_deref().map(pin_type).transpose()?;
    if let Some(angle) = a.side.as_deref().map(side_angle).transpose()? {
        a.angle = Some(angle);
    }
    if let Some(n) = &a.number
        && n != pin
        && p.pins().any(|q| q.number == *n)
    {
        return Err(Error::Refused(format!("`{}` already has pin {n}", p.id)));
    }
    if a.length.is_some_and(|l| l.0 <= 0) {
        return Err(Error::Refused(format!("pin {pin}'s `length` must be more than 0, such as \"200mil\"")));
    }
    let id = p.id.clone();
    if index.is_some() && unit.is_none() {
        return Err(Error::Refused("give a unit when selecting a pin by index".into()));
    }
    let unit = unit.unwrap_or_else(|| p.units.iter().position(|unit| pin_row(unit, pin, None).is_some()).map_or(1, |i| i as u32 + 1));
    on_unit(p, Some(unit), |symbol| {
        let index = pin_row(symbol, pin, index).ok_or_else(|| Error::Refused(format!("{id} has no matching pin {pin} on unit {unit}")))?;
        let pin = &mut symbol.pins[index];
        // Keep the electrical end still unless `at` moves it.
        let hot = a.at.map_or(pin.hot(), P::pt);
        let out = a.angle.unwrap_or(pin.angle);
        if let Some(l) = a.length {
            pin.length = l.0;
        }
        if a.at.is_some() || a.angle.is_some() || a.length.is_some() {
            pin.angle = out.rem_euclid(360.0);
            pin.at = Point::polar(hot, pin.length, out + 180.0);
        }
        if let Some(n) = a.number {
            pin.number = n;
        }
        if let Some(n) = a.name {
            pin.name = n;
        }
        if let Some(e) = electrical {
            pin.electrical = e;
        }
        if let Some(h) = a.hidden {
            pin.hidden = h;
        }
        if let Some(show) = a.show_name {
            pin.hide_name = !show;
        }
        if let Some(show) = a.show_number {
            pin.hide_number = !show;
        }
        Ok(pin.number.clone())
    })
}

cmd!(PART_PIN_SET, "part.pin.set", "Pin Properties", "Change one pin of an open part, found by its number (`pin`) on any unit: `number`, `name`, `type`, `at` (the electrical end), `side` (left, right, top, bottom) or `angle`, `length`, `hidden`, and `show_name` and `show_number` (false leaves that text off the drawing). Supply a 1-based unit and optional 0-based index to address a specific pin row. Only the fields you give change. part.pins.set changes several pins in one step.", edits: true,
    example: json!({"part": "RES-0603-WIDE", "pin": "1", "name": "A", "type": "passive"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { part: String, pin: String, unit: Option<u32>, index: Option<usize>, #[serde(flatten)] change: PinChange }
        let a: A = params("part.pin.set", v)?;
        super::footprint::needs_part(&a.part)?;
        let p = edit(s, &a.part)?;
        let number = set_pin(p, &a.pin, a.unit, a.index, a.change)?;
        Ok(json!({"pin": number}))
    });

cmd!(PART_PINS_SET, "part.pins.set", "Edit Pins", "Change several pins of an open part in one step, as editing many rows of a pin table at once. `pins` lists them: a pin number (\"3\"), or an object {\"pin\": \"3\"} with that pin's own new fields and, for one row of a multi-unit part, `unit` and `index`. Fields given beside `pins` (`name`, `type`, `side` or `angle`, `length`, `hidden`, `show_name`, `show_number`) go to every pin listed, and a pin's own fields win. A pin's `number` is changed in its own object only, since two pins cannot share one. If any pin is refused, nothing changes.", edits: true,
    example: json!({"part": "RES-0603-WIDE", "pins": ["1", {"pin": "2", "name": "B"}], "type": "passive", "length": "200mil"}),
    run: |s, v| {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Row { Number(String), One { pin: String, unit: Option<u32>, index: Option<usize>, #[serde(flatten)] change: PinChange } }
        #[derive(Deserialize)]
        struct A { part: String, pins: Vec<Row>, #[serde(flatten)] all: PinChange }
        let a: A = params("part.pins.set", v)?;
        super::footprint::needs_part(&a.part)?;
        if a.pins.is_empty() {
            return Err(Error::Refused("`pins` is empty: list the pins to change, such as [\"1\", \"2\"] (part.get shows them)".into()));
        }
        if a.all.number.is_some() || a.all.at.is_some() {
            return Err(Error::Refused(format!("`{}` beside `pins` would give every pin the same one: put it in that pin's own object, such as {{\"pin\": \"1\", \"number\": \"A1\"}}", if a.all.number.is_some() { "number" } else { "at" })));
        }
        let p = edit(s, &a.part)?;
        let mut done = vec![];
        for row in a.pins {
            let (pin, unit, index, change) = match row {
                Row::Number(pin) => (pin, None, None, a.all.clone()),
                Row::One { pin, unit, index, change } => (pin, unit, index, a.all.over(change)),
            };
            done.push(set_pin(p, &pin, unit, index, change)?);
        }
        Ok(json!({"pins": done}))
    });

cmd!(PART_PIN_REMOVE, "part.pin.remove", "Delete Pin", "Remove a pin from an open part. Give the pin number and a 1-based unit and optional 0-based index for a specific row. Without a unit, remove that pin number from all units.", edits: true,
    example: json!({"part": "RES-0603-WIDE", "pin": "2"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { part: String, pin: String, unit: Option<u32>, index: Option<usize> }
        let a: A = params("part.pin.remove", v)?;
        super::footprint::needs_part(&a.part)?;
        let p = edit(s, &a.part)?;
        if let Some(unit) = a.unit {
            let id = p.id.clone();
            on_unit(p, Some(unit), |symbol| {
                let index = pin_row(symbol, &a.pin, a.index).ok_or_else(|| Error::Refused(format!("{id} has no matching pin {} on unit {unit}", a.pin)))?;
                symbol.pins.remove(index);
                Ok(())
            })?;
        } else {
            if a.index.is_some() {
                return Err(Error::Refused("give a unit when selecting a pin by index".into()));
            }
            let n = p.pins().count();
            let units = if p.units.is_empty() { std::slice::from_mut(&mut p.symbol) } else { &mut p.units[..] };
            units.iter_mut().for_each(|u| u.pins.retain(|q| q.number != a.pin));
            sync(p);
            if p.pins().count() == n {
                return Err(Error::Refused(format!("{} has no pin {}", p.id, a.pin)));
            }
        }
        Ok(json!({"pins": p.pins().count()}))
    });

cmd!(PART_SHAPE_ADD, "part.shape.add", "Place Symbol Graphic", "Draw on an open part's symbol: `shape` line (a to b, or `points` for a polyline), rect (corners a and b), round_rect (corners a and b, `corner` radius default 20 mil, or [x, y]), arc (`centre`, `radius`, `start` and `end` angles counter-clockwise), ellipse (`centre`, `radius` [x, y] or one length), polygon (3 or more `points`), bezier (`points`: 4, 7, 10... each curve 3 more) or text (`text` at `at`, `size` default 50 mil, `angle`, `justify` such as middle_centre). `filled` fills a rect, round_rect, ellipse or polygon. Width defaults to 10 mil. `unit` (from 1) draws on that unit of a multi-unit part. Returns the shape's `index` for part.shape.remove.", edits: true,
    example: json!({"part": "RES-0603-WIDE", "shape": "rect", "a": ["-100mil", "40mil"], "b": ["100mil", "-40mil"]}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { part: String, shape: String, a: Option<P>, b: Option<P>, centre: Option<P>, radius: Option<Radius>, #[serde(default)] start: f64, #[serde(default = "full")] end: f64, width: Option<Len>, #[serde(default)] filled: bool,
            at: Option<P>, #[serde(default)] text: String, size: Option<Len>, #[serde(default)] angle: f64, justify: Option<sch::Justify>, unit: Option<u32>, #[serde(default)] points: Vec<P>, corner: Option<Radius> }
        fn full() -> f64 {
            360.0
        }
        let a: A = params("part.shape.add", v)?;
        super::footprint::needs_part(&a.part)?;
        let width = a.width.map_or(254_000, |w| w.0);
        let ends = || match (a.a, a.b) {
            (Some(x), Some(y)) if x.pt() != y.pt() => Ok((x.pt(), y.pt())),
            _ => Err(Error::Refused(format!("a {} needs two different points `a` and `b`", a.shape))),
        };
        let points: Vec<Point> = a.points.iter().map(|q| q.pt()).collect();
        let shape = match a.shape.to_ascii_lowercase().replace([' ', '-'], "_").as_str() {
            "line" | "polyline" if points.len() >= 2 => sch::Shape::Polyline { points, width },
            "line" => {
                let (x, y) = ends()?;
                sch::Shape::Line { a: x, b: y, width }
            }
            "rect" | "rectangle" => {
                let (x, y) = ends()?;
                sch::Shape::Rect { a: x, b: y, width, filled: a.filled }
            }
            "round_rect" | "rounded_rectangle" | "roundrect" => {
                let (x, y) = ends()?;
                let radius = a.corner.map_or(Ok(pt(mm(0.508), mm(0.508))), |r| r.xy("corner"))?;
                sch::Shape::RoundRect { a: x, b: y, radius, width, filled: a.filled }
            }
            "arc" | "circle" => {
                let (Some(c), Some(r)) = (a.centre, a.radius.map(|r| r.xy("radius")).transpose()?.map(|r| r.x)) else { return Err(Error::Refused("an arc needs `centre` and a `radius` more than 0".into())) };
                sch::Shape::Arc { arc: Arc::from_angles(c.pt(), r, a.start, a.end), width }
            }
            "ellipse" => {
                let (Some(c), Some(radius)) = (a.centre, a.radius.map(|r| r.xy("radius")).transpose()?) else { return Err(Error::Refused("an ellipse needs `centre` and `radius` [x, y]".into())) };
                sch::Shape::Ellipse { centre: c.pt(), radius, width, filled: a.filled }
            }
            "polygon" if points.len() >= 3 => sch::Shape::Polygon { points, width, filled: a.filled },
            "polygon" => return Err(Error::Refused("a polygon needs 3 or more `points`, such as [[0, 0], [\"100mil\", 0], [0, \"100mil\"]]".into())),
            "bezier" if points.len() >= 4 && (points.len() - 1) % 3 == 0 => sch::Shape::Bezier { points, width },
            "bezier" => return Err(Error::Refused(format!("a bezier takes 4, 7, 10... `points` (a start, then two control points and an end for each curve); {} were given", points.len()))),
            "text" | "label" => {
                let Some(at) = a.at.or(a.a) else { return Err(Error::Refused("text needs `at`, the point it is anchored to".into())) };
                if a.text.trim().is_empty() {
                    return Err(Error::Refused("give the `text` to draw, such as \"VCC\"".into()));
                }
                let size = a.size.map_or(coppercraft_model::sch_look::TEXT_H, |l| l.0);
                if size <= 0 {
                    return Err(Error::Refused("text `size` must be more than 0, such as \"50mil\"".into()));
                }
                sch::Shape::Text(sch::Text { at: at.pt(), text: a.text.clone(), size, angle: a.angle.rem_euclid(360.0), justify: a.justify.unwrap_or_default(), font: Default::default() })
            }
            k => return Err(Error::Refused(format!("`{k}` is not a symbol shape (use line, rect, round_rect, arc, ellipse, polygon, bezier or text)"))),
        };
        let p = edit(s, &a.part)?;
        let index = on_unit(p, a.unit, |u| {
            u.shapes.push(shape);
            Ok(u.shapes.len() - 1)
        })?;
        Ok(json!({"index": index, "unit": a.unit.unwrap_or(1)}))
    });

cmd!(PART_SHAPE_REMOVE, "part.shape.remove", "Delete Symbol Graphic", "Remove a symbol shape by its `index` (part.get lists them, in order), on unit `unit` (default 1) of a multi-unit part.", edits: true,
    example: json!({"part": "RES-0603-WIDE", "index": 0}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { part: String, index: usize, unit: Option<u32> }
        let a: A = params("part.shape.remove", v)?;
        super::footprint::needs_part(&a.part)?;
        let p = edit(s, &a.part)?;
        let id = p.id.clone();
        let left = on_unit(p, a.unit, |u| {
            if a.index >= u.shapes.len() {
                return Err(Error::Refused(format!("`{id}` has {} symbol shapes (0 to {})", u.shapes.len(), u.shapes.len().saturating_sub(1))));
            }
            u.remove_shape(a.index);
            Ok(u.shapes.len())
        })?;
        Ok(json!({"shapes": left}))
    });

cmd!(PART_UNIT_ADD, "part.unit.add", "Add Part", "Add a unit to an open part, as Tools > New Part does: a dual op-amp is two units placed apart (U1A, U1B) that share one footprint. The new unit is empty, or a copy of unit `copy` without its pins. Draw on it with `unit` in part.pin.add and part.shape.add. Returns the new unit's number.", edits: true,
    example: json!({"part": "RES-0603-WIDE", "copy": 1}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { part: String, copy: Option<u32> }
        let a: A = params("part.unit.add", v)?;
        super::footprint::needs_part(&a.part)?;
        let p = edit(s, &a.part)?;
        if p.units.is_empty() {
            p.units.push(p.symbol.clone());
        }
        let mut new = sch::Symbol::default();
        if let Some(n) = a.copy {
            let from = p.units.get((n as usize).wrapping_sub(1)).ok_or_else(|| Error::Refused(format!("`{}` has no unit {n} to copy (1 to {})", p.id, p.units.len())))?;
            new.shapes = from.shapes.clone();
        }
        p.units.push(new);
        Ok(json!({"unit": p.units.len(), "units": p.units.len()}))
    });

cmd!(PART_UNIT_REMOVE, "part.unit.remove", "Remove Part", "Remove unit `unit` (from 1) of a multi-unit part, with its pins and graphics. The units after it move up one. With one unit left the part becomes an ordinary single symbol.", edits: true,
    example: json!({"part": "OPAMP-DUAL-SOIC8-EDIT", "unit": 2}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { part: String, unit: u32 }
        let a: A = params("part.unit.remove", v)?;
        super::footprint::needs_part(&a.part)?;
        let p = edit(s, &a.part)?;
        if p.units.len() < 2 {
            return Err(Error::Refused(format!("`{}` has one unit, which is its symbol; it cannot be removed", p.id)));
        }
        if a.unit == 0 || a.unit as usize > p.units.len() {
            return Err(Error::Refused(format!("`{}` has units 1 to {}", p.id, p.units.len())));
        }
        p.units.remove(a.unit as usize - 1);
        sync(p);
        if p.units.len() == 1 {
            p.units.clear();
        }
        Ok(json!({"units": p.unit_count()}))
    });

// ---- footprint

cmd!(PART_PAD_ADD, "part.pad.add", "Place Pad", "Add a pad to an open part's footprint. SMD by default; give `hole` (drill diameter) for a plated through-hole pad. `name` (matching a pin number) defaults to the next free number; `shape` is rect, round, roundrect (SMD default) or octagon. The stack: `mask` and `paste` expansions (a length, negative shrinks; \"rule\" follows the board rules), `corner` (a rounded rectangle's corner, 0 to 100 percent), `slot` (a through-hole's slot length, longer than the hole), `plated` (default true) and, for a through-hole pad, `mid_size` and `mid_shape` when the inner copper layers differ from the top, and `bottom_size` and `bottom_shape` when the bottom side does ([0, 0] is the same as the top again).", edits: true,
    example: json!({"part": "RES-0603-WIDE", "at": ["-0.8mm", "0mm"], "size": ["0.9mm", "1mm"]}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { part: String, at: P, size: P, name: Option<String>, shape: Option<String>, hole: Option<Len>, #[serde(default)] angle: f64, #[serde(flatten)] stack: Stack }
        let a: A = params("part.pad.add", v)?;
        let p = draw(s, &a.part)?;
        let name = a.name.unwrap_or_else(|| next_number(pads(&p.footprint).map(|p| p.name.as_str())));
        let mut pad = make_pad(name.clone(), a.at.pt(), a.size.pt(), a.shape.as_deref(), a.hole.map(|h| h.0), a.angle)?;
        a.stack.apply(&mut pad, a.shape.as_deref())?;
        let id = next_item_id(&p.footprint);
        p.footprint.items.push(pcb::Item { id: Id(id), origin: None, net: None, kind: pcb::Kind::Pad(pad) });
        Ok(json!({"pad": name, "id": id}))
    });

cmd!(PART_PAD_ARRAY, "part.pad.array", "Place Pad Array", "Add a row (or grid) of pads, as a header or an IC side: `count` pads from `at`, each `pitch` [dx, dy] on from the last, numbered from `start` (default: the next free number). With `rows` and `row_pitch` it repeats the row, numbering on. Other fields as part.pad.add.", edits: true,
    example: json!({"part": "RES-0603-WIDE", "at": ["0mm", "0mm"], "count": 4, "pitch": ["2.54mm", "0mm"], "size": ["1.7mm", "1.7mm"], "hole": "1mm"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { part: String, at: P, count: usize, pitch: P, size: P, start: Option<u64>, #[serde(default = "one")] rows: usize, row_pitch: Option<P>, shape: Option<String>, hole: Option<Len>, #[serde(default)] angle: f64, #[serde(flatten)] stack: Stack }
        fn one() -> usize {
            1
        }
        let a: A = params("part.pad.array", v)?;
        if a.count == 0 || a.rows == 0 || a.count * a.rows > 1000 {
            return Err(Error::Refused("give `count` (and `rows`) from 1 up to 1000 pads in all".into()));
        }
        if a.rows > 1 && a.row_pitch.is_none() {
            return Err(Error::Refused("several `rows` need a `row_pitch` [dx, dy] between them".into()));
        }
        let p = draw(s, &a.part)?;
        let first = a.start.unwrap_or_else(|| next_number(pads(&p.footprint).map(|p| p.name.as_str())).parse().unwrap_or(1));
        let (step, row) = (a.pitch.pt(), a.row_pitch.map_or(pt(0, 0), P::pt));
        let mut id = next_item_id(&p.footprint);
        let mut names = vec![];
        for r in 0..a.rows {
            for i in 0..a.count {
                let n = first + (r * a.count + i) as u64;
                if pads(&p.footprint).any(|q| q.name == n.to_string()) {
                    return Err(Error::Refused(format!("`{}` already has pad {n}; give another `start`", p.id)));
                }
                let at = a.at.pt() + step * i as i64 + row * r as i64;
                let mut pad = make_pad(n.to_string(), at, a.size.pt(), a.shape.as_deref(), a.hole.map(|h| h.0), a.angle)?;
                a.stack.apply(&mut pad, a.shape.as_deref())?;
                p.footprint.items.push(pcb::Item { id: Id(id), origin: None, net: None, kind: pcb::Kind::Pad(pad) });
                names.push(n.to_string());
                id += 1;
            }
        }
        Ok(json!({"pads": names}))
    });

/// The fields part.pad.set and part.pads.set change; unset ones stay as they are. `id` is one pad's
/// footprint item, to change that pad alone when several share the name.
#[derive(Deserialize)]
struct PadChange { id: Option<u64>, name: Option<String>, at: Option<P>, size: Option<P>, shape: Option<String>, hole: Option<Len>, angle: Option<f64>, #[serde(flatten)] stack: Stack }

/// Change the pad with item `a.id`, or with none every pad named `pad_name` of `p`: the name
/// afterwards, and the item ids of the pads changed.
fn set_pad(p: &mut Part, pad_name: &str, a: &PadChange) -> Result<(String, Vec<u64>)> {
    let id = p.id.clone();
    if let Some(n) = &a.name
        && n != pad_name
        && pads(&p.footprint).any(|q| q.name == *n)
    {
        return Err(Error::Refused(format!("`{id}` already has pad {n}")));
    }
    let mut same: Vec<(u64, &mut pcb::Pad)> = p.footprint.items.iter_mut().filter_map(|i| if let pcb::Kind::Pad(q) = &mut i.kind { (q.name == pad_name).then_some((i.id.0, q)) } else { None }).collect();
    let list = same.iter().map(|q| q.0.to_string()).collect::<Vec<_>>().join(", ");
    match (same.as_slice(), a.id) {
        ([], _) => return Err(Error::Refused(format!("`{id}` has no pad {pad_name} (part.get lists them)"))),
        (_, Some(i)) if !same.iter().any(|q| q.0 == i) => return Err(Error::Refused(format!("item {i} of `{id}` is not a pad named {pad_name}; the `id` can be {list} (part.get lists them)"))),
        ([first, _, ..], None) if a.at.is_some() => {
            return Err(Error::Refused(format!("`{id}` has {} pads named {pad_name}, and `at` moves only one: say which by its item id, such as {{\"pad\": \"{pad_name}\", \"id\": {}, \"at\": ...}}. The ids are {list} (part.get shows where each one is), and part.item.move moves them all together", same.len(), first.0)));
        }
        _ => {}
    }
    same.retain(|q| a.id.is_none_or(|i| i == q.0));
    let n = same.len();
    for (item, pad) in &mut same {
        **pad = changed(pad, a).map_err(|e| match e {
            Error::Refused(why) if n > 1 => Error::Refused(format!("{why} (item {item}, one of the {n} pads named {pad_name}, which all take this change; give an `id` to change one)")),
            e => e,
        })?;
    }
    Ok((a.name.clone().unwrap_or_else(|| pad_name.into()), same.iter().map(|q| q.0).collect()))
}

/// `pad` with the fields of `a`.
fn changed(pad: &pcb::Pad, a: &PadChange) -> Result<pcb::Pad> {
    let hole = match a.hole {
        Some(h) if h.0 <= 0 => None,
        Some(h) => Some(h.0),
        None => pad.hole.as_ref().map(|h| h.diameter),
    };
    let shape = a.shape.clone().or_else(|| {
        Some(match pad.shape {
            pcb::PadShape::Rect => "rect",
            pcb::PadShape::Round => "round",
            pcb::PadShape::Octagon => "octagon",
            pcb::PadShape::RoundRect(_) => "roundrect",
        }.into())
    });
    let mut new = make_pad(a.name.clone().unwrap_or_else(|| pad.name.clone()), a.at.map_or(pad.at, P::pt), a.size.map_or(pad.size, P::pt), shape.as_deref(), hole, a.angle.unwrap_or(pad.angle))?;
    // A pad keeps its corner, slot, plating and bottom side unless they are given.
    if let (pcb::PadShape::RoundRect(c), pcb::PadShape::RoundRect(_), None) = (pad.shape, new.shape, &a.shape) {
        new.shape = pcb::PadShape::RoundRect(c);
    }
    if let (Some(h), Some(old)) = (new.hole.as_mut(), pad.hole.as_ref()) {
        (h.slot, h.plated) = (old.slot.filter(|l| *l > h.diameter), old.plated);
    }
    new.expansion = pad.expansion;
    (new.mid, new.bottom) = if new.hole.is_some() { (pad.mid, pad.bottom) } else { (None, None) };
    new.net = pad.net;
    // A surface pad stays on its side of the board.
    if new.hole.is_none() && pad.hole.is_none() {
        new.layer = pad.layer;
    }
    a.stack.apply(&mut new, a.shape.as_deref())?;
    Ok(new)
}

cmd!(PART_PAD_SET, "part.pad.set", "Pad Properties", "Change a pad of an open part, found by name (`pad`; part.pads.set changes several in one step): `name`, `at`, `size`, `shape`, `hole` (a drill for through-hole, or 0 to make it SMD), `angle`, and the stack fields of part.pad.add (`mask`, `paste`, `corner`, `slot`, `plated`, `mid_size`, `mid_shape`, `bottom_size`, `bottom_shape`). Only the fields you give change. When several pads share the name (a thermal pad and its vias), the change goes to all of them, and `changed` in the result says how many; give one pad's footprint item `id` from part.get too to change that pad alone, which `at` needs.", edits: true,
    example: json!({"part": "RES-0603-WIDE", "pad": "1", "size": ["1.1mm", "1mm"]}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { part: String, pad: String, #[serde(flatten)] change: PadChange }
        let a: A = params("part.pad.set", v)?;
        let (name, ids) = set_pad(edit(s, &a.part)?, &a.pad, &a.change)?;
        Ok(json!({"pad": name, "changed": ids.len()}))
    });

cmd!(PART_PADS_SET, "part.pads.set", "Edit Pads", "Change several pads of an open part's footprint in one step. `pads` lists them: a pad name (\"3\"), or an object {\"pad\": \"3\"} with that pad's own new fields. Fields of part.pad.set given beside `pads` (`size`, `shape`, `hole`, `angle`, `mask`, `paste`, ...) go to every pad listed, and a pad's own fields win. A pad's `name` and `at` are changed in its own object only. A name several pads share changes all of them; the item `id` of one (from part.get) in its own object changes that pad alone, which `at` needs. `changed` in the result says how many pads changed. If any pad is refused, nothing changes.", edits: true,
    example: json!({"part": "RES-0603-WIDE", "pads": ["1", {"pad": "2", "angle": 0}], "size": ["1.1mm", "1mm"]}),
    run: |s, v| {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Row { Name(String), One { pad: String, #[serde(flatten)] change: serde_json::Map<String, Value> } }
        #[derive(Deserialize)]
        struct A { part: String, pads: Vec<Row>, #[serde(flatten)] all: serde_json::Map<String, Value> }
        let a: A = params("part.pads.set", v)?;
        if a.pads.is_empty() {
            return Err(Error::Refused("`pads` is empty: list the pads to change, such as [\"1\", \"2\"] (part.get shows them)".into()));
        }
        if let Some(k) = ["name", "at", "id"].into_iter().find(|k| a.all.contains_key(*k)) {
            return Err(Error::Refused(format!("`{k}` beside `pads` would give every pad the same one: put it in that pad's own object, such as {{\"pad\": \"1\", \"{k}\": ...}}")));
        }
        let p = edit(s, &a.part)?;
        let (mut done, mut changed) = (vec![], std::collections::BTreeSet::new());
        for row in a.pads {
            let (pad, own) = match row {
                Row::Name(pad) => (pad, Default::default()),
                Row::One { pad, change } => (pad, change),
            };
            let mut fields = a.all.clone();
            fields.extend(own);
            let (name, ids) = set_pad(p, &pad, &params("part.pads.set", Value::Object(fields))?)?;
            done.push(name);
            changed.extend(ids);
        }
        Ok(json!({"pads": done, "changed": changed.len()}))
    });

cmd!(PART_PAD_REMOVE, "part.pad.remove", "Delete Pad", "Remove a pad, by name, from an open part's footprint.", edits: true,
    example: json!({"part": "RES-0603-WIDE", "pad": "2"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { part: String, pad: String }
        let a: A = params("part.pad.remove", v)?;
        let p = edit(s, &a.part)?;
        let n = p.footprint.items.len();
        p.footprint.items.retain(|i| !matches!(&i.kind, pcb::Kind::Pad(q) if q.name == a.pad));
        if p.footprint.items.len() == n {
            return Err(Error::Refused(format!("`{}` has no pad {}", p.id, a.pad)));
        }
        Ok(json!({"pads": pads(&p.footprint).count()}))
    });

cmd!(PART_GRAPHIC_ADD, "part.graphic.add", "Place Footprint Graphic", "Draw on an open part's footprint: `shape` line (a to b, or through `points`), rect (four lines, corners a and b), arc (`centre`, `radius`, `start`, `end`), text (`text` at `at`, `height` default 1 mm, `angle`), fill (a solid rectangle, corners a and b, on top copper unless `layer` says), region (a solid polygon through 3 or more `points`, top copper unless `layer` says) or keepout (a polygon through `points` that no copper may enter; `layer` top for top copper only, else every layer). `layer` is silk (default), bottom silk, courtyard, assembly, mechanical1 to mechanical32, top or keepout. Width defaults to 0.15 mm on silk and 0.05 mm on the courtyard. Returns the new item `ids`.", edits: true,
    example: json!({"part": "RES-0603-WIDE", "shape": "line", "a": ["-0.3mm", "0.7mm"], "b": ["0.3mm", "0.7mm"], "layer": "silk"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { part: String, shape: String, a: Option<P>, b: Option<P>, centre: Option<P>, radius: Option<Len>, #[serde(default)] start: f64, #[serde(default = "full")] end: f64, width: Option<Len>, layer: Option<String>, #[serde(default)] points: Vec<P>, at: Option<P>, text: Option<String>, height: Option<Len>, #[serde(default)] angle: f64 }
        fn full() -> f64 {
            360.0
        }
        let a: A = params("part.graphic.add", v)?;
        let shape = a.shape.to_ascii_lowercase().replace([' ', '-'], "_");
        let solid = matches!(shape.as_str(), "fill" | "region" | "solid_region" | "keepout");
        let layer = match (&a.layer, shape.as_str()) {
            (None, "keepout") => pcb::Layer::KeepOut,
            (None, _) if solid => pcb::Layer::Copper(0),
            (l, _) => fp_layer(l.as_deref().unwrap_or("silk"))?,
        };
        let width = a.width.map_or(if layer == pcb::Layer::COURTYARD { 50_000 } else { 150_000 }, |w| w.0);
        let ends = || match (a.a, a.b) {
            (Some(x), Some(y)) if x.pt() != y.pt() => Ok((x.pt(), y.pt())),
            _ => Err(Error::Refused(format!("a {} needs two different points `a` and `b`", a.shape))),
        };
        let kinds: Vec<pcb::Kind> = match shape.as_str() {
            "line" | "polyline" if a.points.len() >= 2 => {
                let pts: Vec<Point> = a.points.iter().map(|p| p.pt()).collect();
                pts.windows(2).filter(|w| w[0] != w[1]).map(|w| pcb::Kind::Track { layer, a: w[0], b: w[1], width }).collect()
            }
            "line" => {
                let (x, y) = ends()?;
                vec![pcb::Kind::Track { layer, a: x, b: y, width }]
            }
            "rect" | "rectangle" => {
                let (x, y) = ends()?;
                let c = [x, pt(y.x, x.y), y, pt(x.x, y.y)];
                (0..4).map(|k| pcb::Kind::Track { layer, a: c[k], b: c[(k + 1) % 4], width }).collect()
            }
            "arc" | "circle" => {
                let (Some(c), Some(r)) = (a.centre, a.radius.filter(|r| r.0 > 0)) else { return Err(Error::Refused("an arc needs `centre` and a `radius` more than 0".into())) };
                vec![pcb::Kind::Arc { layer, arc: Arc::from_angles(c.pt(), r.0, a.start, a.end), width }]
            }
            "text" | "string" => {
                let text = a.text.clone().filter(|t| !t.trim().is_empty()).ok_or_else(|| Error::Refused("a text needs `text`, such as \"+\" or \"1\"".into()))?;
                let at = a.at.or(a.a).ok_or_else(|| Error::Refused("a text needs `at`, its lower left corner".into()))?.pt();
                if !matches!(layer, pcb::Layer::TopOverlay | pcb::Layer::BottomOverlay | pcb::Layer::Mechanical(_) | pcb::Layer::Copper(0)) {
                    return Err(Error::Refused("footprint text goes on silk, bottom silk, a mechanical layer or top copper".into()));
                }
                let height = a.height.map_or(mm(1.0), |h| h.0);
                if height <= 0 {
                    return Err(Error::Refused("text `height` must be more than 0, such as \"1mm\"".into()));
                }
                let stroke = a.width.map_or((height / 7).max(mm(0.1)), |w| w.0);
                vec![pcb::Kind::Text(pcb::Text { layer, at, text, height, stroke, angle: a.angle.rem_euclid(360.0), mirror: layer == pcb::Layer::BottomOverlay, font: Default::default(), text_box: None })]
            }
            "fill" => {
                let (x, y) = ends()?;
                if x.x == y.x || x.y == y.y {
                    return Err(Error::Refused("a fill needs an area: corners `a` and `b` must differ both ways".into()));
                }
                vec![pcb::Kind::Fill { layer, a: pt(x.x.min(y.x), x.y.min(y.y)), b: pt(x.x.max(y.x), x.y.max(y.y)), angle: a.angle }]
            }
            "region" | "solid_region" | "keepout" => {
                let keep = shape == "keepout" || layer == pcb::Layer::KeepOut;
                let ring = super::areas::ring(&a.points, if keep { "keepout" } else { "region" })?;
                if keep && !matches!(layer, pcb::Layer::Copper(_) | pcb::Layer::KeepOut) {
                    return Err(Error::Refused("a keepout goes on top copper (`layer`: top) or every layer (leave `layer` out)".into()));
                }
                let kind = if keep { pcb::RegionKind::KeepOut } else { pcb::RegionKind::Copper };
                vec![pcb::Kind::Region { layer, polygon: coppercraft_model::geom::Polygon::new(ring), kind }]
            }
            k => return Err(Error::Refused(format!("`{k}` is not a footprint graphic (use line, rect, arc, text, fill, region or keepout)"))),
        };
        let p = draw(s, &a.part)?;
        let mut ids = vec![];
        for kind in kinds {
            let id = next_item_id(&p.footprint);
            p.footprint.items.push(pcb::Item { id: Id(id), origin: None, net: None, kind });
            ids.push(id);
        }
        Ok(json!({"ids": ids}))
    });

cmd!(PART_COURTYARD_FIT, "part.courtyard.fit", "Fit Courtyard", "Replace an open part's courtyard with a rectangle around its pads and silk, plus `margin` (default 0.25 mm, the IPC nominal), and keep the silk off the pads.", edits: true,
    example: json!({"part": "RES-0603-WIDE"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { part: String, margin: Option<Len> }
        let a: A = params("part.courtyard.fit", v)?;
        let p = edit(s, &a.part)?;
        p.footprint.items.retain(|i| !matches!(&i.kind, pcb::Kind::Track { layer, .. } | pcb::Kind::Arc { layer, .. } if *layer == pcb::Layer::COURTYARD));
        let r: Rect = coppercraft_parts::tidy::courtyard_rect(&p.footprint);
        if r.is_empty() {
            return Err(Error::Refused(format!("`{}` has no pads or silk to fit a courtyard around; add pads first", p.id)));
        }
        let extra = a.margin.map_or(0, |m| m.0 - coppercraft_parts::tidy::COURTYARD_EXCESS);
        let r = r.inflate(extra);
        coppercraft_parts::tidy::clip_silk(&mut p.footprint, coppercraft_parts::tidy::MASK_EXPANSION + coppercraft_parts::tidy::SILK_TO_MASK);
        let c = [r.min, pt(r.max.x, r.min.y), r.max, pt(r.min.x, r.max.y)];
        for k in 0..4 {
            let id = next_item_id(&p.footprint);
            p.footprint.items.push(pcb::Item { id: Id(id), origin: None, net: None, kind: pcb::Kind::Track { layer: pcb::Layer::COURTYARD, a: c[k], b: c[(k + 1) % 4], width: coppercraft_parts::tidy::COURTYARD_LINE } });
        }
        Ok(json!({"courtyard": [[r.min.x, r.min.y], [r.max.x, r.max.y]]}))
    });

cmd!(PART_FOOTPRINT_GENERATE, "part.footprint.generate", "Footprint Wizard", "Replace an open part's footprint with one worked out from the datasheet's package numbers by the IPC-7351B equations: pads, silk clear of the pads, pin 1 mark and the IPC courtyard. `density` is the IPC level: A (most copper, for hand soldering or wave), B (nominal, the default) or C (least, for dense boards); it sets the solder fillets and the courtyard excess. `kind` is chip, soic, tssop, msop, sot23, sot223, qfn, dfn, qfp, header or bga, or usbc for a 16 pin USB-C receptacle, which takes every number as the manufacturer's land drawing gives it (library.footprints shows an example with every key). `dims` holds the drawing's numbers in mm as [min, max] (or one number): pins, pitch, span (lead tip to tip), lead_len, lead_w, body, body_l, body_w, ep (exposed pad [w, h], numbered after the last lead as datasheets do, or `ep_name` such as \"EP\"), paste (exposed pad paste share, default 0.6); chip takes `size` like \"0603\". Missing numbers fall back to the JEDEC outline and are listed in the result. The numbers used are kept in the part for review, and the part stays Unverified until checked against the datasheet. Crystals and oscillators take kind osccc: the datasheet's recommended land as drawn (pins 4 or 2, pad_w, pad_h, pitch_x or gap_x, pitch_y or gap_y, body_l, body_w), and flat-lead diodes take kind sodfl the same way (pad 1 the cathode).", edits: true,
    example: json!({"part": "RES-0603-WIDE", "kind": "soic", "density": "B", "dims": {"pins": 8, "pitch": 1.27, "span": [5.8, 6.2], "lead_len": [0.4, 1.27], "lead_w": [0.31, 0.51]}}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { part: String, kind: String, #[serde(default)] dims: Value, #[serde(default)] density: String }
        let a: A = params("part.footprint.generate", v)?;
        let density = coppercraft_parts::ipc::Density::parse(&a.density).map_err(Error::Refused)?;
        let (fp, record) = coppercraft_parts::ipc::generate_at(&a.kind, &a.dims, density).map_err(Error::Refused)?;
        let mut fp = fp;
        super::part_3d::add_estimated_body(&mut fp);
        let p = edit(s, &a.part)?;
        let count = pads(&fp).count();
        // A footprint open on its own keeps its name: the parts that link to it go by that.
        if super::footprint::is_footprint(&p.id) {
            fp.name = p.footprint.name.clone();
        }
        p.footprint = fp;
        p.footprint_source = Some(record.clone());
        let (no_pad, no_pin, warning) = pin_pad_mismatch(p);
        let mut out = json!({"footprint": p.footprint.name, "pads": count, "source": record, "pins_without_pads": no_pad, "pads_without_pins": if p.pins().next().is_some() { no_pin } else { vec![] }});
        if let Some(w) = warning.filter(|_| p.pins().next().is_some()) {
            out["warning"] = json!(w);
        }
        Ok(out)
    });

cmd!(PART_SYMBOL_FROM_PINS, "part.symbol.from_pins", "Symbol From Pin Table", "Replace an open part's symbol with a box laid out from its pin table, at the usual size (200 mil pins on the 100 mil grid): supply pins on top, ground pins (GND, VSS, V-) at the bottom, inputs on the left, outputs on the right, the rest filling the shorter side. Each side is grouped by type (inputs, outputs, open collector and tristate, bidirectional, passive) with an empty pitch between groups, in table order within a group. Give `pins` as [{number, name, type, side}] (type in, out, bidir, power, passive, open_collector, hiz; side left, right, top or bottom overrides the layout), or `table` as CSV or TSV pasted from a datasheet or spreadsheet, one pin a line: number, name, type, side (a header row and quotes are fine). If the footprint already has pads, `warning` names pins with no pad and pads with no pin.", edits: true,
    example: json!({"part": "RES-0603-WIDE", "pins": [{"number": "1", "name": "OUT", "type": "out"}, {"number": "2", "name": "V-", "type": "power"}, {"number": "3", "name": "IN+", "type": "in"}, {"number": "4", "name": "IN-", "type": "in"}, {"number": "5", "name": "V+", "type": "power"}]}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct Row { number: Value, name: String, #[serde(default, rename = "type")] kind: String, #[serde(default)] side: String }
        #[derive(Deserialize)]
        struct A { part: String, #[serde(default)] pins: Vec<Row>, table: Option<String> }
        let a: A = params("part.symbol.from_pins", v)?;
        super::footprint::needs_part(&a.part)?;
        let rows = match (&a.table, a.pins.is_empty()) {
            (Some(t), true) => coppercraft_parts::pintable::parse_table(t).map_err(Error::Refused)?,
            (None, false) => a.pins.iter().map(|r| {
                let number = r.number.as_str().map(String::from).unwrap_or_else(|| r.number.to_string());
                Ok(coppercraft_parts::pintable::PinRow { number, name: r.name.clone(), kind: coppercraft_parts::pintable::pin_type(&r.kind)?, side: coppercraft_parts::pintable::side(&r.side)? })
            }).collect::<std::result::Result<Vec<_>, String>>().map_err(Error::Refused)?,
            _ => return Err(Error::Refused("give either `pins` ([{number, name, type}]) or `table` (pasted text, one pin a line), not both".into())),
        };
        let sym = coppercraft_parts::pintable::symbol(&rows).map_err(Error::Refused)?;
        let p = edit(s, &a.part)?;
        p.symbol = sym;
        p.units.clear();
        let side = |a: f64| p.symbol.pins.iter().filter(|x| x.angle == a).count();
        let mut out = json!({"pins": p.symbol.pins.len(), "left": side(180.0), "right": side(0.0), "top": side(90.0), "bottom": side(270.0)});
        // Against the footprint, once it has pads: a numbering slip shows now, not on the board.
        let (no_pad, no_pin, warning) = pin_pad_mismatch(p);
        if let Some(w) = warning {
            out["warning"] = json!(w);
            out["pins_without_pads"] = json!(no_pad);
            out["pads_without_pins"] = json!(no_pin);
        }
        Ok(out)
    });

#[cfg(test)]
mod tests {
    use super::*;

    fn pad(s: &Session, n: &str) -> pcb::Pad {
        pads(&s.editing[0].footprint).find(|p| p.name == n).unwrap().clone()
    }

    #[test]
    fn pad_stacks_take_expansions_slots_corners_and_a_bottom_side() {
        let mut s = crate::session();
        s.run("part.new", json!({"id": "STACK"})).unwrap();
        s.run("part.pad.add", json!({"part": "STACK", "at": [0, 0], "size": ["1mm", "0.6mm"], "corner": 50, "mask": "0.05mm", "paste": "-0.02mm"})).unwrap();
        s.run("part.pad.add", json!({"part": "STACK", "at": ["3mm", 0], "size": ["3mm", "1.6mm"], "hole": "0.8mm", "slot": "2mm", "bottom_size": ["2mm", "1.6mm"], "bottom_shape": "rect"})).unwrap();
        let p1 = pad(&s, "1");
        assert_eq!((p1.shape, p1.expansion.mask, p1.expansion.paste), (pcb::PadShape::RoundRect(50), Some(mm(0.05)), Some(-mm(0.02))));
        let p2 = pad(&s, "2");
        assert_eq!(p2.hole.as_ref().unwrap().slot, Some(mm(2.0)));
        assert_eq!(p2.bottom, Some((pcb::PadShape::Rect, pt(mm(2.0), mm(1.6)))));
        // Moving a pad keeps its stack; "rule" hands the mask back to the board rules.
        s.run("part.pad.set", json!({"part": "STACK", "pad": "1", "at": ["0.1mm", 0], "mask": "rule"})).unwrap();
        let p1 = pad(&s, "1");
        assert_eq!((p1.shape, p1.expansion.mask, p1.expansion.paste), (pcb::PadShape::RoundRect(50), None, Some(-mm(0.02))));
        s.run("part.pad.set", json!({"part": "STACK", "pad": "2", "at": ["3.1mm", 0], "plated": false})).unwrap();
        let p2 = pad(&s, "2");
        assert_eq!((p2.hole.as_ref().unwrap().slot, p2.hole.as_ref().unwrap().plated, p2.bottom.is_some()), (Some(mm(2.0)), false, true));
        // Refusals name the pad and the fix, and change nothing.
        let before = s.editing[0].footprint.clone();
        for (change, says) in [
            (json!({"pad": "1", "slot": "1mm"}), "pad 1 has no hole"),
            (json!({"pad": "1", "plated": false}), "pad 1 has no hole"),
            (json!({"pad": "1", "bottom_size": ["1mm", "1mm"]}), "pad 1 has no hole"),
            (json!({"pad": "2", "slot": "0.5mm"}), "longer than"),
            (json!({"pad": "2", "plated": true, "slot": "3mm"}), "does not fit"),
            (json!({"pad": "2", "size": ["1.8mm", "1.6mm"]}), "does not fit"),
            (json!({"pad": "2", "bottom_size": ["0.5mm", "1.6mm"]}), "bottom side must be bigger"),
            (json!({"pad": "2", "hole": "1.6mm", "size": ["3mm", "2mm"]}), "bottom side must be bigger"),
            (json!({"pad": "2", "bottom_shape": "star"}), "not a pad shape"),
            (json!({"pad": "1", "mid_size": ["1mm", "1mm"]}), "pad 1 has no hole, so it has no inner layers"),
            (json!({"pad": "2", "mid_size": ["0.5mm", "1.6mm"]}), "inner layers must be bigger"),
            (json!({"pad": "1", "corner": 150}), "from 0 (square) to 100"),
            (json!({"pad": "1", "corner": 50, "shape": "round"}), "roundrect"),
            (json!({"pad": "1", "mask": "lots"}), "\"rule\""),
            (json!({"pad": "1", "paste": "lots"}), "\"rule\""),
        ] {
            let mut p = change.clone();
            p["part"] = json!("STACK");
            let e = s.run("part.pad.set", p).unwrap_err().to_string();
            assert!(e.contains(says), "{change}: {e}");
            assert_eq!(s.editing[0].footprint, before, "{change} changed the footprint");
        }
        // The inner layers take their own size; moving the pad keeps it and [0, 0] drops it.
        s.run("part.pad.set", json!({"part": "STACK", "pad": "2", "mid_size": ["1.4mm", "1.4mm"], "mid_shape": "round"})).unwrap();
        s.run("part.pad.set", json!({"part": "STACK", "pad": "2", "at": ["3mm", 0]})).unwrap();
        assert_eq!((pad(&s, "2").mid, pad(&s, "2").bottom.is_some()), (Some((pcb::PadShape::Round, pt(mm(1.4), mm(1.4)))), true));
        assert!(s.run("part.get", json!({"part": "STACK"})).unwrap().to_string().contains("\"mid\":["), "part.get shows the inner size");
        s.run("part.pad.set", json!({"part": "STACK", "pad": "2", "mid_size": [0, 0]})).unwrap();
        assert_eq!(pad(&s, "2").mid, None);
        // A non-plated slot may fill its pad, and arrays take the stack too.
        s.run("part.pad.set", json!({"part": "STACK", "pad": "2", "slot": "3mm"})).unwrap();
        s.run("part.pad.array", json!({"part": "STACK", "at": [0, "5mm"], "count": 2, "pitch": ["3mm", 0], "size": ["2mm", "1mm"], "start": 3, "mask": "0.1mm"})).unwrap();
        assert_eq!((pad(&s, "3").expansion.mask, pad(&s, "4").expansion.mask), (Some(mm(0.1)), Some(mm(0.1))));
    }

    #[test]
    fn a_change_by_name_reaches_every_pad_of_it_and_one_by_id_only_that_pad() {
        let mut s = crate::session();
        s.run("part.new", json!({"id": "SPLIT"})).unwrap();
        s.run("part.pad.array", json!({"part": "SPLIT", "at": [0, 0], "count": 4, "pitch": ["3mm", 0], "size": ["2mm", "1mm"]})).unwrap();
        // Pads 1 to 3 become a thermal pad in three pieces, all named 9.
        for i in s.editing[0].footprint.items.iter_mut().take(3) {
            if let pcb::Kind::Pad(q) = &mut i.kind {
                q.name = "9".into();
            }
        }
        let ids: Vec<u64> = s.editing[0].footprint.items.iter().map(|i| i.id.0).collect();
        let all = |s: &Session| pads(&s.editing[0].footprint).cloned().collect::<Vec<_>>();
        let before = all(&s);
        let r = s.run("part.pad.set", json!({"part": "SPLIT", "pad": "9", "size": ["1.5mm", "1.4mm"], "shape": "round", "hole": "0.5mm", "mask": "0.1mm", "paste": "-0.1mm"})).unwrap();
        assert_eq!(r, json!({"pad": "9", "changed": 3}));
        let r = s.run("part.pads.set", json!({"part": "SPLIT", "pads": ["9", {"pad": "9", "id": ids[0]}], "slot": "0.8mm"})).unwrap();
        assert_eq!(r["changed"], 3, "each pad counts once");
        let now = all(&s);
        for (q, was) in now.iter().zip(&before).take(3) {
            assert_eq!((q.at, q.size, q.shape), (was.at, pt(mm(1.5), mm(1.4)), pcb::PadShape::Round));
            assert_eq!(q.hole.as_ref().map(|h| (h.diameter, h.slot)), Some((mm(0.5), Some(mm(0.8)))));
            assert_eq!((q.expansion.mask, q.expansion.paste), (Some(mm(0.1)), Some(-mm(0.1))));
        }
        assert_eq!(now[3], before[3], "another name stays as it is");

        // A position by the name alone says which ids to choose from, and changes nothing.
        for (id, p) in [
            ("part.pad.set", json!({"part": "SPLIT", "pad": "9", "at": [0, "5mm"], "size": ["3mm", "3mm"]})),
            ("part.pads.set", json!({"part": "SPLIT", "pads": ["4", {"pad": "9", "at": [0, "5mm"]}], "size": ["3mm", "3mm"]})),
        ] {
            let e = s.run(id, p).unwrap_err().to_string();
            assert!(e.contains("3 pads named 9") && e.contains(&format!("\"id\": {}", ids[0])) && e.contains(&ids[2].to_string()), "{e}");
            assert_eq!(all(&s), now);
        }
        s.run("part.pad.set", json!({"part": "SPLIT", "pad": "9", "id": ids[1], "at": [0, "5mm"], "mask": "rule"})).unwrap();
        s.run("part.pads.set", json!({"part": "SPLIT", "pads": [{"pad": "9", "id": ids[2], "at": [0, "7mm"]}, {"pad": "9", "id": ids[0], "at": [0, "9mm"]}]})).unwrap();
        let moved = all(&s);
        assert_eq!(moved.iter().map(|q| q.at).collect::<Vec<_>>(), [pt(0, mm(9.0)), pt(0, mm(5.0)), pt(0, mm(7.0)), before[3].at]);
        assert_eq!(moved[..3].iter().map(|q| q.expansion.mask).collect::<Vec<_>>(), [Some(mm(0.1)), None, Some(mm(0.1))], "with an id, every field is for that pad");
        // An id of another pad, or one id for a whole list, is refused.
        assert!(s.run("part.pad.set", json!({"part": "SPLIT", "pad": "9", "id": ids[3], "at": [0, 0]})).unwrap_err().to_string().contains("not a pad named 9"));
        assert!(s.run("part.pads.set", json!({"part": "SPLIT", "pads": ["4", "9"], "id": ids[0], "mask": 0})).unwrap_err().to_string().contains("own object"));
        // One piece that cannot take the change leaves the others alone, and is named.
        s.run("part.pad.add", json!({"part": "SPLIT", "at": [0, 0], "size": ["1mm", "1mm"], "name": "S"})).unwrap();
        if let pcb::Kind::Pad(q) = &mut s.editing[0].footprint.items[4].kind {
            q.name = "9".into();
        }
        let mixed = all(&s);
        let e = s.run("part.pad.set", json!({"part": "SPLIT", "pad": "9", "slot": "0.9mm"})).unwrap_err().to_string();
        assert!(e.contains("has no hole") && e.contains("one of the 4 pads named 9"), "{e}");
        assert_eq!(all(&s), mixed);
        s.run("part.pad.set", json!({"part": "SPLIT", "pad": "9", "name": "EP"})).unwrap();
        assert_eq!(all(&s).iter().filter(|q| q.name == "EP").count(), 4);
    }

    #[test]
    fn a_thermal_pad_changes_alone_by_id_and_keeps_its_vias() {
        let mut s = crate::session();
        s.run("part.new", json!({"id": "QFN"})).unwrap();
        s.run("part.pad.add", json!({"part": "QFN", "name": "17", "at": [0, 0], "size": ["3mm", "2mm"]})).unwrap();
        s.run("part.pad.array", json!({"part": "QFN", "start": 1, "at": ["-1mm", 0], "count": 3, "pitch": ["1mm", 0], "size": ["0.5mm", "0.5mm"], "shape": "round", "hole": "0.2mm"})).unwrap();
        for i in &mut s.editing[0].footprint.items {
            if let pcb::Kind::Pad(q) = &mut i.kind {
                q.name = "17".into();
            }
        }
        let before = s.editing[0].footprint.clone();
        let id = |n: usize| before.items[n].id.0;
        let r = s.run("part.pad.set", json!({"part": "QFN", "pad": "17", "id": id(0), "size": ["3.4mm", "2mm"], "shape": "rect", "angle": 90, "paste": "-0.1mm"})).unwrap();
        assert_eq!(r["changed"], 1);
        let now = s.editing[0].footprint.clone();
        assert_eq!((pad(&s, "17").size, pad(&s, "17").angle), (pt(mm(3.4), mm(2.0)), 90.0));
        assert_eq!(now.items[1..], before.items[1..], "the vias stay as they were");
        // One via leaves the group, and a slot by name is refused for the pad with no hole.
        s.run("part.pads.set", json!({"part": "QFN", "pads": [{"pad": "17", "id": id(2), "name": "V"}, {"pad": "17", "id": id(3)}], "hole": "0.3mm"})).unwrap();
        let hole = |s: &Session| pads(&s.editing[0].footprint).map(|q| (q.name.clone(), q.hole.as_ref().map(|h| h.diameter))).collect::<Vec<_>>();
        assert_eq!(hole(&s), [("17", None), ("17", Some(mm(0.2))), ("V", Some(mm(0.3))), ("17", Some(mm(0.3)))].map(|(n, h)| (n.to_string(), h)));
        assert!(s.run("part.pad.set", json!({"part": "QFN", "pad": "17", "slot": "0.4mm"})).unwrap_err().to_string().contains("give an `id`"));
        s.run("edit.undo", json!({})).unwrap();
        assert_eq!(s.editing[0].footprint, now);
        s.run("edit.undo", json!({})).unwrap();
        assert_eq!(s.editing[0].footprint, before);
    }

    #[test]
    fn several_pads_change_in_one_step_or_not_at_all() {
        let mut s = crate::session();
        s.run("part.new", json!({"id": "PADS"})).unwrap();
        s.run("part.pad.array", json!({"part": "PADS", "at": [0, 0], "count": 3, "pitch": ["3mm", 0], "size": ["2mm", "1mm"]})).unwrap();
        let before = s.editing[0].footprint.clone();
        let edits = s.edits;
        let out = s.run("part.pads.set", json!({"part": "PADS", "pads": ["1", {"pad": "2", "shape": "round", "name": "9"}], "size": ["1mm", "1mm"], "shape": "octagon", "mask": "0.1mm"})).unwrap();
        assert_eq!((&out["pads"], s.edits), (&json!(["1", "9"]), edits + 1));
        assert_eq!((pad(&s, "1").shape, pad(&s, "9").shape), (pcb::PadShape::Octagon, pcb::PadShape::Round), "a pad's own shape wins");
        for n in ["1", "9"] {
            assert_eq!((pad(&s, n).size, pad(&s, n).expansion.mask), (pt(mm(1.0), mm(1.0)), Some(mm(0.1))));
        }
        assert_eq!(pad(&s, "3").size, pt(mm(2.0), mm(1.0)));
        let got = s.editing[0].footprint.clone();
        for (change, says) in [
            (json!({"pads": ["1", "7"], "size": ["3mm", "3mm"]}), "no pad 7"),
            (json!({"pads": ["1", "3"], "at": [0, 0]}), "own object"),
            (json!({"pads": [], "angle": 90}), "`pads` is empty"),
        ] {
            let mut p = change.clone();
            p["part"] = json!("PADS");
            let e = s.run("part.pads.set", p).unwrap_err().to_string();
            assert!(e.contains(says), "{change}: {e}");
            assert_eq!(s.editing[0].footprint, got, "{change} changed a pad");
        }
        s.run("edit.undo", json!({})).unwrap();
        assert_eq!(s.editing[0].footprint, before);
    }

    #[test]
    fn several_pins_change_in_one_step_or_not_at_all() {
        let mut s = crate::session();
        s.run("part.new", json!({"id": "BULK"})).unwrap();
        for n in 1..=4 {
            s.run("part.pin.add", json!({"part": "BULK", "at": ["-300mil", format!("{}mil", -100 * n)], "side": "left"})).unwrap();
        }
        let edits = s.edits;
        let out = s.run("part.pins.set", json!({"part": "BULK", "pins": ["1", "2", {"pin": "3", "name": "EN", "type": "in"}, {"pin": "4", "number": "9"}], "type": "power", "length": "100mil", "hidden": true})).unwrap();
        assert_eq!(out["pins"], json!(["1", "2", "3", "9"]));
        assert_eq!(s.edits, edits + 1, "one undo step");
        let pins = |s: &Session| s.editing[0].symbol.pins.iter().map(|p| (p.number.clone(), p.name.clone(), coppercraft_parts::pin_type_name(p.electrical), p.length, p.hidden, p.hot())).collect::<Vec<_>>();
        let got = pins(&s);
        assert!(got.iter().all(|p| p.3 == mm(2.54) && p.4), "{got:?}");
        assert_eq!(got.iter().map(|p| p.2).collect::<Vec<_>>(), ["power", "power", "in", "power"], "a pin's own type wins");
        assert_eq!((got[2].1.as_str(), got[3].0.as_str()), ("EN", "9"));
        assert_eq!(got[0].5, pt(-mm(7.62), -mm(2.54)), "the electrical end stays where it was");
        // One bad pin leaves every pin as it was, and the refusal names the fix.
        for (change, says) in [
            (json!({"pins": ["1", "7"], "type": "in"}), "no matching pin 7"),
            (json!({"pins": ["1", {"pin": "2", "number": "9"}], "type": "in"}), "already has pin 9"),
            (json!({"pins": ["1", "2"], "number": "5"}), "put it in that pin's own object"),
            (json!({"pins": ["1", "2"], "length": 0}), "more than 0"),
            (json!({"pins": [], "type": "in"}), "`pins` is empty"),
        ] {
            let mut p = change.clone();
            p["part"] = json!("BULK");
            let e = s.run("part.pins.set", p).unwrap_err().to_string();
            assert!(e.contains(says), "{change}: {e}");
            assert_eq!(pins(&s), got, "{change} changed a pin");
        }
        s.run("edit.undo", json!({})).unwrap();
        assert!(pins(&s).iter().all(|p| p.2 == "passive" && !p.4), "undo takes every pin back");
    }

    #[test]
    fn footprint_text_fills_regions_and_keepouts_are_drawn() {
        let mut s = crate::session();
        s.run("part.new", json!({"id": "FP"})).unwrap();
        let add = |s: &mut Session, v: Value| s.run("part.graphic.add", v);
        add(&mut s, json!({"part": "FP", "shape": "text", "at": [0, "2mm"], "text": "+"})).unwrap();
        add(&mut s, json!({"part": "FP", "shape": "fill", "a": ["1mm", "1mm"], "b": [0, 0]})).unwrap();
        add(&mut s, json!({"part": "FP", "shape": "region", "points": [[0, 0], ["1mm", 0], [0, "1mm"]]})).unwrap();
        add(&mut s, json!({"part": "FP", "shape": "keepout", "points": [[0, 0], ["2mm", 0], ["2mm", "2mm"], [0, "2mm"]]})).unwrap();
        add(&mut s, json!({"part": "FP", "shape": "line", "points": [[0, 0], ["1mm", 0], ["1mm", "1mm"]]})).unwrap();
        let items = &s.editing[0].footprint.items;
        assert!(matches!(&items[0].kind, pcb::Kind::Text(t) if t.layer == pcb::Layer::TopOverlay && t.height == mm(1.0) && t.text == "+"));
        assert!(matches!(&items[1].kind, pcb::Kind::Fill { layer: pcb::Layer::Copper(0), a, b, .. } if *a == pt(0, 0) && *b == pt(mm(1.0), mm(1.0))));
        assert!(matches!(&items[2].kind, pcb::Kind::Region { layer: pcb::Layer::Copper(0), kind: pcb::RegionKind::Copper, .. }));
        assert!(matches!(&items[3].kind, pcb::Kind::Region { layer: pcb::Layer::KeepOut, kind: pcb::RegionKind::KeepOut, .. }));
        assert_eq!(items.len(), 6, "a polyline through three points is two lines");
        // Refusals say what to give instead, and change nothing.
        let e = add(&mut s, json!({"part": "FP", "shape": "region", "points": [[0, 0], ["1mm", 0]]})).unwrap_err().to_string();
        assert!(e.contains("three or more"), "{e}");
        let e = add(&mut s, json!({"part": "FP", "shape": "keepout", "layer": "silk", "points": [[0, 0], ["1mm", 0], [0, "1mm"]]})).unwrap_err().to_string();
        assert!(e.contains("keepout goes on top copper"), "{e}");
        assert!(add(&mut s, json!({"part": "FP", "shape": "text", "at": [0, 0]})).is_err());
        assert_eq!(s.editing[0].footprint.items.len(), 6);
    }

    #[test]
    fn symbol_polygons_ellipses_beziers_and_rounded_rectangles_are_drawn() {
        let mut s = crate::session();
        s.run("part.new", json!({"id": "SHAPES"})).unwrap();
        let add = |s: &mut Session, v: Value| s.run("part.shape.add", v).map(|r| r["index"].as_u64().unwrap());
        assert_eq!(add(&mut s, json!({"part": "SHAPES", "shape": "polygon", "points": [[0, 0], ["100mil", 0], [0, "100mil"]], "filled": true})).unwrap(), 0);
        add(&mut s, json!({"part": "SHAPES", "shape": "ellipse", "centre": [0, 0], "radius": ["80mil", "40mil"]})).unwrap();
        add(&mut s, json!({"part": "SHAPES", "shape": "bezier", "points": [[0, 0], ["50mil", "50mil"], ["100mil", "50mil"], ["150mil", 0]]})).unwrap();
        add(&mut s, json!({"part": "SHAPES", "shape": "round_rect", "a": [0, 0], "b": ["200mil", "100mil"], "corner": "30mil"})).unwrap();
        add(&mut s, json!({"part": "SHAPES", "shape": "line", "points": [[0, 0], ["100mil", 0], ["100mil", "100mil"]]})).unwrap();
        let shapes = &s.editing[0].symbol.shapes;
        assert!(matches!(&shapes[0], sch::Shape::Polygon { points, filled: true, .. } if points.len() == 3));
        assert!(matches!(&shapes[1], sch::Shape::Ellipse { radius, .. } if *radius == pt(mm(2.032), mm(1.016))));
        assert!(matches!(&shapes[2], sch::Shape::Bezier { points, .. } if points.len() == 4));
        assert!(matches!(&shapes[3], sch::Shape::RoundRect { radius, .. } if *radius == pt(762_000, 762_000)));
        assert!(matches!(&shapes[4], sch::Shape::Polyline { points, .. } if points.len() == 3));
        let e = add(&mut s, json!({"part": "SHAPES", "shape": "bezier", "points": [[0, 0], [1, 1], [2, 2]]})).unwrap_err().to_string();
        assert!(e.contains("4, 7, 10"), "{e}");
        assert!(add(&mut s, json!({"part": "SHAPES", "shape": "polygon", "points": [[0, 0], [1, 1]]})).unwrap_err().to_string().contains("3 or more"));
    }

    #[test]
    fn a_new_part_is_drawn_saved_and_placed() {
        let dir = std::env::temp_dir().join(format!("coppercraft-part-edit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = crate::session();
        s.run("sch.sheet.add", json!({"name": "Main"})).unwrap();
        s.run("project.save", json!({"path": dir.join("t.ccprj")})).unwrap();
        s.run("part.new", json!({"id": "HDR4", "prefix": "J", "description": "4 pin header"})).unwrap();
        for (i, name) in ["VCC", "SDA", "SCL", "GND"].iter().enumerate() {
            let y = format!("{}mil", 150 - 100 * i as i64);
            s.run("part.pin.add", json!({"part": "HDR4", "at": ["-400mil", y], "angle": 180, "name": name, "type": if i == 0 || i == 3 { "power" } else { "bidir" }})).unwrap();
        }
        s.run("part.shape.add", json!({"part": "HDR4", "shape": "rect", "a": ["-200mil", "250mil"], "b": ["200mil", "-250mil"]})).unwrap();
        s.run("part.shape.add", json!({"part": "HDR4", "shape": "arc", "centre": ["0mil", "0mil"], "radius": "50mil"})).unwrap();
        let r = s.run("part.pad.array", json!({"part": "HDR4", "at": ["0mm", "0mm"], "count": 4, "pitch": ["2.54mm", "0mm"], "size": ["1.7mm", "1.7mm"], "hole": "1mm"})).unwrap();
        assert_eq!(r["pads"], json!(["1", "2", "3", "4"]));
        s.run("part.pad.set", json!({"part": "HDR4", "pad": "1", "shape": "rect"})).unwrap();
        s.run("part.graphic.add", json!({"part": "HDR4", "shape": "rect", "a": ["-1.27mm", "1.27mm"], "b": ["8.89mm", "-1.27mm"]})).unwrap();
        let c = s.run("part.courtyard.fit", json!({"part": "HDR4"})).unwrap();
        assert!(c["courtyard"][0][0].as_i64().unwrap() < -1_270_000);
        // Undo covers the editor: the courtyard goes, then comes back.
        s.undo().unwrap();
        assert!(!open_part(&mut s, "HDR4").unwrap().footprint.items.iter().any(|i| matches!(&i.kind, pcb::Kind::Track { layer, .. } if *layer == pcb::Layer::COURTYARD)));
        s.redo().unwrap();
        // Refusals say what to do.
        assert!(s.run("part.pin.add", json!({"part": "HDR4", "at": [0, 0], "number": "1"})).unwrap_err().to_string().contains("already has pin 1"));
        assert!(s.run("part.pad.add", json!({"part": "HDR4", "at": [0, 0], "size": ["1mm", "1mm"], "hole": "1.2mm"})).unwrap_err().to_string().contains("does not fit"));
        assert!(s.run("part.pin.set", json!({"part": "NOPE", "pin": "1"})).unwrap_err().to_string().contains("not open"));
        let saved = s.run("part.save", json!({"part": "HDR4"})).unwrap();
        assert!(coppercraft_parts::cclib::load(&dir.join("t.cclib")).unwrap().iter().any(|p| p.id == "HDR4"), "{saved}");
        assert_eq!(saved["verified"], "no");
        let placed = s.run("sch.place.part", json!({"sheet": 0, "part": "HDR4", "at": ["1000mil", "1000mil"]})).unwrap();
        assert!(placed["pins"].as_array().unwrap().len() == 4, "{placed}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn saved_project(name: &str) -> (Session, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("coppercraft-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = crate::session();
        s.run("sch.sheet.add", json!({"name": "Main"})).unwrap();
        s.run("project.save", json!({"path": dir.join("t.ccprj")})).unwrap();
        (s, dir)
    }

    fn two_pin_part(s: &mut Session, id: &str, mpn: &str) {
        s.run("part.new", json!({"id": id, "prefix": "U", "mpn": mpn})).unwrap();
        s.run("part.pin.add", json!({"part": id, "at": ["-300mil", "0mil"], "side": "left", "name": "A"})).unwrap();
        s.run("part.pin.add", json!({"part": id, "at": ["300mil", "0mil"], "side": "right", "name": "B"})).unwrap();
    }

    #[test]
    fn parameters_are_set_removed_saved_and_reach_placed_parts() {
        let (mut s, dir) = saved_project("part-params");
        two_pin_part(&mut s, "FILT-1", "");
        let r = s.run("part.param.set", json!({"part": "FILT-1", "name": "Tolerance", "value": "1%"})).unwrap();
        assert_eq!(r["params"], json!([{"name": "Tolerance", "value": "1%"}]));
        // A second spelling changes the same parameter in place; several can be given at once.
        s.run("part.param.set", json!({"part": "FILT-1", "params": {"tolerance": "5%", "Voltage": "50V"}})).unwrap();
        let p = open_part(&mut s, "FILT-1").unwrap();
        assert_eq!(p.param("Tolerance"), Some("5%"));
        assert_eq!(p.params.len(), 2);
        // MPN is a field of the part, not a second copy in the list.
        s.run("part.param.set", json!({"part": "FILT-1", "name": "MPN", "value": "ABC-123"})).unwrap();
        let p = open_part(&mut s, "FILT-1").unwrap();
        assert_eq!(p.mpn, "ABC-123");
        assert!(p.param("MPN").is_none());
        s.run("part.param.remove", json!({"part": "FILT-1", "name": "VOLTAGE"})).unwrap();
        let e = s.run("part.param.remove", json!({"part": "FILT-1", "name": "Voltage"})).unwrap_err().to_string();
        assert!(e.contains("no parameter") && e.contains("Tolerance"), "{e}");
        assert!(s.run("part.param.set", json!({"part": "FILT-1", "name": "X"})).unwrap_err().to_string().contains("both `name` and `value`"));
        assert!(s.run("part.param.set", json!({"part": "FILT-1"})).unwrap_err().to_string().contains("nothing to set"));
        s.run("part.save", json!({"part": "FILT-1"})).unwrap();
        let saved = coppercraft_parts::cclib::load(&dir.join("t.cclib")).unwrap();
        assert_eq!(saved.iter().find(|p| p.id == "FILT-1").unwrap().param("Tolerance"), Some("5%"));
        s.run("sch.place.part", json!({"sheet": 0, "part": "FILT-1", "at": ["1000mil", "1000mil"]})).unwrap();
        let comp = s.project.sch_components().next().unwrap().1.clone();
        assert_eq!(coppercraft_model::param(&comp.params, "Tolerance"), Some("5%"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn saving_a_second_part_with_the_same_mpn_is_refused_with_both_names() {
        let (mut s, dir) = saved_project("part-dup-mpn");
        two_pin_part(&mut s, "AMP-A", "OPA-1");
        s.run("part.save", json!({"part": "AMP-A"})).unwrap();
        two_pin_part(&mut s, "AMP-B", "opa-1");
        let e = s.run("part.save", json!({"part": "AMP-B"})).unwrap_err().to_string();
        assert!(e.contains("AMP-A") && e.contains("AMP-B") && e.contains("allow_duplicate_mpn"), "{e}");
        // Re-saving the part itself is not a duplicate.
        s.run("part.save", json!({"part": "AMP-A"})).unwrap();
        s.run("part.save", json!({"part": "AMP-B", "allow_duplicate_mpn": true})).unwrap();
        // Once both are in the file, editing one is not refused again, only warned about.
        let r = s.run("part.save", json!({"part": "AMP-B"})).unwrap();
        assert!(r["duplicate_mpn"].as_str().is_some_and(|w| w.contains("AMP-A")), "{r}");
        // A part with no MPN never counts.
        two_pin_part(&mut s, "BLANK-1", "");
        two_pin_part(&mut s, "BLANK-2", "");
        s.run("part.save", json!({"part": "BLANK-1"})).unwrap();
        s.run("part.save", json!({"part": "BLANK-2"})).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn shared_pin_numbers_can_be_edited_and_removed_by_unit_and_row() {
        let mut s = crate::session();
        s.run("part.new", json!({"id": "SHARED", "prefix": "U"})).unwrap();
        s.run("part.pin.add", json!({"part": "SHARED", "at": [0, 0], "number": "1", "name": "Common"})).unwrap();
        s.run("part.unit.add", json!({"part": "SHARED"})).unwrap();
        let part = open_part(&mut s, "SHARED").unwrap();
        part.units[1].pins = vec![part.units[0].pins[0].clone(), part.units[0].pins[0].clone()];
        s.run("part.pin.set", json!({"part": "SHARED", "pin": "1", "unit": 2, "index": 1, "name": "Second row"})).unwrap();
        let part = open_part(&mut s, "SHARED").unwrap();
        assert_eq!(part.units[0].pins[0].name, "Common");
        assert_eq!(part.units[1].pins[0].name, "Common");
        assert_eq!(part.units[1].pins[1].name, "Second row");

        assert!(s.run("part.pin.remove", json!({"part": "SHARED", "pin": "9", "unit": 2, "index": 1})).is_err());
        s.run("part.pin.remove", json!({"part": "SHARED", "pin": "1", "unit": 2, "index": 1})).unwrap();
        let part = open_part(&mut s, "SHARED").unwrap();
        assert_eq!(part.units.iter().map(|unit| unit.pins.len()).collect::<Vec<_>>(), [1, 1]);
        assert_eq!(part.symbol, part.units[0]);
    }

    #[test]
    fn a_footprint_is_generated_from_datasheet_numbers_and_kept_for_review() {
        let mut s = crate::session();
        s.run("part.new", json!({"id": "OPA", "prefix": "U"})).unwrap();
        let r = s.run("part.footprint.generate", json!({"part": "OPA", "kind": "soic", "dims": {"pins": 8, "span": [5.8, 6.2]}})).unwrap();
        assert_eq!(r["pads"], 8);
        let p = open_part(&mut s, "OPA").unwrap();
        let src = p.footprint_source.clone().unwrap();
        assert_eq!(src["dims"]["span"], json!([5.8, 6.2]));
        assert!(src["standard"].as_str().unwrap().contains("IPC-7351B"));
        assert!(p.verified.is_none());
        let saved: coppercraft_parts::Part = serde_json::from_str(&serde_json::to_string(&*p).unwrap()).unwrap();
        assert_eq!(saved.footprint_source, Some(src));
        let e = s.run("part.footprint.generate", json!({"part": "OPA", "kind": "qfp", "dims": {"pins": 32}})).unwrap_err().to_string();
        assert!(e.contains("pitch"), "{e}");
        assert_eq!(open_part(&mut s, "OPA").unwrap().footprint.name, "SOIC-8_3.9x4.9mm_P1.27mm", "a refused generate changes nothing");
    }

    #[test]
    fn the_footprint_wizard_takes_a_density_level() {
        let mut s = crate::session();
        s.run("part.new", json!({"id": "OPA", "prefix": "U"})).unwrap();
        let dims = json!({"pins": 8, "span": [5.8, 6.2], "lead_len": [0.4, 1.27], "lead_w": [0.31, 0.51]});
        let pad1 = |s: &mut Session| open_part(s, "OPA").unwrap().footprint.items.iter().find_map(|i| match &i.kind { pcb::Kind::Pad(p) if p.name == "1" => Some(p.size.x), _ => None }).unwrap();
        let r = s.run("part.footprint.generate", json!({"part": "OPA", "kind": "soic", "density": "A", "dims": dims})).unwrap();
        assert_eq!(r["source"]["density"], "A");
        assert!(r["source"]["standard"].as_str().unwrap().contains("density A (most)"));
        let most = pad1(&mut s);
        s.run("part.footprint.generate", json!({"part": "OPA", "kind": "soic", "density": "least", "dims": dims})).unwrap();
        assert!(pad1(&mut s) < most, "density C lands are shorter than A");
        let e = s.run("part.footprint.generate", json!({"part": "OPA", "kind": "soic", "density": "X", "dims": dims})).unwrap_err().to_string();
        assert!(e.contains("A (most)"), "{e}");
        assert!(open_part(&mut s, "OPA").unwrap().verified.is_none(), "a wizard part is unverified");
    }

    #[test]
    fn a_symbol_is_laid_out_from_a_pasted_pin_table() {
        let mut s = crate::session();
        s.run("part.new", json!({"id": "AMP", "prefix": "U"})).unwrap();
        let r = s.run("part.symbol.from_pins", json!({"part": "AMP", "table": "1\tOUT\tout\n2\tV-\tpower\n3\tIN+\tin\n4\tIN-\tin\n5\tV+\tpower"})).unwrap();
        assert_eq!((r["left"].as_u64(), r["right"].as_u64(), r["top"].as_u64(), r["bottom"].as_u64()), (Some(2), Some(1), Some(1), Some(1)));
        let r = s.run("part.symbol.from_pins", json!({"part": "AMP", "pins": [{"number": 1, "name": "A", "type": "in", "side": "right"}]})).unwrap();
        assert_eq!(r["right"], 1);
        assert_eq!(open_part(&mut s, "AMP").unwrap().symbol.pins[0].number, "1");
        let e = s.run("part.symbol.from_pins", json!({"part": "AMP", "table": "1,A\n1,B"})).unwrap_err().to_string();
        assert!(e.contains("twice"), "{e}");
        assert_eq!(open_part(&mut s, "AMP").unwrap().symbol.pins.len(), 1, "a refused table changes nothing");
    }

    /// A QFN's exposed pad is numbered after the last lead; a pin table that calls it EP is
    /// caught by both from_pins and the generator, naming the pin and the pad.
    #[test]
    fn a_pin_with_no_pad_and_a_pad_with_no_pin_are_named() {
        let mut s = crate::session();
        s.run("part.new", json!({"id": "HUB", "prefix": "U"})).unwrap();
        let dims = json!({"pins": 16, "pitch": 0.5, "body": [2.9, 3.1], "lead_len": [0.3, 0.5], "lead_w": [0.18, 0.3], "ep": [1.68, 1.68]});
        // No pins yet: nothing to compare against.
        let r = s.run("part.footprint.generate", json!({"part": "HUB", "kind": "qfn", "dims": dims})).unwrap();
        assert_eq!(r["pads"], 17);
        assert!(r.get("warning").is_none(), "{r}");
        let table = |ep: &str| (1..=16).map(|n| format!("{n},P{n},passive\n")).collect::<String>() + &format!("{ep},GND,power");
        let r = s.run("part.symbol.from_pins", json!({"part": "HUB", "table": table("EP")})).unwrap();
        let w = r["warning"].as_str().unwrap_or_default();
        assert!(w.contains("pins with no pad: EP") && w.contains("pads with no pin: 17"), "{r}");
        assert_eq!((r["pins_without_pads"].clone(), r["pads_without_pins"].clone()), (json!(["EP"]), json!(["17"])));
        // Keeping the name EP in the generator matches that table.
        let r = s.run("part.footprint.generate", json!({"part": "HUB", "kind": "qfn", "dims": {"pins": 16, "pitch": 0.5, "body": [2.9, 3.1], "lead_len": [0.3, 0.5], "lead_w": [0.18, 0.3], "ep": [1.68, 1.68], "ep_name": "EP"}})).unwrap();
        assert!(r.get("warning").is_none(), "{r}");
        // The datasheet's number matches the default.
        s.run("part.footprint.generate", json!({"part": "HUB", "kind": "qfn", "dims": dims})).unwrap();
        let r = s.run("part.symbol.from_pins", json!({"part": "HUB", "table": table("17")})).unwrap();
        assert!(r.get("warning").is_none(), "{r}");
        s.run("part.pin.remove", json!({"part": "HUB", "pin": "3"})).unwrap();
        let r = s.run("part.footprint.generate", json!({"part": "HUB", "kind": "qfn", "dims": dims})).unwrap();
        assert_eq!(r["pads_without_pins"], json!(["3"]), "{r}");
        assert!(r["warning"].as_str().unwrap_or_default().contains("pads with no pin: 3"), "{r}");
    }

    #[test]
    fn editing_a_builtin_makes_an_unverified_copy_that_placing_uses() {
        let dir = std::env::temp_dir().join(format!("coppercraft-part-copy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = crate::session();
        s.run("sch.sheet.add", json!({"name": "Main"})).unwrap();
        s.run("project.save", json!({"path": dir.join("t.ccprj")})).unwrap();
        let o = s.run("part.open", json!({"part": "RES-0603"})).unwrap();
        assert_eq!((o["part"].as_str(), o["copy"].as_bool()), (Some("RES-0603-EDIT"), Some(true)));
        assert_eq!(s.library.get("RES-0603").unwrap().trust().label(), "reference-checked");
        s.run("part.pad.set", json!({"part": "RES-0603-EDIT", "pad": "1", "size": ["1.2mm", "1mm"]})).unwrap();
        assert!(open_part(&mut s, "RES-0603-EDIT").unwrap().verified.is_none());
        s.run("part.save", json!({"part": "RES-0603-EDIT"})).unwrap();
        let wide = s.library.get("RES-0603-EDIT").unwrap();
        assert_eq!(pads(&wide.footprint).find(|p| p.name == "1").unwrap().size.x, 1_200_000);
        // Saving again after another edit replaces the library copy.
        s.run("part.pad.set", json!({"part": "RES-0603-EDIT", "pad": "2", "size": ["1.2mm", "1mm"]})).unwrap();
        s.run("part.save", json!({"part": "RES-0603-EDIT"})).unwrap();
        assert_eq!(s.library.parts.iter().filter(|p| p.id == "RES-0603-EDIT").count(), 1);
        assert_eq!(pads(&s.library.get("RES-0603-EDIT").unwrap().footprint).find(|p| p.name == "2").unwrap().size.x, 1_200_000);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

cmd!(PART_COMPARE_LAND_PATTERN, "part.compare_land_pattern", "Compare Land Pattern", "Check a part's pads against the manufacturer's recommended land pattern recorded with it: opens the part in the footprint editor (a built-in opens as an editable copy), which draws the datasheet pads as outlines over ours, and returns a table of each pad's difference in position and size in mm (ours minus the datasheet's). A person can then judge the footprint against the datasheet page named in `document`. Edit the pads and run it again to see the table change. Nothing is marked verified.", edits: true,
    example: json!({"part": "LM358DR"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { part: String }
        let a: A = params("part.compare_land_pattern", v)?;
        super::footprint::needs_part(&a.part)?;
        let id = match s.editing.iter().find(|p| p.id.eq_ignore_ascii_case(&a.part)) {
            Some(p) => p.id.clone(),
            None => (PART_OPEN.run)(s, json!({"part": a.part}))?["part"].as_str().unwrap_or_default().to_string(),
        };
        let part = open_part(s, &id)?;
        let land = coppercraft_parts::datasheet::recorded_pads(part);
        if land.is_empty() {
            return Err(Error::Refused(format!("`{id}` has no datasheet land pattern recorded (only parts read from a datasheet by the library work have one); draw the pads from the datasheet's land pattern page instead")));
        }
        let src = part.footprint_source.clone().unwrap_or_default();
        let rows = coppercraft_parts::datasheet::rows(&part.footprint, &land);
        let r = |x: f64| (x * 1000.0).round() / 1000.0;
        let worst = rows.iter().map(|x| x.worst()).fold(0.0, f64::max);
        let table: Vec<Value> = rows.iter().map(|x| json!({"pad": x.pad, "dx": r(x.dx), "dy": r(x.dy), "dw": r(x.dw), "dh": r(x.dh), "missing": x.missing})).collect();
        let lines: Vec<String> = rows.iter().map(|x| if x.missing { format!("pad {}: missing from our footprint", x.pad) } else { format!("pad {}: dx {:+.3}  dy {:+.3}  dw {:+.3}  dh {:+.3}", x.pad, x.dx, x.dy, x.dw, x.dh) }).collect();
        Ok(json!({"part": id, "document": src["document"], "revision": src["revision"], "datasheet_dims": src["dims"], "pads": table, "worst_delta_mm": r(worst),
            "within_0.05mm": rows.iter().all(|x| !x.missing && x.worst() <= 0.05 + 1e-9), "table": lines.join("\n")}))
    });
