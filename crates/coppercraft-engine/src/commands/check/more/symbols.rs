//! Placed symbols whose pins do not add up: a number used twice, a display mode with other pins, or
//! a pin hidden on one unit only.

use super::{Ctx, Spot, View, report};
use crate::commands::check::ErcViolation;
use coppercraft_model::sch;
use std::collections::{BTreeMap, BTreeSet, HashSet};

/// The pins a placed unit draws: its own and the ones every unit shares.
fn drawn(c: &sch::Component) -> impl Iterator<Item = &sch::Pin> {
    c.symbol.pins.iter().filter(|pin| !pin.number.is_empty() && (pin.part == 0 || pin.part == c.part))
}

/// Two pins of one unit with the same number: the netlist keeps one of them.
pub(super) fn pins(v: &View, out: &mut Vec<ErcViolation>) {
    for item in &v.sheet.items {
        let sch::Kind::Component(c) = &item.kind else { continue };
        let mut numbers: HashSet<&str> = HashSet::new();
        if let Some(pin) = drawn(c).find(|pin| !numbers.insert(pin.number.as_str())) {
            report(out, "component_duplicate_pins", v.spot(item, c.placement.at), format!("{} on {} has two pins numbered {}; only one of them is in the netlist", c.designator, v.sheet.name, pin.number), format!("give each pin of {} its own number in the symbol (part.open {{\"part\": \"{}\"}}, then part.save), and update the placed part from the library", c.lib_ref, c.lib_ref));
        }
    }
}

/// Altium's name for display mode `n`.
fn mode(n: u32) -> String {
    if n == 0 { "Normal".into() } else { format!("Alternate {n}") }
}

/// A display mode of an imported part without the pins of its Normal mode, or with others.
pub(super) fn modes(v: &View, out: &mut Vec<ErcViolation>) {
    for item in &v.sheet.items {
        let sch::Kind::Component(c) = &item.kind else { continue };
        let Some(m) = &c.symbol.modes else { continue };
        let own: BTreeSet<&str> = drawn(c).map(|pin| pin.number.as_str()).collect();
        let all: BTreeMap<u32, BTreeSet<&str>> = m.others.iter().map(|(n, pins)| (*n, pins.iter().map(String::as_str).filter(|p| !p.is_empty()).collect())).chain([(m.shown, own)]).collect();
        let Some(normal) = all.get(&0) else { continue };
        for (n, pins) in all.iter().filter(|x| *x.0 != 0) {
            for (kind, word, odd) in [("extra_mode_pin", "extra", pins - normal), ("missing_mode_pin", "missing", normal - pins)] {
                if odd.is_empty() {
                    continue;
                }
                let s = if odd.len() == 1 { "" } else { "s" };
                let list = odd.iter().copied().collect::<Vec<_>>().join(", ");
                let message = format!("{} on {}: display mode {} of {} has {} {word} pin{s} against Normal: {list}", c.designator, v.sheet.name, mode(*n), c.design_item_id(), odd.len());
                let fix = format!("the netlist has the pins of the mode shown, {}: check those against the datasheet. To correct the other mode, edit the part in its Altium library, update the schematic there and import it again; if it is never used, mark the part with sch.place.no_erc {{\"sheet\": {}, \"at\": [{}, {}], \"violation\": \"{kind}\"}}", mode(m.shown), v.si, c.placement.at.x, c.placement.at.y);
                report(out, kind, v.spot(item, c.placement.at), message, fix);
            }
        }
    }
}

/// One pin number hidden on one unit of a part and shown on another.
pub(super) fn visibility(c: &Ctx, out: &mut Vec<ErcViolation>) {
    let mut first: BTreeMap<(&str, &str), (bool, u64)> = BTreeMap::new();
    let mut said = HashSet::new();
    for (si, sheet) in c.drawing.sheets.iter().enumerate() {
        for item in &sheet.items {
            let sch::Kind::Component(part) = &item.kind else { continue };
            if part.designator.is_empty() || part.designator.ends_with('?') {
                continue;
            }
            for pin in drawn(part) {
                let key = (part.designator.as_str(), pin.number.as_str());
                let (hidden, unit) = *first.entry(key).or_insert((pin.hidden, item.id.0));
                if hidden != pin.hidden && unit != item.id.0 && said.insert(key) {
                    let spot = Spot { sheet: si, id: item.id.0, at: part.placement.apply(pin.hot()) };
                    report(out, "pin_visibility_mismatch", spot, format!("pin {}.{} ({}) is hidden on one unit of {} and shown on another", part.designator, pin.number, pin.name, part.designator), format!("show or hide pin {} the same way on every unit of {} in the symbol (part.open {{\"part\": \"{}\"}}, then part.save)", pin.number, part.designator, part.lib_ref));
                }
            }
        }
    }
}
