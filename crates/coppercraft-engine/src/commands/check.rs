//! Checks: schematic ERC and the whole-design fab-readiness verdict.

use super::{P, push_sch};
use crate::{Command, Error, Session, params};
use coppercraft_connect::erc_options::{ErcOptions, KINDS, Level, SLOTS, slot};
use coppercraft_model::contact::{CONTACT_REACH, ROUNDING};
use coppercraft_model::geom::{Point, Rect, RectGrid, distance_to_segment, ring_contains, to_mm};
use coppercraft_model::sch::PinType;
use coppercraft_model::{Project, param, pcb, sch};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};

mod more;
pub use more::{NO_ERC_RULES, erc_with_suppressed, title};

pub fn all() -> Vec<&'static Command> {
    vec![&SCH_ERC, &SCH_NO_ERC, &SCH_ERC_OPTIONS, &SCH_ERC_SET_LEVEL, &SCH_ERC_SET_MATRIX, &SCH_ERC_RESET, &DESIGN_CHECK]
}

/// A schematic item a violation points at.
#[derive(Debug, Clone, Serialize)]
pub struct SchRef {
    pub sheet: usize,
    pub id: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pin: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ErcViolation {
    pub kind: &'static str,
    /// `error` and `fatal` block fabrication readiness; `warning` is advisory.
    pub severity: &'static str,
    pub message: String,
    pub fix: String,
    pub at: Option<Point>,
    pub items: Vec<SchRef>,
}

impl ErcViolation {
    fn blocking(&self) -> bool {
        matches!(self.severity, "error" | "fatal")
    }
}

struct PinInfo {
    sheet: usize,
    id: u64,
    at: Point,
    kind: PinType,
    name: String,
}

/// Every placed schematic pin by "designator.number".
fn pins(p: &Project) -> BTreeMap<(String, String), PinInfo> {
    let mut out = BTreeMap::new();
    for (si, sheet) in p.sheets.iter().enumerate() {
        for item in &sheet.items {
            let sch::Kind::Component(c) = &item.kind else { continue };
            for pin in c.symbol.pins.iter().filter(|pin| pin.part == 0 || pin.part == c.part) {
                out.insert((c.designator.clone(), pin.number.clone()), PinInfo { sheet: si, id: item.id.0, at: c.placement.apply(pin.hot()), kind: pin.electrical, name: pin.name.clone() });
            }
        }
    }
    out
}

/// Electrical rules check of the schematic.
pub fn erc(p: &Project) -> Vec<ErcViolation> {
    erc_marked(p, true)
}

/// The check; without `honour_markers`, what No ERC markers waive is reported too.
fn erc_marked(p: &Project, honour_markers: bool) -> Vec<ErcViolation> {
    // Objects inside a compile mask are not checked.
    let masked = coppercraft_connect::compiled(p);
    // A sheet used several times is checked once for each use, but its drawing only once.
    let design = coppercraft_connect::channels::expand(p);
    let (drawing, p) = (&*masked, &*design.project);
    let drawn_names = design.drawn_names();
    let drawn = |d: &str| drawn_names.get(d).cloned().unwrap_or_else(|| d.to_string());
    let mut out: Vec<ErcViolation> = design.issues.iter().map(|i| ErcViolation { kind: "repeated_sheet", severity: "error", message: i.message.clone(), fix: i.fix.clone(), at: drawing.sheets[i.sheet].items.iter().find(|x| x.id == i.id).and_then(|x| if let sch::Kind::SheetSymbol(ss) = &x.kind { Some(ss.at) } else { None }), items: vec![SchRef { sheet: i.sheet, id: i.id.0, pin: None }] }).collect();
    let netlist = coppercraft_connect::netlist_of(&design);
    let pins = pins(p);
    let pins = &pins;
    let waivers: Vec<_> = p.sheets.iter().enumerate().filter(|_| honour_markers).flat_map(|(sheet, data)| {
        data.items.iter().filter_map(move |item| {
            let sch::Kind::NoErc { at, violation } = &item.kind else { return None };
            if violation.as_deref().is_some_and(|kind| !waivable_kind(kind)) {
                return None;
            }
            let blankets: Vec<_> = data.items.iter().filter_map(|other| {
                let sch::Kind::Blanket(blanket) = &other.kind else { return None };
                super::blanket::on_edge(blanket, *at).then_some(blanket)
            }).collect();
            // A marker on a wire or bus, away from any pin end, covers the whole of that wire or bus.
            let lines: Vec<&[Point]> = data.items.iter().filter_map(|w| match &w.kind {
                sch::Kind::Wire { points, .. } | sch::Kind::Bus { points, .. } if more::on(points, *at) => Some(points.as_slice()),
                _ => None,
            }).filter(|_| !pins.values().any(|pi| pi.sheet == sheet && pi.at == *at)).collect();
            Some((sheet, *at, violation.as_deref(), blankets, lines))
        })
    }).collect();
    let waived = |sheet: usize, point: Point, kind: Option<&str>| {
        waivers.iter().any(|(s, pos, rule, blankets, lines)| {
            // `connections` waives the pin and wiring violations together.
            let fits = *rule == kind || *rule == Some("connections") && kind.is_some_and(|k| more::CONNECTION_KINDS.contains(&k));
            *s == sheet && fits
                && (*pos == point || blankets.iter().any(|blanket| blanket.contains(point)) || lines.iter().any(|l| more::on(l, point)))
        })
    };
    let waived_pin = |pi: &PinInfo, kind| waived(pi.sheet, pi.at, Some(kind));
    let opts = ErcOptions::from_params(&p.params);
    let pref = |d: &str, n: &str, pi: &PinInfo| SchRef { sheet: pi.sheet, id: pi.id, pin: Some(format!("{d}.{n}")) };

    // Designators: unannotated and duplicated.
    let mut seen: HashMap<(String, u32), Vec<SchRef>> = HashMap::new();
    let mut units: BTreeMap<String, (u32, Vec<u32>, Point, SchRef)> = BTreeMap::new();
    for (si, sheet) in p.sheets.iter().enumerate() {
        for item in &sheet.items {
            let sch::Kind::Component(c) = &item.kind else { continue };
            let r = SchRef { sheet: si, id: item.id.0, pin: None };
            if c.part_count > 1 && !c.designator.ends_with('?') {
                let e = units.entry(c.designator.clone()).or_insert_with(|| (c.part_count, vec![], c.placement.at, r.clone()));
                e.1.push(c.part);
            }
            if c.designator.ends_with('?') || c.designator.is_empty() {
                out.push(ErcViolation { kind: "unannotated", severity: "error", message: format!("{} is not numbered", if c.designator.is_empty() { "a component" } else { &c.designator }), fix: "run sch.tools.annotate {}".into(), at: Some(c.placement.at), items: vec![r] });
                continue;
            }
            seen.entry((c.designator.clone(), c.part)).or_default().push(r);
        }
    }
    let mut dups: Vec<_> = seen.into_iter().filter(|(_, v)| v.len() > 1).collect();
    dups.sort_by(|a, b| a.0.cmp(&b.0));
    for ((d, _), items) in dups {
        out.push(ErcViolation { kind: if units.contains_key(&d) { "duplicate_sub_parts" } else { "duplicate_designator" }, severity: "error", message: format!("{} components are all called {d}", items.len()), fix: { let d = drawn(&d); format!("rename all but one with sch.set_param {{\"name\": \"Designator\"}}, or set them to {}? and run sch.tools.annotate", d.trim_end_matches(|c: char| c.is_ascii_digit())) }, at: None, items });
    }

    // Units of a multi-unit part that are not on any sheet: their pins float.
    for (d, (count, placed, at, representative)) in units {
        let missing: Vec<String> = (1..=count).filter(|u| !placed.contains(u)).map(|u| format!("{d}{}", (b'A' + (u - 1) as u8) as char)).collect();
        if !missing.is_empty() {
            out.push(ErcViolation { kind: "missing_unit", severity: "warning", message: format!("{} not placed (the other units of {d} are)", missing.join(", ")), fix: format!("place the unit with sch.place.part {{\"part\": ..., \"designator\": \"{}\"}}, or ignore it if the unit is deliberately unused", drawn(&d)), at: Some(at), items: vec![representative] });
        }
    }

    // Text on top of other text, a part body, a wire or a port symbol; then symbols and wires
    // on top of each other.
    for (si, sheet) in drawing.sheets.iter().enumerate() {
        let r = |id: coppercraft_model::Id| SchRef { sheet: si, id: id.0, pin: None };
        for (t, hit, other) in sch::text_overlaps(sheet) {
            let fix = if t.label != 0 { "sch.labels.tidy {} moves part text to a clear spot (text placed by hand only when `designators` names its part), or sch.label.move one by hand; if neither finds room, move the part, port or wire (edit.move)" } else { "move the text, port or wire so they no longer cross (edit.move), or shorten the text" };
            out.push(ErcViolation { kind: "overlapping_text", severity: "warning", message: format!("{} overlaps {hit} on sheet {}", t.what, sheet.name), fix: fix.into(), at: Some(t.rect.centre()), items: vec![r(t.item), r(other)] });
        }
        for c in sch::symbol_overlaps(sheet) {
            let [a, b] = &c.what;
            out.push(ErcViolation { kind: "overlapping_objects", severity: "warning", message: format!("{a} overlaps {b} on sheet {}", sheet.name), fix: "move one of them apart (edit.move) or redraw the wire around it; for pin names, shorten or hide them in the symbol".into(), at: Some(c.at), items: vec![r(c.items[0]), r(c.items[1])] });
        }
    }

    // Objects past the sheet border or under the title block: they print off the page or hide it.
    for (si, sheet) in drawing.sheets.iter().enumerate() {
        let Some((area, block)) = coppercraft_model::frame::drawing_area(drawing, sheet) else { continue };
        for item in &sheet.items {
            let b = coppercraft_model::frame::item_box(item);
            if b.is_empty() {
                continue;
            }
            let r = SchRef { sheet: si, id: item.id.0, pin: None };
            let what = coppercraft_model::frame::item_name(item);
            // A title column is outside the drawing area, so ask about the title block first there.
            let column = block.min.x >= area.max.x && !block.is_empty() && block.contains(b.centre());
            let inside = area.contains(b.min) && area.contains(b.max);
            if !inside && !column {
                out.push(ErcViolation { kind: "outside_sheet", severity: "warning", message: format!("{what} on {} is outside the sheet border", sheet.name), fix: "move it inside the border (edit.move), or give the sheet a bigger paper with sch.sheet.set {\"size\": \"A3\"}".into(), at: Some(b.centre()), items: vec![r] });
            } else if column || (!block.is_empty() && b.intersects(&block)) {
                out.push(ErcViolation { kind: "under_title_block", severity: "warning", message: format!("{what} on {} is under the title block", sheet.name), fix: "move it clear of the sheet title block (edit.move), or give the sheet a bigger paper or a smaller title block with sch.sheet.set {\"template\": \"Compact\"}".into(), at: Some(b.centre()), items: vec![r] });
            }
        }
    }

    // Pins on no net, and nets with one pin.
    let on_net: HashSet<(&str, &str)> = netlist.nets.iter().flat_map(|net| net.pins.iter().map(|r| (r.designator.as_str(), r.pin.as_str()))).collect();
    for ((d, n), pi) in pins {
        if d.ends_with('?') || waived(pi.sheet, pi.at, None) || waived_pin(pi, "unconnected_pin") || on_net.contains(&(d.as_str(), n.as_str())) {
            continue;
        }
        out.push(ErcViolation { kind: "unconnected_pin", severity: "error", message: format!("{d}.{n} ({}) is not connected to anything", pi.name), fix: format!("wire it with sch.connect {{\"from\": \"{d}.{n}\", ...}}, or mark it unused with sch.place.no_erc {{\"pin\": \"{d}.{n}\"}}"), at: Some(pi.at), items: vec![pref(d, n, pi)] });
    }
    for net in &netlist.nets {
        let [only] = net.pins.as_slice() else { continue };
        let Some(pi) = pins.get(&(only.designator.clone(), only.pin.clone())) else { continue };
        if waived(pi.sheet, pi.at, None) || waived_pin(pi, "single_pin_net") {
            continue;
        }
        out.push(ErcViolation { kind: "single_pin_net", severity: "error", message: format!("net {} has only one pin, {}.{}", net.name, only.designator, only.pin), fix: format!("connect another pin to {} (a power port or net label of the same name joins it), or mark {}.{} with sch.place.no_erc", net.name, only.designator, only.pin), at: Some(pi.at), items: vec![pref(&only.designator, &only.pin, pi)] });
    }

    // Driving: inputs need a driver, power-input nets need a source, two outputs fight.
    let mut powered_nets = HashSet::new();
    for (sheet, data) in p.sheets.iter().enumerate() {
        for item in &data.items {
            if matches!(item.kind, sch::Kind::PowerPort(_))
                && let Some(net) = netlist.items.get(&(sheet, item.id))
            {
                powered_nets.insert(net.as_str());
            }
        }
    }
    for net in &netlist.nets {
        let kinds: Vec<(&coppercraft_connect::PinRef, &PinInfo)> = net.pins.iter().filter_map(|r| pins.get(&(r.designator.clone(), r.pin.clone())).map(|pi| (r, pi))).collect();
        let has = |f: &dyn Fn(PinType) -> bool| kinds.iter().any(|(_, pi)| f(pi.kind));
        let refs = |rule, kind| kinds.iter()
            .filter(|(_, pi)| pi.kind == kind && !waived_pin(pi, rule))
            .map(|(r, pi)| pref(&r.designator, &r.pin, pi))
            .collect::<Vec<_>>();
        let drives = |k: PinType| !matches!(k, PinType::Input | PinType::Power);
        if !has(&drives) && !has(&|k| k == PinType::Power) {
            let items = refs("undriven_input", PinType::Input);
            if !items.is_empty() {
                out.push(ErcViolation { kind: "undriven_input", severity: "error", message: format!("net {}: inputs with nothing driving them", net.name), fix: "connect an output, a pull resistor or a connector pin to the net".into(), at: None, items });
            }
        }
        if !has(&drives) && !powered_nets.contains(net.name.as_str()) {
            let items = refs("power_without_source", PinType::Power);
            if !items.is_empty() {
                out.push(ErcViolation { kind: "power_without_source", severity: "error", message: format!("power net {}: power pins with no source", net.name), fix: "connect a regulator output, a connector or another supply to the net".into(), at: None, items });
            }
        }
        // Waiving one pin does not change what drives its net or waive other pins.
        let outputs = refs("output_conflict", PinType::Output);
        if outputs.len() > 1 && let Some(severity) = opts.pins(PinType::Output, PinType::Output).report_code() {
            out.push(ErcViolation { kind: "output_conflict", severity, message: format!("net {}: {} outputs drive each other", net.name, outputs.len()), fix: "only one output per net: split the net or use open-collector pins".into(), at: None, items: outputs });
        }
        // The first pin of each type covers unlike pairs. Same-type pairs need one more pin, which
        // for a supply output must be on another symbol.
        let mut representatives = [[None; 2]; SLOTS];
        for (i, (_, pin)) in kinds.iter().enumerate() {
            if waived_pin(pin, "pin_conflict") {
                continue;
            }
            let [first, second] = &mut representatives[slot(pin.kind)];
            match *first {
                None => *first = Some(i),
                Some(f) if second.is_none() && (pin.kind != PinType::PowerOutput || (kinds[f].1.sheet, kinds[f].1.id) != (pin.sheet, pin.id)) => *second = Some(i),
                _ => {}
            }
        }
        let mut pairs = Vec::new();
        for (i, [first, second]) in representatives.iter().copied().enumerate() {
            let Some(first) = first else { continue };
            for other in second.into_iter().chain(representatives[i + 1..].iter().filter_map(|r| r[0])) {
                pairs.push((first.min(other), first.max(other)));
            }
        }
        pairs.sort_unstable();
        for (i, j) in pairs {
            let ((ra, a), (rb, b)) = (kinds[i], kinds[j]);
            let (x, y) = if slot(a.kind) <= slot(b.kind) { (a.kind, b.kind) } else { (b.kind, a.kind) };
            if (x, y) == (PinType::Output, PinType::Output) {
                continue;
            }
            let Some(severity) = opts.pins(x, y).report_code() else { continue };
            out.push(ErcViolation { kind: "pin_conflict", severity, message: format!("net {}: {:?} pin {}.{} and {:?} pin {}.{} should not share a net", net.name, a.kind, ra.designator, ra.pin, b.kind, rb.designator, rb.pin), fix: "change a pin's electrical type in the symbol if it is wrong, split the net, or set this pair to No Report with sch.erc.set_matrix".into(), at: None, items: vec![pref(&ra.designator, &ra.pin, a), pref(&rb.designator, &rb.pin, b)] });
        }
    }
    // A wire joins every pin end it crosses, so one drawn straight over a two-pin part shorts it.
    for (si, sheet) in p.sheets.iter().enumerate() {
        // The sheet's pin ends in a grid: each wire tests only the pins near it, in pin order.
        let here: Vec<(&(String, String), &PinInfo)> = pins.iter().filter(|(_, pi)| pi.sheet == si).collect();
        let grid = RectGrid::from_entries(10_160_000, here.iter().enumerate().map(|(i, (_, pi))| (i, Rect::new(pi.at, pi.at))).collect());
        for item in &sheet.items {
            let sch::Kind::Wire { points, .. } = &item.kind else { continue };
            let mut near = vec![];
            for w in points.windows(2) {
                grid.any_candidate(Rect::new(w[0], w[1]).inflate(CONTACT_REACH as i64), |i, _| {
                    near.push(i);
                    false
                });
            }
            near.sort_unstable();
            near.dedup();
            // A pin a little off this wire may be on another one instead; then it has that one's net.
            let net = netlist.items.get(&(si, item.id)).map(String::as_str);
            near.retain(|&i| {
                let ((d, n), pin) = here[i];
                let off = points.windows(2).map(|w| distance_to_segment(pin.at, w[0], w[1])).fold(f64::INFINITY, f64::min);
                off <= ROUNDING || off <= CONTACT_REACH && netlist.net_of(d, n) == net
            });
            let ends = |i: usize| points.iter().any(|v| v.distance(here[i].1.at) <= CONTACT_REACH);
            // A bigger part's pins the wire runs past join its net too. Pins it ends on, pins a marker
            // waives, and pins that share a name (a row of GND), are meant.
            for part in near.chunk_by(|&x, &y| here[x].0.0 == here[y].0.0) {
                let d = &here[part[0]].0.0;
                let over: Vec<_> = part.iter().filter(|&&i| !ends(i) && !waived_pin(here[i].1, "wire_over_pin")).map(|&i| here[i]).collect();
                let one_name = part.len() > 1 && !here[part[0]].1.name.is_empty() && part.iter().all(|&i| here[i].1.name == here[part[0]].1.name);
                if over.is_empty() || one_name || pins.keys().filter(|k| k.0 == *d).count() < 3 {
                    continue;
                }
                let names: Vec<String> = over.iter().map(|((_, n), _)| format!("{d}.{n}")).collect();
                let (names, first) = (names.join(", "), over[0]);
                let net = netlist.net_of(d, &first.0.1).unwrap_or("its net");
                let items = std::iter::once(SchRef { sheet: si, id: item.id.0, pin: None }).chain(over.iter().map(|((_, n), pi)| pref(d, n, pi))).collect();
                out.push(ErcViolation { kind: "wire_over_pin", severity: "warning", message: format!("a wire runs over {names} without ending there, which joins {} to net {net}", if over.len() == 1 { "it" } else { "them" }), fix: format!("move the wire clear of {names} (sch.connect detours on its own), or give it a corner on each pin that belongs on {net} (sch.wire.vertex with split: true, `index` the segment that crosses the pin, counted from 0, and `to` the pin's end)"), at: Some(first.1.at), items });
            }
            for (i, &x) in near.iter().enumerate() {
                let ((d, a), pa) = here[x];
                let Some(&y) = near[i + 1..].iter().find(|&&y| here[y].0.0 == *d) else { continue };
                let ((_, b), pb) = here[y];
                if (ends(x) && ends(y)) || pins.keys().filter(|k| k.0 == *d).count() != 2 || waived_pin(pa, "wire_through_pin") || waived_pin(pb, "wire_through_pin") {
                    continue;
                }
                out.push(ErcViolation { kind: "wire_through_pin", severity: "warning", message: format!("a wire runs across both ends of {d}, so {d}.{a} and {d}.{b} are joined and the part does nothing"), fix: format!("split the wire at {d}: end one piece on {d}.{a} and start the other on {d}.{b}, or move the wire clear of the part (sch.connect detours on its own)"), at: Some(pa.at), items: vec![SchRef { sheet: si, id: item.id.0, pin: None }, pref(d, a, pa), pref(d, b, pb)] });
            }
        }
    }
    // Harnesses, the hierarchy, buses, floating objects and directives: a marker at the spot waives one.
    let found = more::run(&more::Ctx { p, drawing, design: &design, netlist: &netlist, pins, opts: &opts });
    out.extend(found.into_iter().filter(|v| !v.at.zip(v.items.first()).is_some_and(|(at, r)| waived(r.sheet, at, Some(v.kind)))));
    // Error levels from Project Options: a level set for a kind replaces the built-in one.
    out.retain_mut(|v| match opts.levels.get(v.kind) {
        None => true,
        Some(l) => l.report_code().is_some_and(|severity| {
            v.severity = severity;
            true
        }),
    });
    // Point at the drawn sheets, and say once what is the same in every channel.
    if design.repeated() {
        let mut said = HashSet::new();
        out.retain_mut(|v| {
            v.items.iter_mut().for_each(|r| r.sheet = design.instances[r.sheet].sheet);
            said.insert((v.kind, v.message.clone(), v.at, v.items.iter().map(|r| (r.sheet, r.id, r.pin.clone())).collect::<Vec<_>>()))
        });
    }
    out
}

/// A schematic object in words: "Pin R1.2", "Component R1 on Sheet1", "a wire on Sheet1".
pub fn describe(p: &Project, r: &SchRef) -> String {
    if let Some(pin) = &r.pin {
        return format!("Pin {pin}");
    }
    let Some(sheet) = p.sheets.get(r.sheet) else { return format!("item {}", r.id) };
    match sheet.items.iter().find(|i| i.id.0 == r.id) {
        Some(i) if matches!(i.kind, sch::Kind::Component(_)) => format!("Component {} on {}", coppercraft_model::frame::item_name(i), sheet.name),
        Some(i) => format!("{} on {}", coppercraft_model::frame::item_name(i), sheet.name),
        None => format!("item {}", r.id),
    }
}

/// Placed components with nothing to put on a board, each said once. Drawings with no pins are not parts.
fn no_footprints(s: &Session) -> Vec<ErcViolation> {
    const KIND: &str = "no_footprint";
    let severity = match ErcOptions::from_params(&s.project.params).levels.get(KIND) {
        None => "warning",
        Some(l) => match l.report_code() {
            Some(code) => code,
            None => return vec![],
        },
    };
    let mut said = HashSet::new();
    let sheets = coppercraft_connect::compiled(&s.project);
    sheets.sheets.iter().enumerate().flat_map(|(si, sheet)| sheet.items.iter().map(move |i| (si, i))).filter_map(|(si, item)| {
        let sch::Kind::Component(c) = &item.kind else { return None };
        if c.symbol.pins.is_empty() || !c.attrs.kind.on_board() || !super::choosefp::no_footprint(s, c) {
            return None;
        }
        // The units of one part share a footprint; unnumbered parts cannot be told apart by name.
        if !c.designator.ends_with('?') && !said.insert(c.designator.clone()) {
            return None;
        }
        Some(ErcViolation { kind: KIND, severity, message: format!("{} has no footprint, so Update PCB leaves it off the board", c.designator), fix: format!("{}; or, if it does not belong on the board, {}", super::choosefp::choose_footprint(s, c), super::needs::mark(&super::channels::drawn(&s.project, &c.designator))), at: Some(c.placement.at), items: vec![SchRef { sheet: si, id: item.id.0, pin: None }] })
    }).collect()
}

/// The electrical rules, and what they need the library for.
fn erc_with_library(s: &Session) -> Vec<ErcViolation> {
    let mut v = erc(&s.project);
    v.extend(no_footprints(s));
    v.extend(more::library::pin_mappings(s));
    v
}

/// One violation as JSON: its fields, its kind in words (`title`) and its objects in words.
fn violation_json(p: &Project, x: &ErcViolation) -> Value {
    let mut j = json!(x);
    j["title"] = json!(title(x.kind));
    j["objects"] = json!(x.items.iter().map(|r| describe(p, r)).collect::<Vec<_>>());
    j
}

fn erc_json(p: &Project, v: &[ErcViolation]) -> Value {
    let errors = v.iter().filter(|x| x.blocking()).count();
    let list: Vec<Value> = v.iter().map(|x| violation_json(p, x)).collect();
    json!({"count": v.len(), "errors": errors, "warnings": v.len() - errors, "violations": list})
}

cmd!(SCH_ERC, "sch.erc", "Electrical Rules Check", "Check the schematic: unnumbered or repeated designators, pins connected to nothing, nets with a single pin, inputs and power pins nobody drives, outputs fighting, parts with no footprint; net labels, power ports, wire ends and directives on nothing; bus names, sheet symbols, ports and harnesses that do not add up; differential pairs with a side missing. Each violation has its `kind`, that kind in words (`title`), the items, where it is (`at`) and how to fix it. `show_suppressed: true` adds `suppressed`: what No ERC markers waive, so a waiver that hides a real mistake can be found.", edits: false, effect: Reads,
    example: json!({}),
    run: |s, v| {
        let mut j = erc_json(&s.project, &erc_with_library(s));
        if v["show_suppressed"].as_bool().unwrap_or(false) {
            let waived: Vec<Value> = erc_with_suppressed(&s.project).iter().filter(|(_, suppressed)| *suppressed).map(|(x, _)| violation_json(&s.project, x)).collect();
            j["suppressed"] = json!(waived);
        }
        Ok(j)
    });

cmd!(SCH_ERC_OPTIONS, "sch.erc.options", "ERC Options", "Show the ERC options: the pin connection matrix (pairs of pin types that are reported, as `W` warning, `E` error, `F` fatal, `N` no report) and the level set for each kind of violation. `kinds` lists every kind with its name, its default level (`From matrix` for the pin conflicts) and the level in force.", edits: false, effect: Reads,
    example: json!({}),
    run: |s, _| {
        let o = ErcOptions::from_params(&s.project.params);
        let pins = ["Input", "IO", "Output", "Open Collector", "Passive", "HiZ", "Open Emitter", "Power", "Power Output"];
        let shown = [0, 1, 2, 3, 4, 5, 6, 7, slot(PinType::PowerOutput)];
        let rows: Vec<String> = shown.iter().map(|&a| shown.iter().map(|&b| o.matrix[a][b].name().chars().next().unwrap_or('N')).collect()).collect();
        let kinds: Vec<Value> = KINDS.iter().map(|&(kind, label, default)| {
            let default = default.map_or("From matrix", Level::name);
            json!({"kind": kind, "label": label, "default": default, "level": o.levels.get(kind).map_or(default, |l| l.name())})
        }).collect();
        Ok(json!({"pin_types": pins, "matrix": rows, "levels": o.levels.iter().map(|(k, l)| (k.clone(), l.name())).collect::<BTreeMap<_, _>>(), "kinds": kinds}))
    });

cmd!(SCH_ERC_SET_LEVEL, "sch.erc.set_level", "Set ERC Level", "Choose how a kind of ERC violation is reported (`kind` as in sch.erc output, `level`: No Report, Warning, Error or Fatal Error, or Default to go back to the built-in one). No Report hides it.", edits: true,
    example: json!({"kind": "single_pin_net", "level": "Warning"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { kind: String, level: String }
        let a: A = params("sch.erc.set_level", v)?;
        if !KINDS.iter().any(|k| k.0 == a.kind) {
            return Err(Error::Refused(format!("`{}` is not a kind of violation (sch.erc.options lists them under `kinds`)", a.kind)));
        }
        let level = match a.level.trim().eq_ignore_ascii_case("default") {
            true => None,
            false => Some(Level::parse(&a.level).ok_or_else(|| Error::Refused(format!("`{}` is not a level (No Report, Warning, Error, Fatal Error or Default)", a.level)))?),
        };
        let mut o = ErcOptions::from_params(&s.project.params);
        match level {
            Some(l) => o.levels.insert(a.kind.clone(), l),
            None => o.levels.remove(&a.kind),
        };
        o.store(&mut s.project.params);
        Ok(json!({"kind": a.kind, "level": level.map_or("Default", Level::name)}))
    });

cmd!(SCH_ERC_SET_MATRIX, "sch.erc.set_matrix", "Set ERC Connection Matrix Cell", "Choose how two types sharing a net are reported (`a`, `b`: Input, IO, Output, Open Collector, Passive, HiZ, Open Emitter, Power (a supply input) or Power Output (a supply's output) for pins; Input Port, Output Port, Bidirectional Port, Unspecified Port, and the same four with Sheet Entry; Unconnected, against a port or sheet entry type, for one wired to nothing; `level`: No Report, Warning, Error or Fatal Error).", edits: true,
    example: json!({"a": "Output", "b": "Power", "level": "No Report"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { a: String, b: String, level: String }
        let a: A = params("sch.erc.set_matrix", v)?;
        let slot = |n: &str| coppercraft_connect::erc_options::slot_named(n).ok_or_else(|| Error::Refused(format!("`{n}` is not a type (Input, IO, Output, Open Collector, Passive, HiZ, Open Emitter, Power, Power Output; Input Port, Output Port, Bidirectional Port, Unspecified Port; the same four with Sheet Entry; Unconnected)")));
        let level = Level::parse(&a.level).ok_or_else(|| Error::Refused(format!("`{}` is not a level (No Report, Warning, Error or Fatal Error)", a.level)))?;
        let mut o = ErcOptions::from_params(&s.project.params);
        o.set_slots(slot(&a.a)?, slot(&a.b)?, level);
        o.store(&mut s.project.params);
        Ok(json!({"a": a.a, "b": a.b, "level": level.name()}))
    });

cmd!(SCH_ERC_RESET, "sch.erc.reset", "Set ERC Options To Defaults", "Put the ERC options back to their defaults: `section` is `error_reporting` (the level of each kind of violation), `connection_matrix` (the pin pairs), or left out for both.", edits: true,
    example: json!({"section": "connection_matrix"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { section: Option<String> }
        let a: A = params("sch.erc.reset", v)?;
        let (levels, matrix) = match a.section.as_deref() {
            None => (true, true),
            Some("error_reporting") => (true, false),
            Some("connection_matrix") => (false, true),
            Some(x) => return Err(Error::Refused(format!("`{x}` is not a section (error_reporting or connection_matrix, or none for both)"))),
        };
        let mut o = ErcOptions::from_params(&s.project.params);
        if levels { o.levels.clear() }
        if matrix { o.matrix = ErcOptions::default().matrix }
        o.store(&mut s.project.params);
        Ok(json!({"error_reporting": levels, "connection_matrix": matrix}))
    });

fn waivable_kind(kind: &str) -> bool {
    NO_ERC_RULES.iter().any(|(rule, _)| *rule == kind)
}

cmd!(SCH_NO_ERC, "sch.place.no_erc", "Generic No ERC", "Mark a pin as deliberately unconnected (`pin`: \"J1.A8\") or place the marker at `at` on `sheet`, so ERC does not report it. Set `violation` to an ERC kind such as `pin_conflict` to waive only that check, or to `connections` for every pin and wiring check at once. On a blanket edge the marker applies within that blanket; on a wire or bus, away from a pin end, it covers that whole wire or bus.", edits: true,
    example: json!({"pin": "J1.A8"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { pin: Option<String>, sheet: Option<usize>, at: Option<P>, violation: Option<String> }
        let a: A = params("sch.place.no_erc", v)?;
        if let Some(rule) = a.violation.as_deref()
            && !waivable_kind(rule)
        {
            return Err(Error::Refused(format!("`{rule}` cannot be waived by a marker; choose a supported electrical violation such as `unconnected_pin` or `pin_conflict`")));
        }
        let (sheet, at) = match (a.pin, a.at) {
            (Some(r), _) => {
                let (d, n) = r.rsplit_once('.').ok_or_else(|| Error::Refused(format!("`{r}` is not a pin (write it as J1.SBU1)")))?;
                let all = pins(&s.project);
                let pi = all.get(&(super::channels::drawn(&s.project, d), n.to_string())).ok_or_else(|| Error::Refused(format!("no schematic pin {r}{} (inspect.pins lists a part's pins)", super::design::name_hint(&s.project, &super::channels::drawn(&s.project, d), n))))?;
                (pi.sheet, pi.at)
            }
            (None, Some(p)) => (a.sheet.unwrap_or(0), p.pt()),
            (None, None) => return Err(Error::Refused("give the `pin` to mark, or `sheet` and `at`".into())),
        };
        push_sch(s, sheet, sch::Kind::NoErc { at, violation: a.violation })
    });

// ---- design.check

/// The board outline as one closed ring of points.
pub(super) fn outline_ring(b: &pcb::Board) -> Vec<Point> {
    let mut ring = vec![];
    for e in &b.outline {
        match e {
            pcb::Edge::Line { a, .. } => ring.push(*a),
            pcb::Edge::Arc { arc } => {
                let pts = arc.flatten(10_000);
                ring.extend(pts[..pts.len().saturating_sub(1)].iter().copied());
            }
        }
    }
    ring
}

/// How far a connector may sit inside the outline before a cable cannot reach it.
const EDGE_SLACK: i64 = 1_000_000;

/// Connectors a cable plugs into (USB, barrel jacks, RJ45, card edges) whose courtyard is more
/// than 1 mm inside the board outline.
fn edge_connectors(b: &pcb::Board) -> Vec<Value> {
    let ring = outline_ring(b);
    if ring.len() < 3 {
        return vec![];
    }
    let mut out = vec![];
    for c in &b.components {
        let text = format!("{} {}", c.footprint.name, c.footprint.description).to_ascii_lowercase();
        if !["usb", "barrel", "jack", "rj45", "edge"].iter().any(|w| text.contains(w)) {
            continue;
        }
        let mut pts: Vec<Point> = c.footprint.items.iter().filter_map(|i| match &i.kind {
            pcb::Kind::Track { layer, a, b, .. } if layer.is_courtyard() => Some([*a, *b]),
            _ => None,
        }).flatten().collect();
        if pts.is_empty() {
            pts = c.footprint.items.iter().filter_map(|i| match &i.kind { pcb::Kind::Pad(p) => Some(p.at), _ => None }).collect();
        }
        let pts: Vec<Point> = pts.into_iter().map(|p| c.placement.apply(p)).collect();
        if pts.is_empty() || pts.iter().any(|p| !ring_contains(&ring, *p)) {
            continue; // overhangs the edge, or touches it
        }
        let n = ring.len();
        let gap = pts.iter().flat_map(|p| (0..n).map(move |k| (p, k))).map(|(p, k)| distance_to_segment(*p, ring[k], ring[(k + 1) % n])).fold(f64::MAX, f64::min);
        if gap > EDGE_SLACK as f64 {
            out.push(json!(format!("{} ({}) is {:.2} mm in from the board edge: a plug cannot reach it", c.designator, c.footprint.name, to_mm(gap.round() as i64))));
        }
    }
    out
}

/// Pads that sit outside the board outline.
fn off_board(b: &pcb::Board) -> Vec<String> {
    let ring = outline_ring(b);
    if ring.len() < 3 {
        return vec![];
    }
    b.components.iter().filter(|c| c.footprint.items.iter().any(|i| matches!(&i.kind, pcb::Kind::Pad(p) if !ring_contains(&ring, c.placement.apply(p.at))))).map(|c| c.designator.clone()).collect()
}

#[derive(Serialize)]
struct Check {
    name: &'static str,
    ok: bool,
    /// Blocking checks decide `ready`; the others are advice.
    blocking: bool,
    count: usize,
    details: Vec<Value>,
    fix: String,
}

fn check(name: &'static str, blocking: bool, details: Vec<Value>, fix: &str) -> Check {
    Check { name, ok: details.is_empty(), blocking, count: details.len(), details: details.into_iter().take(50).collect(), fix: if fix.is_empty() { String::new() } else { fix.into() } }
}

cmd!(DESIGN_CHECK, "design.check", "Check Design for Fabrication", "One verdict on whether a board can be ordered: outline, ERC, DRC, unrouted connections, parts without an MPN, unnumbered designators, two parts sharing one designator, board out of step with the schematic (parts, pad nets, and a value, order number or DNP changed there since the last Update PCB), parts off the board, copper in keepouts, and net lengths against MatchedLengths rules, for net classes and differential pairs (`diff_pairs` lists each routed pair's lengths); it warns when a pair's width or gap differs from the DiffPairsRouting rule or it changes layer without a via pair. `ready` is true when every blocking check passes; each failing check says how to fix it. The part number, value and datasheet checks cover the active variant's alternate parts in place of the parts they replace. As in its BOM, a part number or value the variant gives counts, a Comment stands in for a missing Value, and a part that is not fitted (by the variant or a `DNP` parameter) needs none.", edits: false, effect: Reads,
    example: json!({"board": 0}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { #[serde(default)] board: usize }
        let a: A = params("design.check", v)?;
        let p = &s.project;
        p.boards.get(a.board).map(|x| &**x).ok_or_else(|| Error::Refused(format!("no board {} (pcb.board.add first)", a.board)))?;
        // A panel is checked with every copy of its embedded boards in place.
        let flat = super::pour::flat_for_checks(p, a.board).map_err(Error::Refused)?;
        let b = &flat;
        let (panel, panel_fails) = super::panelize::panel_checks(p, a.board, b);
        // Panel copies (`R1_3`) answer to the schematic part they came from.
        let sch_name = |d: &str| -> String { if panel.is_null() { d.to_string() } else { coppercraft_model::panel::base_designator(d).unwrap_or(d).to_string() } };
        let mut checks = vec![];
        checks.push(check("outline", true, if b.outline.is_empty() { vec![json!("the board has no outline")] } else { vec![] }, "pcb.outline.rect or pcb.outline.polygon"));

        // The parts the board should have, one for each channel of a repeated sheet.
        let parts = coppercraft_connect::channels::parts(p).project;
        let e = erc_with_library(s);
        let (errs, warns): (Vec<_>, Vec<_>) = e.into_iter().partition(ErcViolation::blocking);
        checks.push(check("erc", true, errs.iter().map(|x| json!({"message": x.message, "fix": x.fix, "severity": x.severity})).collect(), "run sch.erc for item ids; fix each violation in the schematic"));

        let drc = super::design::drc(p, b).open;
        let (unrouted, other): (Vec<_>, Vec<_>) = drc.into_iter().partition(|x| x.kind == coppercraft_drc::Kind::Unrouted);
        let (keepouts, other): (Vec<_>, Vec<_>) = other.into_iter().partition(|x| x.kind == coppercraft_drc::Kind::KeepOut);
        let (lengths, other): (Vec<_>, Vec<_>) = other.into_iter().partition(|x| x.kind == coppercraft_drc::Kind::MatchedLength);
        let (overhang, other): (Vec<_>, Vec<_>) = other.into_iter().partition(|x| x.kind.severity() == "warning");
        checks.push(check("drc", true, other.iter().map(|x| json!({"message": x.message, "at": x.at})).collect(), "run pcb.drc for locations; move parts or tracks apart, widen or shorten as the message says"));
        checks.push(check("unrouted", true, unrouted.iter().map(|x| json!(x.message)).collect(), "route the listed connections with pcb.route (or pcb.place.line and vias), or cover them with a pour on that net"));

        // Nobody orders a part whose Type keeps it out of the BOM.
        let no_bom: std::collections::HashSet<&str> = parts.sch_components().filter(|(_, c)| !c.attrs.kind.in_bom()).map(|(_, c)| c.designator.as_str()).collect();
        let index = coppercraft_connect::variants::Index::new(&coppercraft_connect::channels::parts(p));
        let view = p.active_variant().map(|v| index.view(p, v, Some(b)));
        let active = view.as_ref();
        // Variant entries go by part: say which apply to nothing, and which parts they cannot find.
        let (mut broken, mut dormant) = (vec![], vec![]);
        if p.variants.iter().any(|v| !v.not_fitted.is_empty() || !v.overrides.is_empty()) {
            let unkeyed = coppercraft_connect::variants::unkeyed(&index, &p.variants, b);
            if !unkeyed.is_empty() {
                broken.push(json!(format!("no variant entry applies to {}: the board does not say which schematic part it is (pcb.update_from_schematic)", unkeyed.join(", "))));
            }
            for v in &p.variants {
                for r in index.dormant(p, v) {
                    let key = serde_json::to_string(r).unwrap_or_default();
                    let live = index.key(r.was()).is_some() || b.components.iter().any(|c| c.designator == r.was());
                    let line = json!(format!("variant {}: the entry for {} applies to no part of the schematic{}; drop it with project.variant.exclude {{\"designators\": [{key}]}}{}", v.name, r.was(), if live { format!(", and the {} there is now is fitted", r.was()) } else { String::new() }, if live { format!(", then mark {} if the variant should leave it off (project.variant.fit)", r.was()) } else { String::new() }));
                    if live || matches!(r, coppercraft_model::PartRef::Name { .. }) { broken.push(line) } else { dormant.push(line) }
                }
            }
        }
        checks.push(check("variants", true, broken, "fix each listed entry; project.variant.list shows every variant's entries"));
        checks.push(check("dormant_variant_entries", false, dormant, "drop entries for parts that are gone with project.variant.exclude"));
        // The parameters its BOM line is made from. The BOM drops a part with a DNP parameter.
        let sch_parts = coppercraft_outjob::schematic_parts(&parts);
        let built = |c: &pcb::Component| coppercraft_outjob::built_params(&c.designator, &c.params, coppercraft_outjob::schematic_part(&sch_parts, &c.designator), active);
        let ordered = |c: &pcb::Component| {
            let d = sch_name(&c.designator);
            !no_bom.contains(d.as_str()) && active.is_none_or(|v| !v.not_fitted.contains(&c.designator)) && !coppercraft_outjob::is_dnp(&built(c))
        };
        // The parts the active variant changes, with the parameters its BOM gives them.
        let changed: HashMap<&str, Vec<coppercraft_model::Param>> = active.map(|v| b.components.iter().filter_map(|c| {
            let d = &c.designator;
            v.overrides.iter().any(|(x, _)| x == d).then(|| {
                let mut params = c.params.clone();
                v.apply(d, &mut params);
                (c.designator.as_str(), params)
            })
        }).collect()).unwrap_or_default();
        let filled = |params: &[coppercraft_model::Param], n: &str| param(params, n).is_some_and(|v| !v.trim().is_empty());
        let has = |c: &pcb::Component, n: &str| filled(changed.get(c.designator.as_str()).unwrap_or(&c.params), n);
        // The variant whose field it is when `c` lacks `n`: it fits an alternate, or empties the part's own.
        let lacks_in = |c: &pcb::Component, n: &str| active.filter(|v| v.alternate(&c.designator).is_some() || filled(&c.params, n));
        let named = |c: &pcb::Component, n: &str| match lacks_in(c, n) {
            Some(v) => v.alternate(&c.designator).map_or_else(|| format!("{} (emptied in variant {})", c.designator, v.name), |id| format!("{} ({id}, the alternate in variant {})", c.designator, v.name)),
            None => c.designator.clone(),
        };
        // Those are set in the variant, not on the schematic part.
        let fix = |missing: &[&pcb::Component], name: &str, own: &str| {
            let theirs: Vec<_> = missing.iter().filter_map(|c| Some((c, lacks_in(c, name)?))).collect();
            let Some((c, v)) = theirs.first() else { return own.to_string() };
            let set = format!("project.variant.set_param {} for a part the variant changes", json!({"variant": v.name, "designator": sch_name(&c.designator), "name": name, "value": "..."}));
            if theirs.len() == missing.len() { set } else { format!("{own}; {set}") }
        };
        let mut no_mpn: Vec<&pcb::Component> = b.components.iter().map(|c| &**c).filter(|c| ordered(c) && !has(c, "MPN")).collect();
        no_mpn.sort_by_key(|c| json!(c.designator).to_string());
        checks.push(check("mpn", true, no_mpn.iter().map(|c| json!(named(c, "MPN"))).collect(), &fix(&no_mpn, "MPN", "set an orderable part number: sch.set_param {\"name\": \"MPN\", \"value\": ...} on the schematic part, then pcb.update_from_schematic")));

        let mut unann: Vec<Value> = p.sch_components().map(|(_, c)| &c.designator).chain(b.components.iter().map(|c| &c.designator)).filter(|d| d.ends_with('?')).map(|d| json!(d)).collect();
        unann.dedup();
        // JLCPCB matches parts by LCSC number; without one the assembler guesses from value and footprint.
        let jlc = b.fab.as_ref().and_then(|f| f.rules.as_ref()).is_some_and(|r| r.name.to_ascii_lowercase().contains("jlc"));
        // The BOM takes a number the variant gives from `LCSC Part #` as well.
        let has_lcsc = |c: &pcb::Component| has(c, "LCSC") || active.is_some_and(|v| v.value(&sch_name(&c.designator), "LCSC Part #").is_some());
        let mut no_lcsc: Vec<&pcb::Component> = b.components.iter().map(|c| &**c).filter(|c| jlc && ordered(c) && !has_lcsc(c) && !c.designator.starts_with("FID")).collect();
        no_lcsc.sort_by_key(|c| json!(format!("{}: no LCSC number", c.designator)).to_string());
        checks.push(check("lcsc", false, no_lcsc.iter().map(|c| json!(format!("{}: no LCSC number", named(c, "LCSC")))).collect(), &fix(&no_lcsc, "LCSC", "set the supplier number from jlcpcb.com/parts: sch.set_param {\"name\": \"LCSC\", \"value\": \"C98220\"} on the schematic part, then pcb.update_from_schematic; starter parts get one when placed if a confirmed number is known")));
        checks.push(check("value", false, b.components.iter().filter(|c| ordered(c) && !filled(&built(c), "Value") && !c.designator.starts_with("FID")).map(|c| json!(format!("{}: no Value or Comment, so its BOM line has nothing to check against", c.designator))).collect(), "sch.set_param {\"name\": \"Value\", \"value\": \"10k\"} (or the part name) on the schematic part, then pcb.update_from_schematic"));
        checks.push(check("annotated", true, unann, "sch.tools.annotate {}, then pcb.update_from_schematic"));
        // Outputs and assemblers tell parts apart by designator. `?` ones are the check above.
        let mut by_name: BTreeMap<&str, Vec<&pcb::Component>> = BTreeMap::new();
        for c in b.components.iter().map(|c| &**c).filter(|c| !c.designator.is_empty() && !c.designator.ends_with('?')) {
            by_name.entry(&c.designator).or_default().push(c);
        }
        let shared = by_name.iter().filter(|(_, parts)| parts.len() > 1).map(|(d, parts)| {
            let each: Vec<String> = parts.iter().map(|c| format!("id {} at ({:.3}, {:.3}) mm on the {}", c.id.0, to_mm(c.placement.at.x), to_mm(c.placement.at.y), if c.bottom() { "bottom" } else { "top" })).collect();
            json!(format!("{d} is used by {} parts: {}", parts.len(), each.join("; ")))
        });
        checks.push(check("unique_designators", true, shared.collect(), "delete the extra copy: edit.delete {\"items\": [{\"id\": <id>, \"in\": \"board\", \"board\": <board>}]}; if a second part is wanted, add it to the schematic with its own designator and run pcb.update_from_schematic"));

        // Board against schematic: every part present, every pad on the schematic's net, and the
        // value, order fields and DNP the outputs take from the board not left over from before an edit.
        let wants = super::channels::wanted(&coppercraft_connect::channels::expand(p));
        let netlist = coppercraft_connect::netlist(p);
        let mut mismatch = vec![];
        let sch_des: std::collections::BTreeSet<&str> = parts.sch_components().map(|(_, c)| c.designator.as_str()).collect();
        let lands = super::needs::Lands::new(s);
        for d in &sch_des {
            if !d.ends_with('?') && !b.components.iter().any(|c| sch_name(&c.designator) == *d) {
                // Updating the board would not add this one: it has to be given a footprint first.
                let Some(c) = parts.sch_components().map(|(_, c)| c).find(|c| c.designator == *d) else { continue };
                if !c.attrs.kind.on_board() { continue }
                mismatch.push(json!(match lands.of(c) {
                    None => format!("{d} has no footprint, so it is not on the board: {}", super::needs::fix(s, d)),
                    Some(_) => format!("{d} is in the schematic but not on the board"),
                }));
            }
        }
        for c in &b.components {
            let d = sch_name(&c.designator);
            if !sch_des.contains(d.as_str()) {
                mismatch.push(json!(format!("{} is on the board but not in the schematic", c.designator)));
                continue;
            }
            for i in &c.footprint.items {
                let pcb::Kind::Pad(pad) = &i.kind else { continue };
                let have_name = pad.net.and_then(|n| b.net_name(n)).map(sch_name);
                let have = have_name.as_deref();
                let want = netlist.net_of(&d, &pad.name);
                if have != want {
                    mismatch.push(json!(format!("{}.{} is on {} on the board but {} in the schematic", c.designator, pad.name, have.unwrap_or("no net"), want.unwrap_or("no net"))));
                }
            }
            // A field the board lacks is fine: the BOM takes the schematic's.
            let Some(w) = wants.iter().find(|w| w.part.designator == d) else { continue };
            let mut updated = c.params.clone();
            super::design::follow_params(&w.part.params, &mut updated);
            // The value is the one the build files show, which may be the Comment.
            let built = |own| coppercraft_outjob::built_params(&d, own, Some(&w.part), None);
            let (now, then) = (built(&c.params), built(&updated));
            let value = [(Some(param(&now, "Value").unwrap_or("")), Some(param(&then, "Value").unwrap_or("")), "Value")];
            // DNP spelt another way, with the part fitted or left off as before, is no difference.
            let refit = coppercraft_outjob::is_dnp(&now) != coppercraft_outjob::is_dnp(&then);
            let dnp = ["DNP", "Do Not Populate"].iter().filter(|_| refit);
            let fields = coppercraft_model::ORDER_FIELDS.iter().chain(dnp).map(|&n| (param(&c.params, n), param(&updated, n), n));
            for (old, new, name) in value.into_iter().chain(fields) {
                if let (Some(old), Some(new)) = (old, new) && old != new {
                    let show = |v: &str| if v.is_empty() { "empty".to_string() } else { format!("`{v}`") };
                    mismatch.push(json!(format!("{}: {name} is {} on the board but {} in the schematic", c.designator, show(old), show(new))));
                }
            }
        }
        checks.push(check("board_matches_schematic", true, mismatch, "pcb.update_from_schematic {}"));
        checks.push(check("parts_on_board", true, off_board(b).into_iter().map(|d| json!(format!("{d} has pads outside the board outline"))).collect(), "pcb.component.place each listed part inside the outline"));
        checks.push(check("courtyards_on_board", false, overhang.iter().map(|x| json!(x.message)).collect(), "move each listed part onto the board (pcb.component.place), or grow the outline; a connector meant to overhang the edge can stay"));
        checks.push(check("keepouts", true, keepouts.iter().map(|x| json!(x.message)).collect(), "move the copper out of the keepout, or delete the keepout"));
        // Differential pairs: each routed pair's two lengths against its MatchedLengths tolerance.
        // The verdict is DRC's MatchedLengths check, which also covers net classes.
        let mut pairs = vec![];
        let unmatched: Vec<Value> = lengths.iter().map(|x| json!(x.message)).collect();
        let mut geometry = vec![];
        for pr in coppercraft_route::pairs(b) {
            let (lp, ln) = (coppercraft_route::net_length(b, pr.pos), coppercraft_route::net_length(b, pr.neg));
            if lp == 0 || ln == 0 {
                continue;
            }
            geometry.extend(coppercraft_route::pair_geometry(b, &pr).into_iter().map(Value::from));
            let (np, nn) = (b.net_name(pr.pos).unwrap_or("?"), b.net_name(pr.neg).unwrap_or("?"));
            let tol = coppercraft_route::pair_rules(b, &pr, None).tolerance;
            let mismatch = (lp - ln).abs();
            pairs.push(json!({"pair": pr.name, "nets": [np, nn], "lengths": [lp, ln], "mismatch": mismatch, "tolerance": tol, "matched": tol.map(|t| mismatch <= t)}));
        }
        checks.push(check("matched_lengths", true, unmatched, "lengthen each listed net to within the tolerance of the longest (route it with a small detour); for a pair, route it again with pcb.route.diff_pair so both run side by side"));
        checks.push(check("diff_pair_geometry", false, geometry, "route the pair again with pcb.route.diff_pair, which uses the DiffPairsRouting width and gap and changes layer through a via pair; or change the rule (rules.set DiffPairsRouting) if the stackup needs other numbers"));

        // Advice that does not block.
        checks.push(check("acute_angles", false, coppercraft_drc::acute_angles(b).iter().map(|x| json!({"message": x.message, "at": x.at})).collect(), "reroute each listed corner so the tracks meet at 90 degrees or more (two 45-degree bends); acid traps can over-etch"));
        checks.push(check("erc_warnings", false, warns.iter().map(|x| json!(x.message)).collect(), ""));
        let unverified: Vec<Value> = b.components.iter().filter(|c| c.footprint.name.to_ascii_lowercase().contains("verify") || c.footprint.description.to_ascii_lowercase().contains("verify")).map(|c| json!(format!("{}: footprint {} is drawn from memory; check it against the datasheet before ordering", c.designator, c.footprint.name))).collect();
        // Parts nobody checked against a datasheet (AGENTS.md rule 6), one line per library part
        // and status: one part's components differ when a footprint was chosen for some of them.
        let mut by_part: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
        let mut gone: Vec<Value> = vec![];
        // The active variant's alternates are checked in place of the parts they replace.
        let view = p.active_variant().map(|v| index.view(p, v, None));
        let active = view.as_ref().filter(|v| v.overrides.iter().any(|(_, q)| q.name.eq_ignore_ascii_case("LibReference")));
        let channels = active.map(|_| coppercraft_connect::channels::expand(p).channels_of()).unwrap_or_default();
        for (_, c) in p.sch_components() {
            if let Some(id) = super::choosefp::chosen_id(c).filter(|id| s.footprint_source(id).is_none()) {
                gone.push(json!(format!("{}: its footprint was chosen from `{id}`, which is not in the library; add the library that has it (library.add), or choose another footprint (sch.tools.footprint_manager.set)", c.designator)));
                continue;
            }
            let mut own = vec![c.designator.clone()];
            if let Some(v) = active {
                let names = channels.get(&c.designator).cloned().unwrap_or_else(|| own.clone());
                let (alternates, rest): (Vec<_>, Vec<_>) = names.into_iter().partition(|d| v.alternate(d).is_some());
                if !alternates.is_empty() {
                    own = rest;
                }
                for d in alternates {
                    let id = v.alternate(&d).unwrap_or_default();
                    let status = s.library.get(id).map_or_else(|| v.value(&d, "Verified").unwrap_or("no"), |alt| super::choosefp::alternate_trust(s, c, alt).label());
                    if status != "yes" {
                        by_part.entry((format!("{id}, the alternate in variant {}", v.name), status.to_string())).or_default().push(d);
                    }
                }
                if own.is_empty() {
                    continue;
                }
            }
            let status = match s.library.get(&c.lib_ref) {
                _ if super::choosefp::changed(s, c) => "no".to_string(),
                Some(part) => part.trust().label().to_string(),
                None => param(&c.params, "Verified").unwrap_or("no").to_string(),
            };
            if status != "yes" {
                by_part.entry((c.lib_ref.clone(), status)).or_default().extend(own);
            }
        }
        let unverified_parts: Vec<Value> = gone.into_iter().chain(by_part.into_iter().map(|((id, status), ds)| json!(format!("{} ({id}) is {}: check its pins and footprint against the manufacturer datasheet",
            ds.join(", "), if status == "reference-checked" { "reference-checked only (compared with KiCad's library, not the datasheet)" } else { "unverified" })))).collect();
        checks.push(check("unverified_parts", false, unverified_parts, "read the datasheet, then library.verify {part, by, notes} on a project part (library.create_part makes one from a built-in); parts with no datasheet URL need `datasheet` first"));
        checks.push(check("designators", false, super::designators::crowded(b), "pcb.designators.tidy {} moves each designator to a clear spot beside its part (one placed by hand only when `designators` names it), or pcb.text.move one by hand"));
        checks.push(check("edge_connectors", false, if panel.is_null() { edge_connectors(b) } else { vec![] }, "pcb.component.place the connector so its footprint's board edge mark (Mechanical 14), or the front of its body when it has none, is on the board outline; rotate it so the mouth faces out"));
        checks.push(check("unverified_footprints", false, unverified, "compare the land pattern with the manufacturer datasheet"));
        if b.components.is_empty() {
            checks.push(check("empty", false, vec![json!("the board has no components")], "pcb.update_from_schematic {}"));
        }

        // Against the rules in force, when they came from a fab rules template.
        let fab = super::templates::capability(b);
        if let Some((_, fails)) = &fab {
            checks.push(check("fab", true, fails.clone(), "fix each item, or import another fab's rules with project.add_template"));
        }
        if !panel.is_null() {
            checks.push(check("panel", true, panel_fails, "change rows, cols or rails (pcb.panel.auto again), or move the listed copper in from the V-scores"));
        }
        let ready = checks.iter().all(|c| c.ok || !c.blocking);
        let failing: Vec<&str> = checks.iter().filter(|c| !c.ok && c.blocking).map(|c| c.name).collect();
        let size = if b.outline.is_empty() { Value::Null } else {
            let r: coppercraft_model::geom::Rect = b.outline.iter().flat_map(|e| match e { pcb::Edge::Line { a, b } => vec![*a, *b], pcb::Edge::Arc { arc } => { let r = arc.bbox(); vec![r.min, r.max] } }).collect();
            json!({"width_mm": to_mm(r.width()), "height_mm": to_mm(r.height())})
        };
        Ok(json!({"ready": ready, "failing": failing, "board": {"name": b.name, "size": size, "components": b.components.len(), "copper_layers": b.stack.copper_count()}, "fab": fab.map(|(v, _)| v), "panel": panel, "diff_pairs": pairs, "checks": checks}))
    });

#[cfg(test)]
mod tests {
    use crate::Session;
    use coppercraft_model::sch::{self, PinType};
    use serde_json::json;

    fn kinds(v: &serde_json::Value) -> Vec<String> {
        v["violations"].as_array().unwrap().iter().map(|x| x["kind"].as_str().unwrap().to_string()).collect()
    }

    #[test]
    fn no_erc_on_a_blanket_edge_waives_only_the_pins_inside() {
        use super::{Project, erc};
        let mut s = crate::session();
        s.run("sch.sheet.add", json!({"name": "Top"})).unwrap();
        for (name, x) in [("R1", "1600mil"), ("R2", "3600mil")] {
            s.run("sch.place.part", json!({
                "sheet": 0, "at": [x, "1500mil"], "part": "RES-0603", "designator": name,
            })).unwrap();
        }
        s.run("sch.place.directives.blanket", json!({"sheet": 0, "a": ["1000mil", "1000mil"], "b": ["2200mil", "2000mil"]})).unwrap();
        let has_unconnected = |designator: &str, project: &Project| erc(project).iter().any(|violation| {
            violation.kind == "unconnected_pin" && violation.items.iter().any(|item| {
                item.pin.as_deref().and_then(|pin| pin.rsplit_once('.')).is_some_and(|(name, _)| name == designator)
            })
        });
        assert!(has_unconnected("R1", &s.project));
        assert!(has_unconnected("R2", &s.project));
        s.run("sch.place.no_erc", json!({"sheet": 0, "at": ["1000mil", "1500mil"]})).unwrap();
        assert!(!has_unconnected("R1", &s.project));
        assert!(has_unconnected("R2", &s.project));
    }

    #[test]
    fn specific_no_erc_only_waives_its_selected_rule_and_location() {
        use coppercraft_model::geom::mil;

        let mut s = crate::session();
        s.run("sch.sheet.add", json!({"name": "Top"})).unwrap();
        for (designator, at) in [("R1", "1600mil"), ("R2", "3600mil")] {
            s.run("sch.place.part", json!({
                "sheet": 0, "at": [at, "1500mil"], "part": "RES-0603", "designator": designator,
            })).unwrap();
            let pins = s.run("inspect.pins", json!({"designator": designator})).unwrap();
            let at = &pins["pins"].as_array().unwrap().iter().find(|p| p["pin"] == "1").unwrap()["at"];
            let (x, y) = (at["x"].as_i64().unwrap(), at["y"].as_i64().unwrap());
            s.run("sch.place.wire", json!({
                "sheet": 0, "points": [[x - mil(200.0), y], [x + mil(600.0), y]],
            })).unwrap();
        }
        s.run("sch.place.part", json!({"sheet": 0, "at": ["1600mil", "3500mil"], "part": "RES-0603", "designator": "R3"})).unwrap();
        let has = |s: &Session, kind: &str, name: &str| super::erc(&s.project).iter().any(|v| {
            v.kind == kind && v.items.iter().any(|r| r.pin.as_deref() == Some(name))
        });
        assert!(has(&s, "unconnected_pin", "R3.1"));
        assert!(has(&s, "wire_through_pin", "R1.1"));
        assert!(has(&s, "wire_through_pin", "R2.1"));
        assert!(s.run("sch.place.no_erc", json!({"pin": "R1.1", "violation": "unannotated"})).is_err());

        s.run("sch.place.no_erc", json!({"pin": "R3.1", "violation": "unconnected_pin"})).unwrap();
        assert!(!has(&s, "unconnected_pin", "R3.1"));
        assert!(has(&s, "unconnected_pin", "R3.2"));
        assert!(has(&s, "wire_through_pin", "R1.1"));

        s.run("sch.place.directives.blanket", json!({
            "sheet": 0, "a": ["1000mil", "1000mil"], "b": ["2200mil", "2000mil"],
        })).unwrap();
        s.run("sch.place.no_erc", json!({
            "sheet": 0, "at": ["1000mil", "1500mil"], "violation": "wire_through_pin",
        })).unwrap();
        assert!(!has(&s, "wire_through_pin", "R1.1"));
        assert!(has(&s, "wire_through_pin", "R2.1"));
        assert!(has(&s, "unconnected_pin", "R3.2"));
    }

    /// A wire joins every pin it crosses along its length; ERC names the parts it runs right across.
    #[test]
    fn wire_through_pin_along_long_and_diagonal_wires() {
        use coppercraft_model::geom::mil;
        let mut s = crate::session();
        s.run("sch.sheet.add", json!({"name": "Top"})).unwrap();
        let mut ends = vec![];
        for (designator, x, y) in [("R1", 20000.0, 2000.0), ("R2", 40000.0, 2000.0), ("R3", 6000.0, 20000.0)] {
            s.run("sch.place.part", json!({"sheet": 0, "at": [mil(x), mil(y)], "part": "RES-0603", "designator": designator})).unwrap();
            let pins = s.run("inspect.pins", json!({"designator": designator})).unwrap();
            let at = &pins["pins"].as_array().unwrap().iter().find(|p| p["pin"] == "1").unwrap()["at"];
            ends.push((at["x"].as_i64().unwrap(), at["y"].as_i64().unwrap()));
        }
        // A long horizontal wire through both pins of R1 and R2, and a diagonal one through R3.1.
        let (r1, r3) = (ends[0], ends[2]);
        s.run("sch.place.wire", json!({"sheet": 0, "points": [[r1.0 - mil(15000.0), r1.1], [ends[1].0 + mil(500.0), r1.1]]})).unwrap();
        s.run("sch.place.wire", json!({"sheet": 0, "points": [[r3.0 - mil(3000.0), r3.1 - mil(3000.0)], [r3.0 + mil(3000.0), r3.1 + mil(3000.0)]]})).unwrap();
        s.run("sch.place.power_port", json!({"sheet": 0, "at": [r3.0 - mil(3000.0), r3.1 - mil(3000.0)], "net": "DIAG"})).unwrap();
        let through: Vec<String> = super::erc(&s.project).into_iter().filter(|v| v.kind == "wire_through_pin").filter_map(|v| v.items.iter().find_map(|r| r.pin.clone())).collect();
        assert_eq!(through, ["R1.1", "R2.1"]);
        let nets = coppercraft_connect::netlist(&s.project);
        assert!(nets.net_of("R1", "2").is_some() && nets.net_of("R1", "2") == nets.net_of("R2", "2"));
        assert_eq!((nets.net_of("R3", "1"), nets.net_of("R3", "2")), (Some("DIAG"), None));
    }

    #[test]
    fn a_specific_waiver_preserves_other_conflicts_on_the_same_net() {
        let mut s = crate::session();
        for (sheet, name) in [(0, "First"), (1, "Second"), (2, "Third")] {
            s.run("sch.sheet.add", json!({"name": name})).unwrap();
            s.run("sch.place.part", json!({
                "sheet": sheet, "part": "RES-0603", "at": ["1000mil", "1000mil"], "designator": format!("R{}", sheet + 1),
            })).unwrap();
            s.run("sch.place.net_label", json!({"sheet": sheet, "at": ["800mil", "1000mil"], "text": "NET"})).unwrap();
        }
        let set_pin = |s: &mut Session, sheet: usize, kind| {
            let sch::Kind::Component(part) = &mut s.project.sheets[sheet].items[0].kind else { panic!("missing part") };
            part.symbol.pins.iter_mut().find(|pin| pin.number == "1").unwrap().electrical = kind;
        };
        let pins = |s: &Session, kind| super::erc(&s.project).into_iter().find(|v| v.kind == kind)
            .map(|v| v.items.into_iter().filter_map(|item| item.pin).collect::<Vec<_>>()).unwrap_or_default();
        for sheet in 0..3 {
            set_pin(&mut s, sheet, PinType::Output);
        }
        s.run("sch.place.no_erc", json!({"pin": "R1.1", "violation": "output_conflict"})).unwrap();
        assert_eq!(pins(&s, "output_conflict"), ["R2.1", "R3.1"]);

        set_pin(&mut s, 2, PinType::Power);
        s.run("sch.erc.set_matrix", json!({"a": "Output", "b": "Power", "level": "Error"})).unwrap();
        s.run("sch.place.no_erc", json!({"pin": "R1.1", "violation": "pin_conflict"})).unwrap();
        assert_eq!(pins(&s, "pin_conflict"), ["R2.1", "R3.1"]);

        for sheet in 0..3 {
            set_pin(&mut s, sheet, PinType::Input);
        }
        s.run("sch.place.no_erc", json!({"pin": "R1.1", "violation": "undriven_input"})).unwrap();
        assert_eq!(pins(&s, "undriven_input"), ["R2.1", "R3.1"]);
        set_pin(&mut s, 0, PinType::Output);
        assert!(pins(&s, "undriven_input").is_empty());
    }

    #[test]
    fn erc_levels_and_the_connection_matrix_come_from_the_project() {
        let mut s = crate::session();
        s.run("sch.sheet.add", json!({"name": "A"})).unwrap();
        s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["1000mil", "1000mil"]})).unwrap();
        let sev = |s: &mut Session, kind: &str| s.run("sch.erc", json!({})).unwrap()["violations"].as_array().unwrap().iter().find(|x| x["kind"] == kind).map(|x| x["severity"].as_str().unwrap().to_string());
        assert_eq!(sev(&mut s, "unannotated").as_deref(), Some("error"));
        s.run("sch.erc.set_level", json!({"kind": "unannotated", "level": "Warning"})).unwrap();
        assert_eq!(sev(&mut s, "unannotated").as_deref(), Some("warning"));
        s.run("sch.erc.set_level", json!({"kind": "unannotated", "level": "Fatal Error"})).unwrap();
        assert_eq!(sev(&mut s, "unannotated").as_deref(), Some("fatal"));
        s.run("sch.erc.set_level", json!({"kind": "unannotated", "level": "No Report"})).unwrap();
        assert_eq!(sev(&mut s, "unannotated"), None);
        assert!(s.run("sch.erc.set_level", json!({"kind": "unannotated", "level": "loud"})).is_err());
        let m = s.run("sch.erc.options", json!({})).unwrap();
        assert_eq!(m["matrix"][2].as_str(), Some("NWEENEEEE"), "{m}");
        s.run("sch.erc.set_matrix", json!({"a": "Output", "b": "Power", "level": "No Report"})).unwrap();
        let m = s.run("sch.erc.options", json!({})).unwrap();
        assert_eq!(m["matrix"][2].as_str(), Some("NWEENEENE"), "{m}");
        assert_eq!(m["matrix"][7].as_str(), Some("NWNENEENN"), "{m}");
        assert_eq!(m["levels"]["unannotated"], "No Report");
        assert!(s.run("sch.erc.set_matrix", json!({"a": "Nope", "b": "Power", "level": "Error"})).is_err());
    }

    #[test]
    fn the_matrix_severity_is_applied_to_connected_outputs_and_blocks_fab_when_fatal() {
        let mut s = crate::session();
        s.run("sch.sheet.add", json!({"name": "A"})).unwrap();
        s.run("pcb.board.add", json!({"name": "B"})).unwrap();
        for (designator, x) in [("R1", "1000mil"), ("R2", "2000mil")] {
            s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": [x, "1000mil"], "designator": designator})).unwrap();
        }
        s.run("sch.connect", json!({"sheet": 0, "from": "R1.2", "to": "R2.1"})).unwrap();
        for item in &mut s.project.sheets[0].items {
            let sch::Kind::Component(c) = &mut item.kind else { continue };
            let pin = if c.designator == "R1" { "2" } else { "1" };
            c.symbol.pins.iter_mut().find(|p| p.number == pin).unwrap().electrical = PinType::Output;
        }
        s.run("sch.erc.set_level", json!({"kind": "unconnected_pin", "level": "No Report"})).unwrap();

        for (level, code, errors) in [("Warning", "warning", 0), ("Fatal Error", "fatal", 1)] {
            s.run("sch.erc.set_matrix", json!({"a": "Output", "b": "Output", "level": level})).unwrap();
            let erc = s.run("sch.erc", json!({})).unwrap();
            let row = erc["violations"].as_array().unwrap().iter().find(|r| r["kind"] == "output_conflict").unwrap();
            assert_eq!(row["severity"], code);
            assert_eq!(erc["errors"], errors);
            let design = s.run("design.check", json!({})).unwrap();
            let check = design["checks"].as_array().unwrap().iter().find(|r| r["name"] == "erc").unwrap();
            assert_eq!(check["count"], errors);
        }
        s.run("sch.erc.set_matrix", json!({"a": "Output", "b": "Output", "level": "No Report"})).unwrap();
        assert!(!kinds(&s.run("sch.erc", json!({})).unwrap()).contains(&"output_conflict".to_string()));

        let r2 = s.project.sheets[0].items.iter_mut().find_map(|item| match &mut item.kind {
            sch::Kind::Component(c) if c.designator == "R2" => Some(c),
            _ => None,
        }).unwrap();
        r2.symbol.pins.iter_mut().find(|p| p.number == "1").unwrap().electrical = PinType::Power;
        s.run("sch.erc.set_matrix", json!({"a": "Output", "b": "Power", "level": "Fatal Error"})).unwrap();
        let erc = s.run("sch.erc", json!({})).unwrap();
        let row = erc["violations"].as_array().unwrap().iter().find(|r| r["kind"] == "pin_conflict").unwrap();
        assert_eq!(row["severity"], "fatal");
    }

    #[test]
    fn a_power_output_sources_supply_pins_and_clashes_with_other_outputs() {
        let mut s = crate::session();
        s.run("sch.sheet.add", json!({"name": "Top"})).unwrap();
        s.run("sch.place.part", json!({"sheet": 0, "at": ["2000mil", "3000mil"], "part": "AP2112K-3.3TRG1", "designator": "U1"})).unwrap();
        for (designator, x) in [("R1", "4000mil"), ("R2", "5000mil")] {
            s.run("sch.place.part", json!({"sheet": 0, "at": [x, "2000mil"], "part": "RES-0603", "designator": designator})).unwrap();
        }
        let set = |s: &mut Session, designator: &str, kind: PinType| {
            let c = s.project.sheets[0].items.iter_mut().find_map(|i| match &mut i.kind {
                sch::Kind::Component(c) if c.designator == designator => Some(c),
                _ => None,
            }).unwrap();
            c.symbol.pins.iter_mut().find(|p| p.number == "1").unwrap().electrical = kind;
        };
        set(&mut s, "R1", PinType::Power);
        s.run("sch.connect", json!({"from": "U1.5", "to": "R1.1"})).unwrap();
        let found = |s: &mut Session| kinds(&s.run("sch.erc", json!({})).unwrap());
        // No power port on the net: the regulator output alone sources it.
        let k = found(&mut s);
        assert!(!k.iter().any(|k| k == "pin_conflict" || k == "power_without_source"), "{k:?}");

        s.run("sch.connect", json!({"from": "R2.1", "to": "R1.1"})).unwrap();
        for other in [PinType::Output, PinType::PowerOutput] {
            set(&mut s, "R2", other);
            let erc = s.run("sch.erc", json!({})).unwrap();
            let row = erc["violations"].as_array().unwrap().iter().find(|v| v["kind"] == "pin_conflict").unwrap();
            assert_eq!(row["severity"], "error", "{other:?}");
        }
        s.run("sch.erc.set_matrix", json!({"a": "Power Output", "b": "Power Output", "level": "No Report"})).unwrap();
        assert!(!found(&mut s).iter().any(|k| k == "pin_conflict"));
        let o = s.run("sch.erc.options", json!({})).unwrap();
        assert_eq!(o["pin_types"][8], "Power Output");
        assert_eq!(o["matrix"].as_array().unwrap().len(), 9);
    }

    #[test]
    fn only_supply_outputs_of_one_symbol_may_share_a_net() {
        for kind in [PinType::Output, PinType::PowerOutput] {
            let mut s = crate::session();
            s.run("sch.sheet.add", json!({"name": "Top"})).unwrap();
            for (designator, x) in [("R1", "2000mil"), ("R2", "4000mil")] {
                s.run("sch.place.part", json!({"sheet": 0, "at": [x, "2000mil"], "part": "RES-0603", "designator": designator})).unwrap();
                let c = s.project.sheets[0].items.iter_mut().find_map(|i| match &mut i.kind {
                    sch::Kind::Component(c) if c.designator == designator => Some(c),
                    _ => None,
                }).unwrap();
                c.symbol.pins.iter_mut().for_each(|p| p.electrical = kind);
            }
            let clashes = |s: &mut Session| kinds(&s.run("sch.erc", json!({})).unwrap()).iter().filter(|k| *k == "pin_conflict" || *k == "output_conflict").count();
            s.run("sch.connect", json!({"from": "R1.1", "to": "R1.2"})).unwrap();
            assert_eq!(clashes(&mut s), usize::from(kind == PinType::Output), "{kind:?}");
            s.run("sch.connect", json!({"from": "R2.1", "to": "R1.1"})).unwrap();
            assert_eq!(clashes(&mut s), 1, "{kind:?}");
        }
    }

    #[test]
    fn outputs_of_two_units_of_one_part_still_clash() {
        let mut s = crate::session();
        s.run("sch.sheet.add", json!({"name": "Top"})).unwrap();
        for (unit, x) in [(1, "2000mil"), (2, "4000mil")] {
            s.run("sch.place.part", json!({"sheet": 0, "at": [x, "2000mil"], "part": "LM358DR", "designator": "U1", "unit": unit})).unwrap();
        }
        s.run("sch.connect", json!({"from": "U1.1", "to": "U1.7"})).unwrap();
        assert!(kinds(&s.run("sch.erc", json!({})).unwrap()).iter().any(|k| k == "output_conflict"));
    }

    #[test]
    fn erc_resolves_sources_by_compiled_net_for_local_power_ports() {
        let mut session = crate::session();
        for (sheet, name, designator) in [(0, "A", "R1"), (1, "B", "R2")] {
            session.run("sch.sheet.add", json!({"name": name})).unwrap();
            session.run("sch.place.part", json!({"sheet": sheet, "part": "RES-0603", "at": ["1000mil", "1000mil"], "designator": designator})).unwrap();
            let sch::Kind::Component(component) = &mut session.project.sheets[sheet].items[0].kind else { unreachable!() };
            component.symbol.pins.iter_mut().find(|pin| pin.number == "1").unwrap().electrical = PinType::Power;
            session.run("sch.place.power_port", json!({"sheet": sheet, "at": ["800mil", "1000mil"], "net": "VCC"})).unwrap();
        }
        session.run("sch.set_net_scope", json!({"scope": "Strict Hierarchical"})).unwrap();
        assert!(!kinds(&session.run("sch.erc", json!({})).unwrap()).iter().any(|kind| kind == "power_without_source"));

        session.project.sheets[1].items.retain(|item| !matches!(item.kind, sch::Kind::PowerPort(_)));
        session.run("sch.place.net_label", json!({"sheet": 1, "at": ["800mil", "1000mil"], "text": "VCC"})).unwrap();
        let report = session.run("sch.erc", json!({})).unwrap();
        let warnings: Vec<_> = report["violations"].as_array().unwrap().iter()
            .filter(|result| result["kind"] == "power_without_source")
            .collect();
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0]["items"][0]["sheet"], 1);
    }

    #[test]
    fn erc_finds_the_usual_mistakes() {
        let mut s = crate::session();
        s.run("sch.sheet.add", json!({"name": "A"})).unwrap();
        s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["1000mil", "1000mil"], "designator": "R1"})).unwrap();
        let second = s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["2000mil", "1000mil"], "designator": "R2"})).unwrap()["id"].clone();
        // Placing a second R1 is refused, so make the duplicate by renaming.
        s.run("sch.set_param", json!({"sheet": 0, "id": second, "name": "Designator", "value": "R1"})).unwrap();
        s.run("sch.place.part", json!({"sheet": 0, "part": "CAP-0603", "at": ["1000mil", "2000mil"]})).unwrap();
        s.run("sch.place.power_port", json!({"sheet": 0, "at": ["1300mil", "2000mil"], "net": "VCC"})).unwrap();
        let v = s.run("sch.erc", json!({})).unwrap();
        let un = v["violations"].as_array().unwrap().iter().find(|x| x["kind"] == "unannotated").unwrap();
        assert_eq!(un["objects"][0].as_str().unwrap_or(""), "Component C? on A", "{un}");
        let k = kinds(&v);
        assert!(k.contains(&"duplicate_designator".into()) && k.contains(&"unannotated".into()) && k.contains(&"unconnected_pin".into()), "{k:?}");
        // Every violation says how to fix it.
        assert!(v["violations"].as_array().unwrap().iter().all(|x| !x["fix"].as_str().unwrap().is_empty()));
        s.run("sch.set_param", json!({"sheet": 0, "id": second, "name": "Designator", "value": "R?"})).unwrap();
        s.run("sch.tools.annotate", json!({})).unwrap();
        let k = kinds(&s.run("sch.erc", json!({})).unwrap());
        assert!(!k.contains(&"unannotated".into()) && !k.contains(&"duplicate_designator".into()), "{k:?}");
        // A single pin on a named net, then marked deliberately unused.
        assert!(k.contains(&"single_pin_net".into()) || k.contains(&"unconnected_pin".into()));
        let before = s.run("sch.erc", json!({})).unwrap()["count"].as_u64().unwrap();
        s.run("sch.place.no_erc", json!({"pin": "C1.1"})).unwrap();
        assert_eq!(s.run("sch.erc", json!({})).unwrap()["count"].as_u64().unwrap(), before - 1);
        assert!(s.run("sch.place.no_erc", json!({"pin": "Q9.1"})).unwrap_err().to_string().contains("Q9.1"));
    }

    #[test]
    fn design_check_says_what_is_missing() {
        let mut s = crate::session();
        s.run("pcb.board.add", json!({"name": "B"})).unwrap();
        let v = s.run("design.check", json!({})).unwrap();
        assert_eq!(v["ready"], false);
        assert!(v["failing"].as_array().unwrap().contains(&json!("outline")));
        s.run("pcb.outline.rect", json!({"a": [0, 0], "b": ["20mm", "20mm"]})).unwrap();
        s.run("pcb.place.footprint", json!({"part": "RES-0603", "at": ["30mm", "5mm"], "designator": "R1"})).unwrap();
        s.run("pcb.place.keepout", json!({"a": ["1mm", "1mm"], "b": ["5mm", "5mm"]})).unwrap();
        s.run("pcb.place.line", json!({"board": 0, "layer": 0, "points": [["2mm", "2mm"], ["10mm", "2mm"]], "width": "0.25mm"})).unwrap();
        let v = s.run("design.check", json!({})).unwrap();
        let failing: Vec<&str> = v["failing"].as_array().unwrap().iter().map(|x| x.as_str().unwrap()).collect();
        for want in ["parts_on_board", "keepouts", "board_matches_schematic"] {
            assert!(failing.contains(&want), "{want} not in {failing:?}");
        }
        assert!(!failing.contains(&"outline"));
    }

    #[test]
    fn design_check_names_both_parts_that_share_a_designator() {
        let mut s = crate::session();
        s.run("pcb.board.add", json!({"name": "B"})).unwrap();
        s.run("pcb.outline.rect", json!({"a": [0, 0], "b": ["40mm", "20mm"]})).unwrap();
        let id = s.run("pcb.place.footprint", json!({"part": "RES-0603", "at": ["8mm", "10mm"], "designator": "R1"})).unwrap()["id"].clone();
        let unique = |s: &mut Session| s.run("design.check", json!({})).unwrap()["checks"].as_array().unwrap().iter().find(|c| c["name"] == "unique_designators").unwrap().clone();
        assert_eq!(unique(&mut s)["ok"], true);
        let copy = s.run("edit.copy", json!({"items": [{"id": id, "in": "board", "board": 0}]})).unwrap();
        s.run("edit.paste_special", json!({"at": ["28mm", "10mm"], "board": 0, "clipboard": copy["clipboard"], "keep_designators": true})).unwrap();
        let c = unique(&mut s);
        let said = c["details"][0].as_str().unwrap();
        assert!(c["blocking"] == true && c["count"] == 1 && said.starts_with("R1 is used by 2 parts") && said.contains("(8.000, 10.000) mm") && said.contains("(28.000, 10.000) mm"), "{c}");
    }

    #[test]
    fn design_check_reports_each_status_of_one_part_on_its_own_line() {
        let mut s = crate::session();
        s.run("sch.sheet.add", json!({"name": "Main"})).unwrap();
        for (d, x) in [("R1", "0mil"), ("R2", "1000mil")] {
            s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": [x, 0], "designator": d})).unwrap();
        }
        s.library.parts.iter_mut().find(|p| p.id == "RES-0603").unwrap().checked_against = "KiCad".into();
        s.run("sch.tools.footprint_manager.set", json!({"designators": ["R2"], "footprint": "RES-0805"})).unwrap();
        s.run("pcb.board.add", json!({"name": "B"})).unwrap();
        let said = |s: &mut Session| s.run("design.check", json!({})).unwrap()["checks"].as_array().unwrap().iter().find(|c| c["name"] == "unverified_parts").unwrap().to_string();
        let v = said(&mut s);
        assert!(v.contains("R1 (RES-0603) is reference-checked") && v.contains("R2 (RES-0603) is unverified"), "{v}");
        s.library.parts.retain(|p| p.id != "RES-0805");
        let v = said(&mut s);
        assert!(v.contains("R2: its footprint was chosen from `RES-0805`, which is not in the library; add the library that has it (library.add), or choose another footprint (sch.tools.footprint_manager.set)"), "{v}");
        assert!(!v.contains("R2 (RES-0603)"), "{v}");
    }

    /// The USB-C LED board example builds from commands alone, is ready to order, and its
    /// outputs carry grouped BOM lines with MPNs and the mounting holes in the NPTH drill file.
    #[test]
    fn usb_led_board_example_is_ready() {
        let script: serde_json::Value = serde_json::from_str(include_str!("../../../../examples/usb_led_board.json")).unwrap();
        // The script saves into the working folder; here it saves into a scratch folder instead.
        let dir = std::env::temp_dir().join(format!("coppercraft-usb-led-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut steps: Vec<serde_json::Value> = script.as_array().unwrap().clone();
        for c in steps.iter_mut().filter(|c| c["command"] == "project.save") {
            c["params"]["path"] = json!(dir.join("usb_led_board.ccprj"));
        }
        let at = steps.iter().position(|c| c["command"] == "project.save").unwrap();
        let mut s = crate::session();
        s.run_script(&serde_json::Value::Array(steps[..at].to_vec())).unwrap();
        let r = s.run("design.check", json!({"board": 0})).unwrap();
        assert_eq!(r["ready"], true, "{r:#}");
        assert_eq!(r["fab"], "meets the JLCPCB 2-layer rules (https://jlcpcb.com/capabilities/pcb-capabilities checked 2026-12-20)", "{r:#}");
        let crowded = r["checks"].as_array().unwrap().iter().find(|c| c["name"] == "designators").unwrap();
        assert_eq!(crowded["count"], 0, "{crowded}");
        let lcsc = r["checks"].as_array().unwrap().iter().find(|c| c["name"] == "lcsc").unwrap();
        assert_eq!(lcsc["count"], 0, "{lcsc}");
        let value = r["checks"].as_array().unwrap().iter().find(|c| c["name"] == "value").unwrap();
        assert_eq!(value["count"], 0, "{value}");
        assert_eq!(value["blocking"], false, "{value}");
        s.run_script(&serde_json::Value::Array(steps[at..].to_vec())).unwrap();
        let files: Vec<std::path::PathBuf> = walk(&dir.join("Project Outputs"));
        let bom = std::fs::read_to_string(files.iter().find(|f| f.to_string_lossy().ends_with("BOM-JLCPCB.csv")).unwrap()).unwrap();
        assert!(bom.starts_with("Comment,Designator,Footprint,LCSC Part #\n"), "{bom}");
        assert!(bom.contains("5.1k,\"R1, R2\",R_0603_1608Metric,"), "{bom}");
        let cpl = std::fs::read_to_string(files.iter().find(|f| f.to_string_lossy().ends_with("CPL-JLCPCB.csv")).unwrap()).unwrap();
        assert!(cpl.starts_with("Designator,Mid X,Mid Y,Layer,Rotation\n"), "{cpl}");
        // Parts carry confirmed LCSC numbers (5.1k 0603 is Yageo RC0603FR-075K1L), and the check lists none missing for them.
        assert!(bom.contains("5.1k,\"R1, R2\",R_0603_1608Metric,C105580\n"), "{bom}");
        assert!(bom.contains("\n3.3V,U1,SOT-23-5,C51118\n"), "{bom}");
        // CPL: JLCPCB's sample columns, millimetres, the SOT-23-5 regulator turned 270 from its footprint's zero and
        // every rotation a multiple of 90 here.
        let row = |d: &str| -> Vec<String> { cpl.lines().find(|l| l.starts_with(&format!("{d},"))).unwrap_or_else(|| panic!("no {d} in {cpl}")).split(',').map(String::from).collect() };
        let board = &s.project.boards[0];
        let u1 = board.components.iter().find(|c| c.designator == "U1").unwrap();
        let want = ((u1.placement.rotation + 270.0).rem_euclid(360.0) as i64).to_string();
        assert_eq!(row("U1")[4].trim_end_matches(".00"), want, "{cpl}");
        let j1 = board.components.iter().find(|c| c.designator == "J1").unwrap();
        assert_eq!(row("J1")[4].trim_end_matches(".00"), ((j1.placement.rotation + 180.0).rem_euclid(360.0) as i64).to_string(), "J1 {} {cpl}", j1.footprint.name);
        let r1 = board.components.iter().find(|c| c.designator == "R1").unwrap();
        assert_eq!(row("R1")[4].trim_end_matches(".00"), (r1.placement.rotation.rem_euclid(360.0) as i64).to_string(), "{cpl}");
        assert!(cpl.lines().skip(1).all(|l| l.split(',').nth(3).is_some_and(|x| x == "Top" || x == "Bottom")), "{cpl}");
        let zip = files.iter().find(|f| f.extension().is_some_and(|e| e == "zip")).unwrap();
        fab_zip_is_sound(&std::fs::read(zip).unwrap());
        std::fs::remove_dir_all(&dir).ok();
    }

    /// The checks a fab's CAM would make on the zip: every file is complete, the outline is one
    /// closed loop, and every plated hole lands on a pad on both outer layers.
    fn fab_zip_is_sound(bytes: &[u8]) {
        use std::io::Read;
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut files = std::collections::BTreeMap::new();
        for i in 0..z.len() {
            let mut f = z.by_index(i).unwrap();
            let mut s = String::new();
            f.read_to_string(&mut s).unwrap();
            files.insert(f.name().unwrap().to_string(), s);
        }
        let get = |suffix: &str| files.iter().find(|(n, _)| n.ends_with(suffix)).map(|(_, s)| s.as_str()).unwrap_or_else(|| panic!("no {suffix} in {:?}", files.keys()));
        for (name, text) in files.iter().filter(|(n, _)| n.ends_with(".gbr")) {
            assert!(text.contains("%FSLAX46Y46*%") && text.contains("%MOMM*%") && text.trim_end().ends_with("M02*"), "{name} is incomplete");
        }
        for name in ["-PTH.drl", "-NPTH.drl"] {
            assert!(get(name).trim_end().ends_with("M30"), "{name} is incomplete");
        }
        // Gerber X/Y are modal and, at 4.6 in mm, already nanometres.
        type Op = (char, (i64, i64), (i64, i64));
        let ops = |text: &str| -> Vec<Op> {
            let (mut cur, mut out) = ((0i64, 0i64), vec![]);
            for line in text.lines().filter(|l| !l.starts_with('%')) {
                let Some(d) = ["D01*", "D02*", "D03*"].iter().find(|d| line.ends_with(*d)) else { continue };
                let num = |k: char| line.find(k).map(|i| line[i + 1..].chars().take_while(|c| *c == '-' || c.is_ascii_digit()).collect::<String>().parse::<i64>().unwrap());
                let next = (num('X').unwrap_or(cur.0), num('Y').unwrap_or(cur.1));
                out.push((d.as_bytes()[2] as char, cur, next));
                cur = next;
            }
            out
        };
        let mut degree = std::collections::HashMap::new();
        let edges: Vec<_> = ops(get("Edge_Cuts.gbr")).into_iter().filter(|o| o.0 == '1').collect();
        assert!(edges.len() >= 4, "the outline has {} segments", edges.len());
        for (_, a, b) in &edges {
            *degree.entry(*a).or_insert(0) += 1;
            *degree.entry(*b).or_insert(0) += 1;
        }
        assert!(degree.values().all(|d| *d == 2), "the outline is not one closed loop: {degree:?}");
        let flashes = |suffix: &str| -> Vec<(i64, i64)> { ops(get(suffix)).into_iter().filter(|o| o.0 == '3').map(|o| o.2).collect() };
        let (top, bottom) = (flashes("F_Cu.gbr"), flashes("B_Cu.gbr"));
        let mm = |s: &str| (s.parse::<f64>().unwrap() * 1e6).round() as i64;
        let mut hits = 0;
        let mut start: Option<(i64, i64)> = None;
        for line in get("-PTH.drl").lines().filter(|l| l.starts_with('X') || l.starts_with("G00") || l.starts_with("G01")) {
            // A routed slot (`G00` to its start, `G01` to its end) is flashed at its middle.
            let xy = |p: &str| -> (i64, i64) { let (x, y) = p.split_once('Y').unwrap(); (mm(&x[1..]), mm(y)) };
            let at = if let Some(r) = line.strip_prefix("G00") {
                start = Some(xy(r));
                continue;
            } else if let Some(r) = line.strip_prefix("G01") {
                let (a, b) = (start.take().expect("G01 without G00"), xy(r));
                ((a.0 + b.0) / 2, (a.1 + b.1) / 2)
            } else {
                xy(line)
            };
            for (side, pads) in [("top", &top), ("bottom", &bottom)] {
                assert!(pads.iter().any(|p| (p.0 - at.0).abs() <= 5_000 && (p.1 - at.1).abs() <= 5_000), "plated hole {line} has no pad on the {side}");
            }
            hits += 1;
        }
        assert!(hits >= 16, "only {hits} plated holes");
    }

    #[test]
    fn a_connector_courtyard_on_either_courtyard_layer_reaches_the_edge() {
        use coppercraft_model::geom::{BoardPlacement, mm, pt};
        use coppercraft_model::pcb::{Board, Component, Edge, Item, Kind, Layer};
        let c = [pt(0, 0), pt(mm(30.0), 0), pt(mm(30.0), mm(30.0)), pt(0, mm(30.0))];
        let outline: Vec<Edge> = (0..4).map(|i| Edge::Line { a: c[i], b: c[(i + 1) % 4] }).collect();
        for layer in [Layer::COURTYARD, Layer::BOTTOM_COURTYARD] {
            // The body reaches the left edge; the part's own centre is 5 mm in.
            let mut fp = coppercraft_parts::builtin()[0].footprint.clone();
            fp.name = "USB_C".into();
            let q = [pt(mm(-5.0), mm(-2.0)), pt(mm(2.0), mm(-2.0)), pt(mm(2.0), mm(2.0)), pt(mm(-5.0), mm(2.0))];
            // A pad well inboard, so ignoring the courtyard would report the part.
            let mut pad = fp.items.iter().find(|i| matches!(i.kind, Kind::Pad(_))).unwrap().clone();
            if let Kind::Pad(p) = &mut pad.kind {
                p.at = pt(0, 0);
            }
            fp.items = (0..4).map(|i| Item { id: coppercraft_model::Id(i as u64 + 1), origin: None, net: None, kind: Kind::Track { layer, a: q[i], b: q[(i + 1) % 4], width: 50_000 } }).chain([pad]).collect();
            let comp = Component { part: Default::default(), id: coppercraft_model::Id(9), origin: None, designator: "J1".into(), placement: BoardPlacement { at: pt(mm(5.0), mm(15.0)), rotation: 0.0, mirror: false }, footprint: fp, params: vec![], unique_id: String::new(), locked: false };
            let mut b = Board { outline: outline.clone(), components: vec![comp.into()], ..Default::default() };
            assert_eq!(super::edge_connectors(&b), Vec::<serde_json::Value>::new(), "{layer:?}");
            // Moved in, it is still reported.
            let mut far = (*b.components[0]).clone();
            far.placement.at = pt(mm(15.0), mm(15.0));
            b.components[0] = far.into();
            assert_eq!(super::edge_connectors(&b).len(), 1, "{layer:?}");
        }
    }

    #[test]
    fn a_usb_c_with_its_edge_mark_on_the_outline_is_at_the_edge() {
        let mut s = crate::session();
        for (id, p) in [("pcb.board.add", json!({"name": "T"})), ("pcb.outline.polygon", json!({"board": 0, "points": [[0, 0], ["30mm", 0], ["30mm", "30mm"], [0, "30mm"]]})), ("pcb.place.footprint", json!({"board": 0, "part": "USB-C-16P", "designator": "J1", "at": ["15mm", "3.185mm"]}))] {
            s.run(id, p).unwrap();
        }
        let b = &mut s.project.boards[0];
        let mut j = (*b.components[0]).clone();
        let marks: Vec<_> = j.footprint.items.iter().filter_map(|i| match i.kind { coppercraft_model::pcb::Kind::Track { layer: coppercraft_model::pcb::Layer::BOARD_EDGE, a, b, .. } => Some([j.placement.apply(a).y, j.placement.apply(b).y]), _ => None }).collect();
        assert_eq!(marks, [[0, 0]], "the mark lies on the outline");
        assert_eq!(super::edge_connectors(b), Vec::<serde_json::Value>::new());
        j.placement.at.y = coppercraft_model::geom::mm(5.5);
        b.components[0] = j.into();
        assert_eq!(super::edge_connectors(b).len(), 1);
    }

    #[test]
    fn every_builtin_footprint_alone_passes_drc() {
        use coppercraft_model::geom::{mm, pt};
        use coppercraft_model::geom::BoardPlacement;
        use coppercraft_model::pcb::{Board, Component, Edge};
        let c = [pt(0, 0), pt(mm(60.0), 0), pt(mm(60.0), mm(60.0)), pt(0, mm(60.0))];
        let outline: Vec<Edge> = (0..4).map(|i| Edge::Line { a: c[i], b: c[(i + 1) % 4] }).collect();
        let mut bad = vec![];
        for part in coppercraft_parts::builtin() {
            let comp = Component { part: Default::default(), id: coppercraft_model::Id(1), origin: None, designator: "U1".into(), placement: BoardPlacement { at: pt(mm(30.0), mm(30.0)), rotation: 0.0, mirror: false }, footprint: part.footprint.clone(), params: vec![], unique_id: String::new(), locked: false };
            let b = Board { outline: outline.clone(), components: vec![comp.into()], rules: coppercraft_model::rules::RuleSet::starter().rules, ..Default::default() };
            for v in coppercraft_drc::check_rules(&b, &b.rules) {
                bad.push(format!("{}: {:?} {}", part.id, v.kind, v.message));
            }
        }
        assert!(bad.is_empty(), "{} violations:\n{}", bad.len(), bad.join("\n"));
    }

    fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
        let mut out = vec![];
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() { out.extend(walk(&p)) } else { out.push(p) }
        }
        out
    }
}
