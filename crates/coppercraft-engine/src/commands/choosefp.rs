//! Choosing an existing footprint for a part open in the editor, or for a placed component.
//! The footprint is always copied from a library part or a `.kicad_mod` file, never drawn here.

use crate::{Command, Error, Result, Session, params};
use coppercraft_model::{Param, pcb, sch};
use coppercraft_parts::{Part, Trust};
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeSet;

pub fn all() -> Vec<&'static Command> {
    vec![&PART_FOOTPRINT_USE]
}

/// The hidden component parameter naming the library part whose footprint was chosen for it.
const CHOICE: &str = "_Footprint";
/// The footprint name the choice gave, so it lapses when the sheet names another one.
const CHOICE_NAME: &str = "_FootprintName";

/// Pin numbers with no pad of that name, and pad names with no pin. Unnamed pads are
/// mechanical and need none.
pub fn pairing<'a>(pins: impl IntoIterator<Item = &'a str>, fp: &pcb::Footprint) -> (Vec<String>, Vec<String>) {
    let pins: BTreeSet<&str> = pins.into_iter().collect();
    let pads: BTreeSet<&str> = fp.items.iter().filter_map(|i| if let pcb::Kind::Pad(p) = &i.kind { Some(p.name.as_str()) } else { None }).filter(|n| !n.is_empty()).collect();
    (pins.difference(&pads).map(|s| s.to_string()).collect(), pads.difference(&pins).map(|s| s.to_string()).collect())
}

/// Plain words for a pin and pad mismatch; None when every pin has a pad and every pad a pin.
pub fn mismatch_text(pins_without_pad: &[String], pads_without_pin: &[String]) -> Option<String> {
    let mut out = vec![];
    if !pins_without_pad.is_empty() {
        out.push(format!("pins with no pad (they will not be connected on the board): {}", pins_without_pad.join(", ")));
    }
    if !pads_without_pin.is_empty() {
        out.push(format!("pads with no pin (they will have no net): {}", pads_without_pin.join(", ")));
    }
    (!out.is_empty()).then(|| out.join("; "))
}

/// The id of the library part a placed component's footprint was chosen from, while the choice
/// still stands: naming another footprint on the sheet, or back-annotating one, replaces it.
pub(crate) fn chosen_id(c: &sch::Component) -> Option<&str> {
    let name = coppercraft_model::param(&c.params, CHOICE_NAME)?;
    c.footprints.first().filter(|f| *f == name)?;
    coppercraft_model::param(&c.params, CHOICE)
}

/// The part whose footprint was chosen; None when there is no choice or the part is missing.
pub(super) fn chosen<'a>(s: &'a Session, c: &sch::Component) -> Option<&'a Part> {
    s.library.get(chosen_id(c)?)
}

/// Is the component's footprint another one than its library part was made (and checked) with?
/// A chosen footprint whose part is missing cannot be vouched for.
pub(super) fn changed(s: &Session, c: &sch::Component) -> bool {
    if chosen_id(c).is_none() { return false }
    let (Some(new), Some(own)) = (chosen(s, c), s.library.get(&c.lib_ref)) else { return true };
    !same_land(&new.footprint, &own.footprint)
}

fn same_land(a: &pcb::Footprint, b: &pcb::Footprint) -> bool {
    let pads = |f: &pcb::Footprint| f.items.iter().filter_map(|i| if let pcb::Kind::Pad(p) = &i.kind { let mut p = p.clone(); p.net = None; Some(p) } else { None }).collect::<Vec<_>>();
    a.name == b.name && pads(a) == pads(b)
}

/// Forget a chosen footprint, as when the component is changed to another part.
pub(super) fn forget(c: &mut sch::Component) {
    c.params.retain(|p| p.name != CHOICE && p.name != CHOICE_NAME);
}

fn set_param(ps: &mut Vec<Param>, name: &str, value: &str) {
    match ps.iter_mut().find(|p| p.name.eq_ignore_ascii_case(name)) {
        Some(p) => p.value = value.to_string(),
        None => ps.push(Param { name: name.into(), value: value.into() }),
    }
}

/// Record on a placed component that it now has `new`'s footprint, and what that does to its
/// trust: a footprint other than the one its own part was made with is Unverified.
pub(super) fn record(c: &mut sch::Component, new: &Part, own: Option<&Part>) {
    let trust = match own {
        Some(own) if same_land(&own.footprint, &new.footprint) => own.trust(),
        _ => Trust::Unverified,
    };
    set_param(&mut c.params, CHOICE, &new.id);
    set_param(&mut c.params, CHOICE_NAME, &new.footprint.name);
    set_param(&mut c.params, "Verified", trust.label());
}

/// The library part to take a footprint from: a part id, or a footprint name.
fn source(s: &Session, from: &str) -> Result<Part> {
    let part = super::docs::footprint_part(s, from).ok_or_else(|| Error::Refused(format!("no footprint or part `{from}` in the library (library.search finds parts and shows each one's footprint)")))?;
    if part.symbol_only() {
        return Err(Error::Refused(format!("`{}` has no footprint to copy; choose another part", part.id)));
    }
    Ok(part.clone())
}

cmd!(PART_FOOTPRINT_USE, "part.footprint.use", "Choose Footprint", "Give a part open in the editor an existing footprint: `from` is a library part id, a footprint name, or a `.kicad_mod` file. Its real pads and drawing are copied. The answer names pins with no pad and pads with no pin. The part becomes Unverified; save it with part.save.", edits: true,
    example: json!({"part": "RES-0603-WIDE", "from": "RES-0805"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { part: String, from: String }
        let a: A = params("part.footprint.use", v)?;
        super::part::open_part(s, &a.part)?;
        let (footprint, model3d, from) = if a.from.ends_with(".kicad_mod") {
            let text = std::fs::read_to_string(&a.from).map_err(|e| Error::Refused(format!("cannot read {}: {e}", a.from)))?;
            let p = coppercraft_kicad::import::parse_footprint(&text).map_err(Error::Refused)?;
            (p.footprint, p.model3d, a.from.clone())
        } else {
            let p = source(s, &a.from)?;
            // A model path relative to the other part's library would not be found from ours.
            let mut model = p.model3d.clone();
            if !model.is_empty() && !model.starts_with("${") && std::path::Path::new(&model).is_relative()
                && let Some(dir) = super::part_3d::library_dir(s, &p.id)
            {
                model = dir.join(&model).to_string_lossy().into_owned();
            }
            (p.footprint, model, p.id)
        };
        let part = super::part::edit(s, &a.part)?;
        part.footprint = footprint;
        part.model3d = model3d;
        // These described the footprint that was replaced.
        part.datasheet_rev.clear();
        part.footprint_source = None;
        let (no_pad, no_pin) = pairing(part.pins().map(|p| p.number.as_str()), &part.footprint);
        let mut out = super::part::summary(part);
        out["from"] = json!(from);
        if let Some(w) = mismatch_text(&no_pad, &no_pin) {
            out["warnings"] = json!([w]);
        }
        out["pins_without_pad"] = json!(no_pad);
        out["pads_without_pin"] = json!(no_pin);
        Ok(out)
    });

