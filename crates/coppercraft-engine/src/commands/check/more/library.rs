//! Placed parts against their footprint: a pin whose number no pad has reaches no copper.

use crate::Session;
use crate::commands::check::{ErcViolation, SchRef};
use crate::commands::choosefp::{land, pairing, pin_numbers};
use coppercraft_connect::erc_options::{ErcOptions, Level};
use coppercraft_model::sch;
use std::collections::HashSet;

const KIND: &str = "invalid_pin_mapping";

/// Components with a pin no pad of their footprint is named for, each said once. Only the
/// footprint the part goes on the board with is read: the one chosen for it, else its library
/// part's. A part in no library is left alone, as nothing here knows its pads.
pub(in crate::commands::check) fn pin_mappings(s: &Session) -> Vec<ErcViolation> {
    let Some(severity) = ErcOptions::from_params(&s.project.params).level(KIND, Level::Error).report_code() else { return vec![] };
    let sheets = coppercraft_connect::compiled(&s.project);
    let numbers = pin_numbers(&sheets);
    let mut said = HashSet::new();
    let mut out = vec![];
    for (si, sheet) in sheets.sheets.iter().enumerate() {
        let waived = |at| sheet.items.iter().any(|i| matches!(&i.kind, sch::Kind::NoErc { at: m, violation } if *m == at && violation.as_deref() == Some(KIND)));
        for item in &sheet.items {
            let sch::Kind::Component(c) = &item.kind else { continue };
            let (Some(part), Some(pins)) = (land(s, c), numbers.get(&c.designator)) else { continue };
            let (lost, _) = pairing(pins.iter().map(String::as_str), &part.footprint);
            if lost.is_empty() || c.designator.ends_with('?') || waived(c.placement.at) || !said.insert(c.designator.clone()) {
                continue;
            }
            let fp = &part.footprint.name;
            let message = format!("{} has pins with no pad of that number on footprint {fp}, so they connect to nothing on the board: {}", c.designator, lost.join(", "));
            let fix = format!("choose a footprint whose pads have those numbers (sch.tools.footprint_manager.set {{\"designators\": [\"{}\"], \"footprint\": ...}}), or correct the pin numbers or pad names of library part {} (part.open); if the pins are meant to have no pad, mark the part with sch.place.no_erc {{\"sheet\": {si}, \"at\": [{}, {}], \"violation\": \"{KIND}\"}}", c.designator, c.lib_ref, c.placement.at.x, c.placement.at.y);
            out.push(ErcViolation { kind: KIND, severity, message, fix, at: Some(c.placement.at), items: vec![SchRef { sheet: si, id: item.id.0, pin: None }] });
        }
    }
    out
}
