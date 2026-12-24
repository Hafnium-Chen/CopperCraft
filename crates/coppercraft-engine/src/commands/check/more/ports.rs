//! Ports and sheet entries: a port name used once, a port or sheet entry nothing is wired to, and
//! a port sharing a net with a pin or port of a type the connection matrix reports.

use super::{Ctx, View, loc};
use crate::commands::check::{ErcViolation, SchRef};
use coppercraft_connect::erc_options::slot;
use coppercraft_connect::{NetScope, entry_point, port_ends};
use coppercraft_model::geom::Point;
use coppercraft_model::sch::{self, PortIo};
use std::collections::BTreeMap;

/// The connection matrix slot of "nothing connected".
const UNCONNECTED: usize = 16;

/// The connection matrix slot of a port type; a sheet entry's is four further on.
fn port_slot(io: PortIo) -> usize {
    match io {
        PortIo::Input => 8,
        PortIo::Output => 9,
        PortIo::Bidirectional => 10,
        PortIo::Unspecified | PortIo::OffSheet => 11,
    }
}

fn word(io: PortIo) -> &'static str {
    match io {
        PortIo::Input => "input",
        PortIo::Output => "output",
        PortIo::Bidirectional => "bidirectional",
        PortIo::Unspecified => "unspecified",
        PortIo::OffSheet => "off-sheet",
    }
}

/// A port type as `sch.erc.set_matrix` takes it; `what` is `Port` or `Sheet Entry`.
fn matrix_name(io: PortIo, what: &str) -> String {
    let io = ["Input", "Output", "Bidirectional", "Unspecified"][port_slot(io) - 8];
    format!("{io} {what}")
}

/// How often each port name is used on all the sheets, when ports join by name; else nothing.
pub(super) fn names<'a>(c: &'a Ctx) -> BTreeMap<&'a str, usize> {
    let mut out = BTreeMap::new();
    if coppercraft_connect::net_scope(c.p) == NetScope::Flat || !coppercraft_connect::hierarchical(c.p) {
        for sheet in &c.drawing.sheets {
            for item in &sheet.items {
                if let sch::Kind::Port(x) = &item.kind {
                    *out.entry(x.name.as_str()).or_default() += 1;
                }
            }
        }
    }
    out
}

/// Whether anything connects at `at`: a wire, bus or signal harness, a net label or power port, or
/// a pin end, port end or sheet entry of another object than `own`.
fn touched(v: &View, own: &sch::Item, at: Point) -> bool {
    v.wires.near(at, None) || v.buses.near(at, None) || v.harnesses.hit(at) || super::harness::touches(v, own, at)
        || v.sheet.items.iter().any(|i| match &i.kind {
            sch::Kind::NetLabel(l) => l.at == at,
            sch::Kind::PowerPort(x) => x.at == at,
            sch::Kind::HarnessConnector(h) => coppercraft_connect::harness::exit_point(h) == at || h.entries.iter().any(|e| coppercraft_connect::harness::entry_point(h, e) == at),
            _ => false,
        })
}

fn push(out: &mut Vec<ErcViolation>, kind: &'static str, level: coppercraft_connect::erc_options::Level, at: Point, items: Vec<SchRef>, message: String, fix: String) {
    if let Some(severity) = level.report_code() {
        out.push(ErcViolation { kind, severity, message, fix, at: Some(at), items });
    }
}

pub(super) fn check(c: &Ctx, v: &View, names: &BTreeMap<&str, usize>, out: &mut Vec<ErcViolation>) {
    let item_ref = |item: &sch::Item| SchRef { sheet: v.si, id: item.id.0, pin: None };
    let ports: Vec<(&sch::Item, &sch::Port)> = v.sheet.items.iter().filter_map(|i| if let sch::Kind::Port(x) = &i.kind { Some((&**i, x)) } else { None }).collect();
    for (item, x) in &ports {
        let place = format!("on {} at {}", v.sheet.name, loc(x.at));
        let mark = |kind: &str| format!("sch.place.no_erc {{\"sheet\": {}, \"at\": [{}, {}], \"violation\": \"{kind}\"}}", v.si, x.at.x, x.at.y);
        if !x.name.is_empty() && names.get(x.name.as_str()) == Some(&1) {
            super::report(out, "port_no_match", v.spot(item, x.at), format!("port {} {place} is the only port of that name, so it joins nothing", x.name), format!("place a port named {} on the sheet it should reach (sch.place.port), rename this one to match (sch.set_property {{\"name\": \"name\"}}), or mark it as meant with {}", x.name, mark("port_no_match")));
        }
        if !port_ends(x).iter().any(|e| touched(v, item, *e)) {
            push(out, "unconnected_object", c.opts.matrix[port_slot(x.io)][UNCONNECTED], x.at, vec![item_ref(item)], format!("port {} {place} is wired to nothing", x.name), format!("end a wire on the port (sch.place.wire, or sch.connect to a pin), delete the port (sch.delete), or mark it as meant with {}; to stop reporting every such port: sch.erc.set_matrix {{\"a\": \"{}\", \"b\": \"Unconnected\", \"level\": \"No Report\"}}", mark("unconnected_object"), matrix_name(x.io, "Port")));
        }
        // What shares the port's net on this sheet. Across sheets an output meets an input by design.
        let pins = c.netlist.items.get(&(v.si, item.id)).and_then(|n| c.netlist.get(n)).map_or(&[][..], |n| n.pins.as_slice());
        let pins = pins.iter().filter_map(|r| {
            let pi = c.pins.get(&(r.designator.clone(), r.pin.clone())).filter(|pi| pi.sheet == v.si)?;
            let name = format!("{}.{}", r.designator, r.pin);
            Some((format!("{:?} pin {name}", pi.kind), format!("{:?}", pi.kind), slot(pi.kind), SchRef { sheet: pi.sheet, id: pi.id, pin: Some(name) }))
        });
        let group = c.netlist.port_groups.get(&(v.si, item.id));
        let others = ports.iter().filter(|(o, _)| o.id > item.id && group.is_some() && c.netlist.port_groups.get(&(v.si, o.id)) == group).map(|(o, y)| (format!("{} port {}", word(y.io), y.name), matrix_name(y.io, "Port"), port_slot(y.io), item_ref(o)));
        for (what, cell, other, r) in pins.chain(others).collect::<Vec<_>>() {
            let fix = format!("if a type is wrong, change the port's (sch.set_property {{\"name\": \"io\"}}) or the pin's in its library part; if the two are meant to meet, stop reporting the pair with sch.erc.set_matrix {{\"a\": \"{}\", \"b\": \"{cell}\", \"level\": \"No Report\"}}, or mark this port with {}", matrix_name(x.io, "Port"), mark("connection_problem"));
            push(out, "connection_problem", c.opts.matrix[port_slot(x.io)][other], x.at, vec![item_ref(item), r], format!("{} port {} {place} shares a net with {what}", word(x.io), x.name), fix);
        }
    }
    for item in &v.sheet.items {
        let sch::Kind::SheetSymbol(ss) = &item.kind else { continue };
        for e in &ss.entries {
            let at = entry_point(ss, e);
            if !touched(v, item, at) {
                push(out, "unconnected_object", c.opts.matrix[port_slot(e.io) + 4][UNCONNECTED], at, vec![item_ref(item)], format!("sheet entry {} of sheet symbol {} on {} at {} is wired to nothing", e.name, ss.name, v.sheet.name, loc(at)), format!("end a wire on the entry (sch.place.wire), remove it from the sheet symbol, or mark it as meant with sch.place.no_erc {{\"sheet\": {}, \"at\": [{}, {}], \"violation\": \"unconnected_object\"}}; to stop reporting every such entry: sch.erc.set_matrix {{\"a\": \"{}\", \"b\": \"Unconnected\", \"level\": \"No Report\"}}", v.si, at.x, at.y, matrix_name(e.io, "Sheet Entry")));
            }
        }
    }
}
