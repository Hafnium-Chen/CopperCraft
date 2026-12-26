//! Nets with nothing to drive them or nothing to receive them.
//!
//! Which part drives a net is a guess from its pins, so the checks only speak when every part the net
//! reaches is known: resistors, inductors, capacitors and test points.

use super::Ctx;
use crate::commands::check::{ErcViolation, PinInfo, SchRef};
use coppercraft_connect::{Net, PinNets, PinRef};
use coppercraft_model::sch::PinType;
use std::collections::{HashMap, HashSet};

struct Drive<'a> {
    c: &'a Ctx<'a>,
    /// The pins of each part.
    parts: HashMap<&'a str, Vec<&'a str>>,
    nets: PinNets<'a>,
}

/// The letters a designator starts with.
fn letters(d: &str) -> String {
    d.chars().take_while(char::is_ascii_alphabetic).collect::<String>().to_ascii_uppercase()
}

impl<'a> Drive<'a> {
    fn kind(&self, r: &PinRef) -> Option<&'a PinInfo> {
        self.c.pins.get(&(r.designator.clone(), r.pin.clone()))
    }

    /// Whether something that can set a level is on `net`, or behind a resistor, inductor or
    /// capacitor on it. A capacitor passes a signal but not the level of a supply.
    fn driven(&self, net: &'a Net, seen: &mut HashSet<&'a str>, through_capacitor: bool) -> bool {
        if !seen.insert(&net.name) {
            return false;
        }
        if !through_capacitor && self.c.powered.contains(net.name.as_str()) {
            return true;
        }
        net.pins.iter().any(|r| {
            match self.kind(r).map(|pi| pi.kind) {
                Some(PinType::Input) => return false,
                Some(PinType::Power) => return !through_capacitor,
                Some(PinType::Passive) => {}
                _ => return true,
            }
            let pins = self.parts.get(r.designator.as_str()).map_or(&[][..], |p| p.as_slice());
            match (letters(&r.designator).as_str(), pins) {
                ("TP", [_]) => false,
                (kind @ ("R" | "L" | "FB" | "C"), [a, b]) => {
                    let other = if *a == r.pin { b } else { a };
                    self.nets.get(&r.designator, other).is_some_and(|n| self.driven(n, seen, through_capacitor || kind == "C"))
                }
                _ => true,
            }
        })
    }
}

pub(super) fn check(c: &Ctx, out: &mut Vec<ErcViolation>) {
    let mut parts: HashMap<&str, Vec<&str>> = HashMap::new();
    for (d, n) in c.pins.keys() {
        parts.entry(d).or_default().push(n);
    }
    let drive = Drive { c, parts, nets: PinNets::new(c.netlist) };
    let item = |r: &PinRef, pi: &PinInfo| SchRef { sheet: pi.sheet, id: pi.id, pin: Some(format!("{}.{}", r.designator, r.pin)) };
    for net in &c.netlist.nets {
        let pins: Vec<(&PinRef, &PinInfo)> = net.pins.iter().filter_map(|r| Some((r, drive.kind(r)?))).collect();
        let listed = |pins: &[&(&PinRef, &PinInfo)]| pins.iter().map(|(r, _)| format!("{}.{}", r.designator, r.pin)).collect::<Vec<_>>().join(", ");
        let inputs: Vec<_> = pins.iter().filter(|(_, pi)| pi.kind == PinType::Input).collect();
        // Inputs with nothing else on the net are `undriven_input`.
        if let Some((_, first)) = inputs.first() && pins.iter().any(|(_, pi)| pi.kind == PinType::Passive) && !drive.driven(net, &mut HashSet::new(), false) {
            out.push(ErcViolation {
                kind: "no_driving_source",
                message: format!("net {}: nothing sets the level of input {}; it reaches only {}", net.name, listed(&inputs), pins.iter().filter(|(_, pi)| pi.kind != PinType::Input).map(|(r, _)| r.designator.as_str()).collect::<Vec<_>>().join(", ")),
                fix: format!("wire {} to the output, connector or supply that drives it (sch.connect), or give it a pull-up or pull-down resistor; if the pin needs only what is there, correct its electrical type in the symbol, or mark a wire of the net with sch.place.no_erc {{\"violation\": \"no_driving_source\"}}", net.name),
                at: Some(first.at),
                net: Some(net.name.clone()),
                items: inputs.iter().map(|(r, pi)| item(r, pi)).collect(),
                ..Default::default()
            });
        }
        let sends = |k: PinType| matches!(k, PinType::Output | PinType::OpenCollector | PinType::OpenEmitter | PinType::HiZ);
        if let Some((_, first)) = pins.first() && pins.len() == net.pins.len() && pins.iter().all(|(_, pi)| sends(pi.kind)) {
            let all: Vec<_> = pins.iter().collect();
            out.push(ErcViolation {
                kind: "no_load",
                message: format!("net {}: output {} goes nowhere, as no input or other part is on the net", net.name, listed(&all)),
                fix: format!("connect what should receive {} (sch.connect; check that its net labels are spelt the same), or delete the wire and mark the pin unused with sch.place.no_erc", net.name),
                at: Some(first.at),
                net: Some(net.name.clone()),
                items: pins.iter().map(|(r, pi)| item(r, pi)).collect(),
                ..Default::default()
            });
        }
    }
}
