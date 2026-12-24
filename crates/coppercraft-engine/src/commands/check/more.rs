//! More electrical checks: buses, floating labels, wires and directives, the sheet hierarchy,
//! harnesses and symbols. Each violation names its object and the point to jump to, and a No ERC
//! marker at that point waives it.

use super::{ErcViolation, PinInfo, SchRef};
use coppercraft_connect::erc_options::{ErcOptions, KINDS, Level};
use coppercraft_model::contact::{Lines, Meeting};
use coppercraft_model::geom::{Point, distance_to_segment, to_mm};
use coppercraft_model::{Project, sch};
use std::collections::{BTreeMap, HashSet};

mod bus;
mod floating;
mod harness;
mod hierarchy;
pub(super) mod library;
mod pairs;
mod ports;
mod symbols;
#[cfg(test)]
mod tests;

/// What the checks read.
pub(super) struct Ctx<'a> {
    /// The design as compiled: each use of a repeated sheet is a sheet of its own.
    pub p: &'a Project,
    /// The sheets as drawn, without what compile masks cover. A drawn sheet has the index of its
    /// first use in `p`, which is how `netlist` knows it.
    pub drawing: &'a Project,
    pub design: &'a coppercraft_connect::channels::Design<'a>,
    pub netlist: &'a coppercraft_connect::Netlist,
    pub pins: &'a BTreeMap<(String, String), PinInfo>,
    pub opts: &'a ErcOptions,
}

/// Electrical violations a No ERC marker can be told to waive, with the name shown for each.
pub const NO_ERC_RULES: &[(&str, &str)] = &[
    ("unconnected_pin", "Unconnected pin"),
    ("single_pin_net", "Single-pin net"),
    ("undriven_input", "Undriven input"),
    ("power_without_source", "Power without a source"),
    ("output_conflict", "Conflicting outputs"),
    ("pin_conflict", "Incompatible pin types"),
    ("wire_through_pin", "Wire across a part"),
    ("wire_over_pin", "Wire over a pin it does not end on"),
    ("sheet_entry_no_port", "Sheet entry without a port"),
    ("bus_width_mismatch", "Bus width mismatch"),
    ("corner_on_wire", "Wire corner on the side of another wire"),
    ("connections", "All connection violations"),
    ("unconnected_wire", "Wire end on nothing"),
    ("floating_net_label", "Net label on nothing"),
    ("floating_power_object", "Power port on nothing"),
    ("floating_directive", "Directive on no net"),
    ("net_parameter_no_name", "Net parameter with no name"),
    ("net_parameter_no_value", "Net parameter with no value"),
    ("parameter_value_conflict", "Net parameter with two values"),
    ("diff_pair_missing_positive", "Differential pair with no positive net"),
    ("diff_pair_missing_negative", "Differential pair with no negative net"),
    ("diff_pair_polarity_inverted", "Differential pair wired the wrong way round"),
    ("diff_pair_multiple", "Net in two differential pairs"),
    ("bus_range_syntax", "Bus range written wrongly"),
    ("bus_illegal_range", "Bus range with a negative index"),
    ("bus_ordering", "Bus ranges running opposite ways"),
    ("bus_index_out_of_range", "Bus index outside the bus range"),
    ("bus_wire_mismatch", "Wire ending on a bus"),
    ("missing_child_sheet", "Sheet symbol with no sheet"),
    ("ambiguous_sheet_path", "Sheet symbol file fitting several sheets"),
    ("sheet_name_clash", "Sheet symbols with one name"),
    ("sheet_symbol_duplicate_entry", "Sheet entry repeated"),
    ("port_not_linked", "Port with no sheet entry above"),
    ("duplicate_ports", "Port repeated on a sheet"),
    ("component_duplicate_pins", "Symbol with a pin number twice"),
    ("pin_visibility_mismatch", "Pin hidden on one unit only"),
    ("harness_missing_type", "Harness connector with no type"),
    ("harness_unknown_type", "Harness connector of an unknown type"),
    ("harness_on_wire", "Wire ending on a signal harness"),
    ("bus_on_harness", "Bus ending on a signal harness"),
    ("harness_on_bus", "Signal harness ending on a bus"),
    ("harness_invalid_connection", "Wire on a harness connector's exit"),
    ("harness_unconnected_entry", "Harness entry connected to nothing"),
    ("port_no_match", "Port name used once"),
    ("unconnected_object", "Port or sheet entry wired to nothing"),
    ("connection_problem", "Port type against what shares its net"),
    ("invalid_pin_mapping", "Pin with no pad on the footprint"),
];

/// What a `connections` marker covers: the pin and wiring violations.
pub(super) const CONNECTION_KINDS: &[&str] = &["unconnected_pin", "single_pin_net", "undriven_input", "power_without_source", "output_conflict", "pin_conflict", "bus_width_mismatch", "wire_through_pin", "wire_over_pin", "unconnected_wire"];

/// The name of a kind of violation in plain words, as Project Options lists it.
pub fn title(kind: &str) -> &str {
    KINDS.iter().find(|k| k.0 == kind).map_or(kind, |k| k.1)
}

fn default_level(kind: &str) -> Option<Level> {
    KINDS.iter().find(|k| k.0 == kind).and_then(|k| k.2)
}

/// One object on a sheet and the point a violation is at.
#[derive(Clone, Copy)]
pub(super) struct Spot {
    pub sheet: usize,
    pub id: u64,
    pub at: Point,
}

impl Spot {
    fn item(self) -> SchRef {
        SchRef { sheet: self.sheet, id: self.id, pin: None }
    }
}

/// Add a violation of `kind` at its built-in level.
pub(super) fn report(out: &mut Vec<ErcViolation>, kind: &'static str, spot: Spot, message: String, fix: impl Into<String>) {
    let severity = default_level(kind).and_then(Level::report_code).unwrap_or("warning");
    out.push(ErcViolation { kind, severity, message, fix: fix.into(), at: Some(spot.at), items: vec![spot.item()] });
}

/// Whether `at` is on the line through `points`.
pub(super) fn on(points: &[Point], at: Point) -> bool {
    points.windows(2).any(|w| distance_to_segment(at, w[0], w[1]) < 1.0)
}

pub(super) fn loc(p: Point) -> String {
    format!("({:.2}mm, {:.2}mm)", to_mm(p.x), to_mm(p.y))
}

/// One drawn sheet, sorted into what the checks ask about.
pub(super) struct View<'a> {
    pub si: usize,
    pub sheet: &'a sch::Sheet,
    pub wires: Lines<u64>,
    pub buses: Lines<u64>,
    pub harnesses: Lines<u64>,
    /// Pin ends, port ends, sheet entries and harness entries: where a wire or power port connects.
    pub anchors: Meeting<()>,
    /// Both ends of every bus entry.
    pub bus_entries: HashSet<Point>,
    /// The wires that carry a net label, power port or port.
    pub named_wires: HashSet<u64>,
}

impl<'a> View<'a> {
    fn new(si: usize, sheet: &'a sch::Sheet) -> View<'a> {
        let (mut wires, mut buses, mut harnesses) = (vec![], vec![], vec![]);
        let (mut anchors, mut bus_entries, mut names) = (HashSet::<Point>::new(), HashSet::new(), vec![]);
        for item in &sheet.items {
            match &item.kind {
                sch::Kind::Wire { points, .. } => wires.push((item.id.0, points.as_slice())),
                sch::Kind::Bus { points, .. } => buses.push((item.id.0, points.as_slice())),
                sch::Kind::SignalHarness { points, .. } => harnesses.push((item.id.0, points.as_slice())),
                sch::Kind::BusEntry { a, b } => bus_entries.extend([*a, *b]),
                sch::Kind::NetLabel(l) => names.push(l.at),
                sch::Kind::PowerPort(x) => names.push(x.at),
                sch::Kind::Port(x) => {
                    anchors.extend(coppercraft_connect::port_ends(x));
                    names.extend(coppercraft_connect::port_ends(x));
                }
                sch::Kind::Component(c) => anchors.extend(c.symbol.pins.iter().filter(|pin| pin.part == 0 || pin.part == c.part).map(|pin| c.placement.apply(pin.hot()))),
                sch::Kind::SheetSymbol(ss) => anchors.extend(ss.entries.iter().map(|e| coppercraft_connect::entry_point(ss, e))),
                sch::Kind::HarnessConnector(c) => anchors.extend(c.entries.iter().map(|e| coppercraft_connect::harness::entry_point(c, e))),
                _ => {}
            }
        }
        let wires = Lines::new(wires);
        let named_wires = names.iter().flat_map(|at| wires.joined(*at, None)).collect();
        View { si, sheet, wires, buses: Lines::new(buses), harnesses: Lines::new(harnesses), anchors: anchors.into_iter().map(|p| ((), p)).collect(), bus_entries, named_wires }
    }

    pub(super) fn spot(&self, item: &sch::Item, at: Point) -> Spot {
        Spot { sheet: self.si, id: item.id.0, at }
    }
}

/// A parameter set directive whose tip is on a net.
pub(super) struct Directive<'a> {
    pub spot: Spot,
    pub set: &'a sch::ParameterSet,
    pub net: &'a str,
}

/// Every directive on a net, in sheet order.
fn directives<'a>(c: &'a Ctx) -> Vec<Directive<'a>> {
    let mut out = vec![];
    for (si, sheet) in c.drawing.sheets.iter().enumerate() {
        for item in &sheet.items {
            if let sch::Kind::ParameterSet(set) = &item.kind
                && let Some(net) = c.netlist.directives.get(&(si, item.id))
            {
                out.push(Directive { spot: Spot { sheet: si, id: item.id.0, at: set.at }, set, net });
            }
        }
    }
    out
}

/// What the netlist compiler says that no check here says with a place to jump to.
fn netlist_warnings(c: &Ctx, out: &mut Vec<ErcViolation>) {
    const LOCATED: [(&str, &str); 3] = [("sheet entry ", " has no port "), ("sheet symbol ", ": no sheet to open"), ("a parameter set (", " touches no net")];
    for w in c.netlist.warnings.iter().filter(|w| !c.design.issues.iter().any(|i| i.message == **w)) {
        if LOCATED.iter().any(|(start, part)| w.starts_with(start) && w.contains(part)) {
            continue;
        }
        let split = w.starts_with("pin ") && w.contains(" but it is one pin ");
        let short = split || w.starts_with("net ") && w.contains(" also named ");
        if let Some(place) = c.netlist.places.get(w) {
            let items = place.items.iter().map(|id| SchRef { sheet: place.sheet, id: id.0, pin: None }).collect();
            out.push(ErcViolation { kind: "net_short", severity: "error", message: w.clone(), fix: "if they are two nets, delete what joins them (edit.delete) or end it on only one of them; if they are one, give it one name".into(), at: Some(place.at), items });
            continue;
        }
        let fix = if split { "wire the pin the same on every unit (sch.connect)" } else { "give each net one name" };
        out.push(ErcViolation { kind: if short { "net_short" } else { "netlist" }, severity: if short { "error" } else { "warning" }, message: w.clone(), fix: fix.into(), at: None, items: vec![] });
    }
}

/// Wires with a corner on the side of another net's wire. Altium's own boards do not show whether it
/// joins those, so say so instead of guessing.
fn corners(c: &Ctx, out: &mut Vec<ErcViolation>) {
    for u in &c.netlist.unsure {
        let message = format!("a wire turns on the side of another wire on {} at {}, but the two do not join", c.p.sheets[u.sheet].name, loc(u.at));
        report(out, "corner_on_wire", Spot { sheet: u.sheet, id: u.corner.0, at: u.at }, message, "to join them, put a junction there (sch.place.manual_junction) or end the wire there; to keep them apart, move the corner off the other wire (sch.wire.vertex)");
        if let Some(v) = out.last_mut() {
            v.items.push(SchRef { sheet: u.sheet, id: u.side.0, pin: None });
        }
    }
}

/// Every violation these checks find, before No ERC markers and the levels of Project Options.
pub(super) fn run(c: &Ctx) -> Vec<ErcViolation> {
    let mut out = vec![];
    harness::issues(c, &mut out);
    hierarchy::entries(c, &mut out);
    netlist_warnings(c, &mut out);
    corners(c, &mut out);
    let port_names = ports::names(c);
    for (si, sheet) in c.drawing.sheets.iter().enumerate() {
        let v = View::new(si, sheet);
        bus::check(&v, &mut out);
        ports::check(c, &v, &port_names, &mut out);
        floating::check(c, &v, &mut out);
        harness::check(c, &v, &mut out);
        hierarchy::symbols(c, &v, &mut out);
        symbols::pins(&v, &mut out);
    }
    floating::parameters(c, &mut out);
    pairs::check(c, &mut out);
    symbols::visibility(c, &mut out);
    hierarchy::documents(c, &mut out);
    harness::types(c, &mut out);
    // A kind that is off unless asked for is reported only once a level is set for it.
    out.retain(|v| default_level(v.kind) != Some(Level::NoReport) || c.opts.levels.contains_key(v.kind));
    out
}

/// Every violation with `true` for the ones a No ERC marker waives, which [`super::erc`] leaves out.
pub fn erc_with_suppressed(p: &Project) -> Vec<(ErcViolation, bool)> {
    let live: Vec<(&'static str, Option<Point>, String)> = super::erc(p).into_iter().map(|v| (v.kind, v.at, v.message)).collect();
    super::erc_marked(p, false).into_iter().map(|v| {
        let suppressed = !live.iter().any(|(k, at, m)| *k == v.kind && *at == v.at && *m == v.message);
        (v, suppressed)
    }).collect()
}
