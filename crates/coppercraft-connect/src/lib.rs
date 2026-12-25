//! Schematic connectivity: which pins are joined, and what each net is called.
//!
//! Wires join where an end lands on another wire or where a junction sits. Pin ends join a
//! wire at its ends, corners and junctions. Net labels and power ports name the wire they
//! sit on. The project’s NetIdentifierScope controls whether labels, ports and power ports
//! join across sheets. Hidden pins join globally by name. A net takes its name from a net
//! label, then a power port, a port, a sheet entry, or the first pin.

pub mod built;
pub mod bus_ends;
pub mod channel_names;
pub mod channels;
pub mod directives;
pub mod erc_kinds;
pub mod erc_options;
pub mod harness;
mod harness_bus;
mod naming;
pub mod spelling;
mod ties;
pub mod top;
pub mod variants;
pub mod xref;

use coppercraft_model::Project;
use coppercraft_model::contact::{Contacts, Lines, Part};
use coppercraft_model::geom::{Point, distance_to_segment, to_mm};
use coppercraft_model::sch::{Kind, SheetEntry, SheetSymbol};
use serde::Serialize;
pub use naming::{HIGHER_PARAM, NAMING_PARAMS, NUMBERS_PARAM, POWER_PARAM, is_net_option, naming_option};
use spelling::{fold, same};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct PinRef {
    pub designator: String,
    pub pin: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Net {
    pub name: String,
    pub pins: Vec<PinRef>,
}

/// What a warning about one net is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetIssue {
    /// One net with several names.
    Names,
    /// One name with capital letters in different places.
    Spelling,
    /// Two separate nets with one name.
    Duplicate,
    /// One pin on several nets.
    SplitPin,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct Netlist {
    pub nets: Vec<Net>,
    pub warnings: Vec<String>,
    /// The warnings that are about one net, by their text: what each is and the net.
    #[serde(skip)]
    pub about: HashMap<String, (NetIssue, String)>,
    /// The net each wire, net label, power port and port is on, by (sheet, item id), for
    /// highlighting a net on the sheets.
    #[serde(skip)]
    pub items: BTreeMap<(usize, coppercraft_model::Id), String>,
    /// Net labels that touch no wire, bus, pin or other connection, by (sheet, item id).
    #[serde(skip)]
    pub loose_labels: std::collections::BTreeSet<(usize, coppercraft_model::Id)>,
    /// Ports in the same compiled connection share a group, even without component pins.
    #[serde(skip)]
    pub port_groups: BTreeMap<(usize, coppercraft_model::Id), usize>,
    /// The same groups for sheet entries, by (sheet, sheet symbol, place in its list of entries),
    /// with the net the entry is on when that has pins.
    #[serde(skip)]
    pub entries: BTreeMap<(usize, coppercraft_model::Id, usize), (usize, Option<String>)>,
    /// Parameters given to nets by parameter set directives, by net name (`ClassName` puts a
    /// net in that PCB net class).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, Vec<coppercraft_model::Param>>,
    /// The net each parameter set directive's tip is on, by (compiled sheet, item id).
    #[serde(skip)]
    pub directives: BTreeMap<(usize, coppercraft_model::Id), String>,
    /// The nets each parameter set directive on a bus applies to: those its range names (D0 to D7 of
    /// `D[0..7]`). None when the bus has no range, or no pins on its nets.
    #[serde(skip)]
    pub bus_directives: BTreeMap<(usize, coppercraft_model::Id), Vec<String>>,
    /// In a project made here, the ports and sheet entries whose bus Altium joins to other nets, in words.
    #[serde(skip)]
    pub altium_differs: BTreeSet<String>,
    /// The drawn sheet of each compiled one: a sheet used by several channels is compiled once for
    /// each. The first channel keeps the drawn sheet's index, so `items` finds it directly.
    #[serde(skip)]
    pub drawn: Vec<usize>,
    /// The first channel (R1.1) of each repeated drawn part (R1), which [`Netlist::net_of`] also finds.
    #[serde(skip)]
    pub first_channel: BTreeMap<String, String>,
    /// The drawn part (R1) of each channel's part (R1.2).
    #[serde(skip)]
    pub drawn_names: BTreeMap<String, String>,
    /// Where on a sheet a warning is, for the warnings that have a place, by the warning.
    #[serde(skip)]
    pub places: BTreeMap<String, Place>,
    /// Wire corners on the side of a wire of another net. They do not join, but look as if they might.
    #[serde(skip)]
    pub unsure: Vec<Unsure>,
}

/// A point on a compiled sheet and the items there.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub sheet: usize,
    pub at: Point,
    pub items: Vec<coppercraft_model::Id>,
    /// The two names that meet there, both empty where none do.
    pub names: [String; 2],
}

/// A corner of the wire `corner` on the side of the wire `side`, which do not join there.
#[derive(Debug, Clone, PartialEq)]
pub struct Unsure {
    pub sheet: usize,
    pub at: Point,
    pub corner: coppercraft_model::Id,
    pub side: coppercraft_model::Id,
}

impl Netlist {
    pub fn net_of(&self, designator: &str, pin: &str) -> Option<&str> {
        let find = |d: &str| self.nets.iter().find(|n| n.pins.iter().any(|p| p.designator == d && p.pin == pin)).map(|n| n.name.as_str());
        find(designator).or_else(|| find(self.first_channel.get(designator)?))
    }
    /// The nets a drawn object is on: one, or one for each channel of its sheet.
    pub fn nets_at(&self, sheet: usize, id: coppercraft_model::Id) -> impl Iterator<Item = &str> {
        self.drawn.iter().enumerate().filter(move |(_, d)| **d == sheet).filter_map(move |(si, _)| self.items.get(&(si, id)).map(String::as_str))
    }
    pub fn get(&self, name: &str) -> Option<&Net> {
        self.nets.iter().find(|n| n.name == name)
    }
}

/// The net each pin is on, for a caller that asks about many pins of one [`Netlist`].
pub struct PinNets<'a> {
    of: HashMap<(&'a str, &'a str), &'a Net>,
    netlist: &'a Netlist,
}

impl<'a> PinNets<'a> {
    pub fn new(netlist: &'a Netlist) -> PinNets<'a> {
        let mut of = HashMap::new();
        for net in &netlist.nets {
            for p in &net.pins {
                of.entry((p.designator.as_str(), p.pin.as_str())).or_insert(net);
            }
        }
        PinNets { of, netlist }
    }
    /// The same net as [`Netlist::net_of`].
    pub fn get(&self, designator: &str, pin: &str) -> Option<&'a Net> {
        let find = |d: &str| self.of.get(&(d, pin)).copied();
        find(designator).or_else(|| find(self.netlist.first_channel.get(designator)?))
    }
}

struct Uf(Vec<usize>);
impl Uf {
    fn add(&mut self) -> usize {
        self.0.push(self.0.len());
        self.0.len() - 1
    }
    fn find(&mut self, mut x: usize) -> usize {
        while self.0[x] != x {
            self.0[x] = self.0[self.0[x]];
            x = self.0[x];
        }
        x
    }
    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        if a != b {
            self.0[a.max(b)] = a.min(b);
        }
    }
}

/// Names by strength, weakest first: a net label beats a power port beats a port beats a sheet
/// entry, as in Altium with its naming options off ([`naming`] has those).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Strength {
    Entry,
    Port,
    Power,
    Label,
}

/// The project parameter that holds the net identifier scope.
pub const SCOPE_PARAM: &str = "NetIdentifierScope";

/// How far net labels and ports reach, as Altium's Net Identifier Scope option.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub enum NetScope {
    /// Hierarchical when a sheet symbol has a sheet entry. With symbols but no entries, Flat when
    /// there are ports and Global when there are none, as Altium. Global with no sheet symbols.
    #[default]
    Automatic,
    /// Net labels and ports join by name across every sheet; sheet entries still join the
    /// ports of their child sheet.
    Global,
    /// Net labels stay on their sheet; ports join the sheet entries of the symbol above them.
    /// Power ports stay global.
    Hierarchical,
    /// Net labels stay on their sheet and only ports join by name, across every sheet. Power
    /// ports stay global.
    Flat,
    /// As Hierarchical, but power ports stay on their sheet too; only ports and entries carry a
    /// net between sheets.
    StrictHierarchical,
}

impl NetScope {
    pub fn parse(s: &str) -> Option<NetScope> {
        match s.trim().to_ascii_lowercase().replace([' ', '_', '-'], "").as_str() {
            "automatic" | "auto" => Some(NetScope::Automatic),
            "global" => Some(NetScope::Global),
            "flat" => Some(NetScope::Flat),
            "hierarchical" => Some(NetScope::Hierarchical),
            "stricthierarchical" => Some(NetScope::StrictHierarchical),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            NetScope::Automatic => "Automatic",
            NetScope::Global => "Global",
            NetScope::Hierarchical => "Hierarchical",
            NetScope::Flat => "Flat",
            NetScope::StrictHierarchical => "Strict Hierarchical",
        }
    }
}

/// The scope stored in the project (Automatic when unset or unreadable).
pub fn net_scope(project: &Project) -> NetScope {
    coppercraft_model::param(&project.params, SCOPE_PARAM).and_then(NetScope::parse).unwrap_or_default()
}

/// The most nets of a bus that are listed. A wider range is a slip or a hostile file:
/// `D[0..999999999]` would fill the memory.
pub const MAX_BUS: u64 = 4096;

fn bus_range(name: &str) -> Option<(&str, i64, i64, &str)> {
    let (prefix, rest) = name.split_once('[')?;
    let (range, suffix) = rest.split_once(']')?;
    let (first, last) = range.split_once("..")?;
    Some((prefix, first.trim().parse().ok()?, last.trim().parse().ok()?, suffix))
}

/// `D[0..7]` -> D0..D7 (and `D[7..0]` -> D7..D0); a name without a range, or with one
/// wider than [`MAX_BUS`], is itself.
pub fn expand(name: &str) -> Vec<String> {
    let Some((prefix, first, last, suffix)) = bus_range(name).filter(|r| r.1.abs_diff(r.2) < MAX_BUS) else { return vec![name.to_string()] };
    let indices: Vec<_> = if first <= last { (first..=last).collect() } else { (last..=first).rev().collect() };
    indices.into_iter().map(|index| format!("{prefix}{index}{suffix}")).collect()
}

pub(crate) fn on(p: Point, a: Point, b: Point) -> bool {
    distance_to_segment(p, a, b) < 1.0
}

pub use coppercraft_model::contact::{entry_point, port_ends};

/// The sheet a sheet symbol stands for (see [`coppercraft_model::frame::sheet_called`]).
pub fn child_sheet(project: &Project, ss: &SheetSymbol) -> Option<usize> {
    coppercraft_model::frame::sheet_called(project, &ss.file, channels::symbol_name(&ss.name))
}

fn group(uf: &mut Uf, global: &mut HashMap<(Strength, String), usize>, key: (Strength, String)) -> usize {
    *global.entry(key).or_insert_with(|| uf.add())
}

/// Resolve Automatic (see [`NetScope::Automatic`]). With no sheet symbols ports and labels both join
/// by name, where Altium would choose Flat, so existing designs keep their connectivity.
fn effective_scope(project: &Project) -> NetScope {
    let explicit = net_scope(project);
    if explicit != NetScope::Automatic {
        return explicit;
    }
    let any = |f: fn(&Kind) -> bool| project.sheets.iter().any(|s| s.items.iter().any(|i| f(&i.kind)));
    if any(|k| matches!(k, Kind::SheetSymbol(s) if !s.entries.is_empty())) {
        NetScope::Hierarchical
    } else if any(|k| matches!(k, Kind::SheetSymbol(_))) && any(|k| matches!(k, Kind::Port(_))) {
        NetScope::Flat
    } else {
        NetScope::Global
    }
}

/// Whether the sheets have ports and no sheet symbols, where Altium's Automatic is Flat and ours is
/// Global. Off-sheet connectors alone make it Global in Altium too.
pub fn ports_alone(project: &Project) -> bool {
    no_symbols_but(project, |k| matches!(k, Kind::Port(p) if p.io != coppercraft_model::sch::PortIo::OffSheet))
}

fn no_symbols_but(project: &Project, port: fn(&Kind) -> bool) -> bool {
    let compiled = compiled(project);
    let any = |f: fn(&Kind) -> bool| compiled.sheets.iter().any(|s| s.items.iter().any(|i| f(&i.kind)));
    compiled.sheets.len() > 1 && any(port) && !any(|k| matches!(k, Kind::SheetSymbol(_)))
}

/// The scope a project file for Altium says, so that Altium joins the sheets as we do. The export
/// writes off-sheet connectors as ports, so they count.
pub fn altium_scope(project: &Project) -> NetScope {
    match net_scope(project) {
        NetScope::Automatic if no_symbols_but(project, |k| matches!(k, Kind::Port(_))) => NetScope::Global,
        scope => scope,
    }
}

/// Whether net labels stay on their sheet.
pub fn hierarchical(project: &Project) -> bool {
    effective_scope(project) != NetScope::Global
}

/// The project as the compiler sees it: objects wholly inside a compile mask left out, and the
/// sheets that are not under the top sheet (see [`top`]).
pub fn compiled(project: &Project) -> std::borrow::Cow<'_, Project> {
    top::only(masked(project))
}

/// The project without what its compile masks cover.
fn masked(project: &Project) -> std::borrow::Cow<'_, Project> {
    if !project.sheets.iter().any(|s| s.items.iter().any(|i| matches!(i.kind, Kind::CompileMask { .. }))) {
        return std::borrow::Cow::Borrowed(project);
    }
    let mut p = project.clone();
    for sheet in &mut p.sheets {
        let masked = coppercraft_model::sch::masked(sheet);
        sheet.items.retain(|i| !masked.contains(&i.id));
    }
    std::borrow::Cow::Owned(p)
}

pub fn netlist(project: &Project) -> Netlist {
    netlist_of(&channels::expand(project))
}

/// The netlist of an expanded design, with sheet indexes into `design.project`.
pub fn netlist_of(design: &channels::Design) -> Netlist {
    let project = &*design.project;
    let mut psets: Vec<(usize, Vec<coppercraft_model::Param>)> = vec![];
    let mut pset_items: Vec<(usize, coppercraft_model::Id, usize)> = vec![];
    // Parameter sets whose tip sits on a blanket edge belong to the blanket, not to a net.
    let mut on_blanket: HashSet<usize> = HashSet::new();
    let mut bus_sets: BTreeMap<usize, BTreeSet<(Strength, String)>> = BTreeMap::new(); // the nets of the bus each is on
    let scope = effective_scope(project);
    let local_labels = scope != NetScope::Global;
    let global_ports = matches!(scope, NetScope::Flat | NetScope::Global);
    let power_key = |si: usize, name: &str| {
        if scope == NetScope::StrictHierarchical { format!("{si}/{}", fold(name)) } else { fold(name) }
    };
    let hz = harness::analyse_scoped(project, local_labels, global_ports);
    let mut harness_nodes: Vec<(usize, usize, String, usize)> = vec![]; // (sheet, item, entry, node)
    let mut harness_ends: HashMap<usize, harness_bus::End> = HashMap::new(); // by the entry's node, with what is drawn on it
    let mut signals: HashMap<(usize, &str), &str> = HashMap::new(); // the signal each `HARNESS.SIGNAL` label on a sheet names
    let label_key = |si: usize, text: &str| if local_labels { format!("{si}/{}", fold(text)) } else { fold(text) };
    let mut naming = naming::Naming::new(project);
    let mut uf = Uf(vec![]);
    let mut pins: Vec<(usize, PinRef)> = vec![];
    let mut names: Vec<(usize, Strength, String, usize)> = vec![];
    let mut global: HashMap<(Strength, String), usize> = HashMap::new();
    let mut warnings: Vec<String> = design.issues.iter().map(|i| i.message.clone()).collect();
    // `Repeat(SIG)` entries: (sheet, child, port, node of what the entry is wired to, channel).
    let mut fans: Vec<(usize, usize, String, Option<String>, channels::Repeat)> = vec![];
    // (sheet, name, node, touches a bus) for ports; entries carry the symbol's child sheet.
    let mut ports: Vec<(usize, String, usize, bool)> = vec![];
    let mut entries: Vec<(usize, usize, String, usize, bool)> = vec![]; // (sheet, child, name, node, on bus)
    let mut symbol_notes: Vec<(usize, String, Option<usize>)> = vec![];
    let mut places = BTreeMap::new();
    let mut loose_labels = std::collections::BTreeSet::new();
    let mut item_nodes: Vec<(usize, coppercraft_model::Id, usize)> = vec![];
    let mut port_nodes = Vec::new();
    let mut entry_nodes = Vec::new();
    let (mut touches, mut corner_on_side, mut wire_nodes) = (vec![], vec![], HashSet::new());

    // With global net labels a power port's name counts from any sheet, otherwise from its own.
    let every_power: HashSet<String> = if local_labels { HashSet::new() } else {
        project.sheets.iter().flat_map(|s| s.items.iter()).filter_map(|i| if let Kind::PowerPort(p) = &i.kind { Some(fold(&p.net)) } else { None }).collect()
    };

    // A member of the bus on a port or sheet entry, by its node and the place in its range.
    let member = |node: usize, i: usize| (Strength::Entry, format!("{node}/{i}"));
    let (by_place, mut altium_differs) = (project.sheets_from_altium(), BTreeSet::new());
    let mut matched: HashSet<usize> = HashSet::new(); // the ports and entries whose bus says their nets

    for (si, sheet) in project.sheets.iter().enumerate() {
        let own_names = names.len();
        // Every connectable thing on this sheet: (node, kind of contact).
        let mut wires: Vec<(usize, &[Point])> = vec![];
        let mut label_nodes: HashMap<usize, coppercraft_model::Id> = HashMap::new();
        // Pin ends, labels, ports, power ports; true for the labels and directives, which only note.
        let mut points: Vec<(usize, Point, bool)> = vec![];
        let mut junctions = vec![];
        let mut buses: Vec<(usize, &[Point])> = vec![];
        let mut sheet_ports: Vec<(usize, String, Vec<Point>)> = vec![];
        let mut sheet_entries: Vec<(usize, usize, String, Vec<Point>)> = vec![];
        for (ii, item) in sheet.items.iter().enumerate() {
            match &item.kind {
                Kind::HarnessConnector(c) => {
                    for e in &c.entries {
                        let n = uf.add();
                        points.push((n, harness::entry_point(c, e), false));
                        harness_nodes.push((si, ii, e.name.clone(), n));
                    }
                }
                Kind::Wire { points: pts, .. } => {
                    let n = uf.add();
                    item_nodes.push((si, item.id, n));
                    wires.push((n, pts));
                }
                Kind::Bus { points: pts, .. } => {
                    buses.push((uf.add(), pts));
                }
                Kind::Junction { at } => junctions.push(*at),
                Kind::Component(c) => {
                    for pin in &c.symbol.pins {
                        if pin.part != 0 && pin.part != c.part {
                            continue;
                        }
                        let n = uf.add();
                        let at = c.placement.apply(pin.hot());
                        // A hidden pin with no net to join is not connected to anything.
                        if pin.hidden && pin.power_net().is_none() {
                            pins.push((n, PinRef { designator: c.designator.clone(), pin: pin.number.clone() }));
                            continue;
                        }
                        if let Some(net) = pin.power_net() {
                            // Hidden power pins join their Connect To net, or the net named
                            // after them, as in Altium.
                            let key = if scope == NetScope::StrictHierarchical { (Strength::Power, format!("/{}", fold(net))) } else { (Strength::Power, fold(net)) };
                            let g = group(&mut uf, &mut global, key);
                            uf.join(n, g);
                            names.push((n, Strength::Power, net.to_string(), si));
                        }
                        pins.push((n, PinRef { designator: c.designator.clone(), pin: pin.number.clone() }));
                        points.push((n, at, false));
                    }
                }
                Kind::NetLabel(l) => {
                    let n = uf.add();
                    item_nodes.push((si, item.id, n));
                    names.push((n, Strength::Label, l.text.clone(), si));
                    if let Some(signal) = hz.signal_of.get(&(si, ii)) {
                        harness_nodes.push((si, ii, signal.clone(), n));
                        signals.insert((si, &l.text), signal);
                    }
                    let g = group(&mut uf, &mut global, (Strength::Label, label_key(si, &l.text)));
                    uf.join(n, g);
                    points.push((n, l.at, true));
                    label_nodes.insert(n, item.id);
                }
                Kind::PowerPort(p) => {
                    let n = uf.add();
                    item_nodes.push((si, item.id, n));
                    names.push((n, Strength::Power, p.net.clone(), si));
                    let g = group(&mut uf, &mut global, (Strength::Power, power_key(si, &p.net)));
                    uf.join(n, g);
                    points.push((n, p.at, false));
                }
                Kind::Port(p) => {
                    let n = uf.add();
                    port_nodes.push((si, item.id, n));
                    names.push((n, Strength::Port, p.name.clone(), si));
                    if global_ports || p.io == coppercraft_model::sch::PortIo::OffSheet {
                        let g = group(&mut uf, &mut global, (Strength::Port, fold(&p.name)));
                        uf.join(n, g);
                        for i in 0..if bus_range(&p.name).is_some() { expand(&p.name).len() } else { 0 } {
                            let shared = group(&mut uf, &mut global, (Strength::Port, format!("{}/{i}", fold(&p.name))));
                            let own = group(&mut uf, &mut global, member(n, i));
                            uf.join(own, shared);
                        }
                    }
                    let ends = port_ends(p);
                    points.extend(ends.iter().map(|e| (n, *e, false)));
                    sheet_ports.push((n, p.name.clone(), ends.to_vec()));
                }
                Kind::SheetSymbol(ss) => {
                    let child = child_sheet(project, ss).filter(|&c| c != si);
                    symbol_notes.push((si, ss.name.clone(), child));
                    let repeat = design.repeats.get(&(si, ii)).copied();
                    for (k, e) in ss.entries.iter().enumerate() {
                        if let (Some(r), Some(c), Some(port)) = (repeat, child, channels::repeat_port(&e.name)) {
                            fans.push((si, c, port.to_string(), fan_bus(sheet, entry_point(ss, e), port), r));
                            continue;
                        }
                        let n = uf.add();
                        names.push((n, Strength::Entry, e.name.clone(), si));
                        entry_nodes.push(((si, item.id, k), n));
                        let at = entry_point(ss, e);
                        points.push((n, at, false));
                        if let Some(c) = child {
                            sheet_entries.push((n, c, e.name.clone(), vec![at]));
                        }
                    }
                }
                Kind::ParameterSet(p) => {
                    let n = uf.add();
                    points.push((n, p.at, true));
                    psets.push((n, p.params.clone()));
                    pset_items.push((si, item.id, n));
                    if directives::sets_a_blanket(sheet, p.at) {
                        on_blanket.insert(n);
                    }
                }
                _ => {}
            }
        }
        // A net label and a power port of the same name are one net, as in Altium: on one sheet,
        // or on any sheets when net labels are global.
        let own_power: HashSet<String> = sheet.items.iter().filter_map(|i| if let Kind::PowerPort(p) = &i.kind { Some(fold(&p.net)) } else { None }).collect();
        let powers = if local_labels { &own_power } else { &every_power };
        for i in &sheet.items {
            if let Kind::NetLabel(l) = &i.kind
                && powers.contains(&fold(&l.text))
            {
                let a = group(&mut uf, &mut global, (Strength::Label, label_key(si, &l.text)));
                let b = group(&mut uf, &mut global, (Strength::Power, power_key(si, &l.text)));
                uf.join(a, b);
            }
        }
        // Wire ends, pins, labels and ports onto what they touch, corners onto corners, and
        // junctions on crossings.
        let ends = |lines: &[(usize, &[Point])]| -> Vec<(usize, Point)> { lines.iter().flat_map(|(n, l)| [l.first(), l.last()].into_iter().flatten().map(|p| (*n, *p))).collect() };
        let contacts = Contacts::new(sheet, wires.iter().copied(), &points);
        let mut join = |a: usize, b: usize, at: Point| {
            uf.join(a, b);
            touches.push(ties::Touch { sheet: si, at, a, b });
        };
        for (n, e) in ends(&wires) {
            contacts.touching(n, e, true).into_iter().for_each(|(m, at)| join(n, m, at));
        }
        // What is not a net label or a directive, or meets something that is not: it names a net.
        let mut names_net: HashMap<Point, bool> = HashMap::new();
        for &(_, p, note) in &points {
            *names_net.entry(p).or_default() |= !note;
        }
        let mut named = vec![];
        let is_wire: HashSet<usize> = wires.iter().map(|w| w.0).collect();
        for &(n, p, note) in &points {
            for (m, at) in contacts.touching(n, p, false) {
                join(n, m, at);
                if is_wire.contains(&m) || names_net[&at] {
                    named.push(p);
                } else if !note {
                    named.push(at);
                }
            }
        }
        names_net.extend(named.into_iter().map(|p| (p, true)));
        for &j in &junctions {
            let hit: Vec<usize> = contacts.wires.through(j).collect();
            hit.windows(2).for_each(|w| join(w[0], w[1], j));
        }
        for (n, at, m, part) in contacts.wires.corners() {
            if part == Part::Side { corner_on_side.push((si, at, n, m)) } else { join(n, m, at) }
        }
        wire_nodes.extend(is_wire);
        // Buses join the same way, apart from wires.
        let buses_at = Lines::new(buses.iter().copied());
        for (n, e) in ends(&buses) {
            buses_at.joined(e, Some(n)).into_iter().for_each(|m| uf.join(n, m));
        }
        // Harness entries: whether each is on a bus, and what that is called.
        for (_, ii, entry, n) in harness_nodes.iter().filter(|h| h.0 == si) {
            let Some(&(_, at, false)) = points.iter().find(|p| p.0 == *n) else { continue };
            let here = buses_at.joined(at, None).first().map(|b| uf.find(*b));
            let drawn = match here {
                Some(bus) => {
                    let mut on = |n: usize| points.iter().any(|p| p.0 == n && buses_at.joined(p.1, None).first().is_some_and(|b| uf.find(*b) == bus));
                    let ranges = names.iter().filter(|x| x.3 == si && bus_range(&x.2).is_some());
                    harness_bus::Drawn::Bus(ranges.filter(|x| on(x.0)).map(|x| x.2.clone()).collect())
                }
                None if contacts.touching(*n, at, false).is_empty() => continue,
                None => harness_bus::Drawn::Wire,
            };
            harness_ends.insert(*n, harness_bus::End { sheet: si, connector: sheet.items[*ii].id, at, entry: entry.clone(), drawn });
        }
        // Directives on a bus: every range name on the same bus says which nets it holds.
        let bus_at = |p: Point| buses_at.joined(p, None).first().copied();
        let sets: Vec<(usize, usize)> = points.iter().filter(|(n, _, note)| *note && !label_nodes.contains_key(n) && !on_blanket.contains(n)).filter_map(|&(n, p, _)| Some((n, uf.find(bus_at(p)?)))).collect();
        bus_sets.extend(sets.iter().map(|s| (s.0, BTreeSet::new())));
        for (n, strength, name, _) in names.iter().filter(|x| !sets.is_empty() && x.3 == si && bus_range(&x.2).is_some()) {
            let on: Vec<usize> = points.iter().filter(|p| p.0 == *n).filter_map(|p| bus_at(p.1)).map(|b| uf.find(b)).collect();
            for (set, _) in sets.iter().filter(|s| on.contains(&s.1)) {
                bus_sets.entry(*set).or_default().extend(expand(name).iter().enumerate().map(|(i, m)| if *strength == Strength::Label { (Strength::Label, label_key(si, m)) } else { member(*n, i) }));
            }
        }
        for (n, _, name, _) in names.iter().filter(|x| naming.numbers && x.3 == si && bus_range(&x.2).is_some()) {
            if points.iter().any(|p| p.0 == *n && bus_at(p.1).is_some()) {
                naming.whole.extend(expand(name).iter().map(|m| (si, fold(m))));
            }
        }
        let harnessed = harness_nodes.iter().filter(|h| h.0 == si).map(|h| h.3).collect();
        let opens = sheet_entries.iter().map(|e| (e.0, project.sheets[e.1].name.as_str())).collect();
        let bus_ends::Joined { joins: joined, notes, differs } = bus_ends::on_sheet(sheet, by_place, &opens, &names[own_names..], &points, [&buses_at, &contacts.wires], &harnessed, &mut uf);
        altium_differs.extend(differs);
        matched.extend(joined.iter().map(|j| j.0.0).chain(notes.iter().map(|n| n.node)));
        for ((n, i), to) in joined {
            let a = group(&mut uf, &mut global, member(n, i));
            let b = group(&mut uf, &mut global, match to {
                bus_ends::To::Label(m) => (Strength::Label, label_key(si, &m)),
                bus_ends::To::Member(n, i) => member(n, i),
            });
            uf.join(a, b);
        }
        let end_items: HashMap<usize, coppercraft_model::Id> = if notes.is_empty() { HashMap::new() } else { port_nodes.iter().map(|p| (p.2, p.1)).chain(entry_nodes.iter().map(|e| (e.1, e.0.1))).collect() };
        for n in notes {
            places.insert(n.message.clone(), Place { sheet: si, at: n.at, items: end_items.get(&n.node).copied().into_iter().collect(), names: Default::default() });
            warnings.push(n.message);
        }
        // A label on bare sheet, or only on another label or a parameter set, names nothing here.
        for &(n, p, _) in &points {
            if let Some(&id) = label_nodes.get(&n) && !names_net[&p] && !buses_at.near(p, None) {
                loose_labels.insert((si, id));
            }
        }
        let on_bus = |pts: &[Point]| pts.iter().any(|p| buses_at.near(*p, None));
        for (n, name, pts) in sheet_ports {
            ports.push((si, name, n, on_bus(&pts)));
        }
        for (n, c, name, pts) in sheet_entries {
            entries.push((si, c, name, n, on_bus(&pts)));
        }
    }

    // Flat bus ports carry matching member nets across sheets even though their labels are local,
    // where no bus on the port says which nets it has.
    if scope == NetScope::Flat {
        let mut bus_members = HashMap::new();
        for (sheet, name, ..) in ports.iter().filter(|p| !matched.contains(&p.2)) {
            let name = fold(name);
            let Some((prefix, first, last, suffix)) = bus_range(&name) else { continue };
            let range = first.min(last)..=first.max(last);
            for item in &project.sheets[*sheet].items {
                let Kind::NetLabel(label) = &item.kind else { continue };
                let text = fold(&label.text);
                let Some(digits) = text.strip_prefix(prefix).and_then(|text| text.strip_suffix(suffix)) else { continue };
                let Ok(index) = digits.parse::<i64>() else { continue };
                if range.contains(&index) && digits == index.to_string() {
                    let local = group(&mut uf, &mut global, (Strength::Label, label_key(*sheet, &label.text)));
                    let shared = *bus_members.entry((name.clone(), index)).or_insert(local);
                    uf.join(local, shared);
                }
            }
        }
    }

    // Hierarchy: a sheet entry is the port of the same name on the sheet below it. The members
    // of a bus entry join those of the port, each with the nets of the bus drawn on it ([`bus_ends`]).
    for (si, name, child) in &symbol_notes {
        if child.is_none() {
            warnings.push(format!("sheet symbol {name} on {}: no sheet to open (check its file name)", project.sheets[*si].name));
        }
    }
    for (si, child, name, node, on_bus) in &entries {
        let mut found = false;
        for (psi, pname, pnode, port_on_bus) in &ports {
            if psi != child || !same(pname, name) {
                continue;
            }
            found = true;
            uf.join(*node, *pnode);
            if bus_range(name).is_some() {
                if !(*on_bus && *port_on_bus) {
                    warnings.push(format!("bus {name} between {} and {} is not drawn on a bus at both ends, so its nets are not joined there", project.sheets[*si].name, project.sheets[*child].name));
                }
                for i in 0..expand(name).len() {
                    let [a, b] = [*node, *pnode].map(|n| group(&mut uf, &mut global, member(n, i)));
                    uf.join(a, b);
                }
            }
        }
        if !found {
            warnings.push(format!("sheet entry {name} on {} has no port {name} on sheet {}", project.sheets[*si].name, project.sheets[*child].name));
        }
    }

    // A Repeat entry gives each channel's port the matching member of the bus it is wired to.
    for (si, child, name, bus, ch) in &fans {
        let (parent, below) = (&project.sheets[*si].name, &project.sheets[*child].name);
        let mut on_port = ports.iter().filter(|p| p.0 == *child && same(&p.1, name)).map(|p| p.2).peekable();
        if on_port.peek().is_none() {
            warnings.push(format!("sheet entry Repeat({name}) on {parent} has no port {name} on sheet {below}"));
        }
        let Some(bus) = bus else {
            warnings.push(format!("sheet entry Repeat({name}) on {parent} is not wired to a bus with a range, so its channels are not joined to {parent}; end its wire on a bus labelled {name}[{}..{}]", ch.first, ch.last));
            continue;
        };
        let (_, a, b, _) = bus_range(bus).unwrap_or_default();
        if a.abs_diff(b) < ch.last.abs_diff(ch.first) {
            warnings.push(format!("bus {bus} on {parent} has {} nets but Repeat({name}) needs {}, one for each channel", a.abs_diff(b).saturating_add(1), ch.last - ch.first + 1));
        }
        let Some(member) = fan_member(bus, ch) else { continue };
        let net = group(&mut uf, &mut global, (Strength::Label, label_key(*si, &member)));
        on_port.for_each(|n| uf.join(n, net));
    }

    // Harnesses: an entry joins the same-named entry on every connector of its signal harness.
    let mut shared: HashMap<(usize, String), (usize, &str)> = HashMap::new();
    let mut noted: Vec<(String, NetIssue, usize)> = vec![]; // what is said of the net a node is on
    let mut carried: BTreeMap<(usize, String), Vec<harness_bus::End>> = BTreeMap::new();
    for (si, ii, name, n) in &harness_nodes {
        if let Some(&g) = hz.group_of.get(&(*si, *ii)) {
            if let Some(end) = harness_ends.remove(n) {
                carried.entry((g, fold(name))).or_default().push(end);
            }
            match shared.get(&(g, fold(name))) {
                Some(&(m, first)) => {
                    uf.join(*n, m);
                    let said = spelling::said(first, &[name]);
                    if first != name && !warnings.contains(&said) {
                        noted.push((said.clone(), NetIssue::Spelling, m));
                        warnings.push(said);
                    }
                }
                None => {
                    shared.insert((g, fold(name)), (*n, name));
                }
            }
        }
    }

    for ends in carried.values() {
        let (joined, notes) = harness_bus::join(project, ends);
        for [(sa, a), (sb, b)] in joined {
            for (a, b) in expand(a).iter().zip(&expand(b)) {
                let [a, b] = [(sa, a), (sb, b)].map(|(si, m)| group(&mut uf, &mut global, (Strength::Label, label_key(si, m))));
                uf.join(a, b);
            }
        }
        for n in notes {
            places.insert(n.message.clone(), Place { sheet: n.sheet, at: n.at, items: vec![n.connector], names: Default::default() });
            warnings.push(n.message);
        }
    }

    if naming.numbers {
        let out: HashSet<(usize, usize)> = harness_nodes.iter().filter(|(si, ii, ..)| hz.group_of.get(&(*si, *ii)).is_some_and(|g| hz.leaving.contains(&(*si, *g)))).map(|h| (h.0, uf.find(h.3))).collect();
        naming.whole.extend(names.iter().filter(|x| out.contains(&(x.3, uf.find(x.0)))).map(|x| (x.3, fold(&x.2))));
    }

    let suffix_of = |si: usize| design.instances.get(si).map_or("", |i| i.suffix.as_str());
    // Group pins and names by root.
    type Group<'a> = (BTreeSet<PinRef>, Vec<(Strength, &'a str, usize)>);
    let mut groups: BTreeMap<usize, Group<'_>> = BTreeMap::new();
    let mut ties = None;
    for (n, p) in pins {
        let r = uf.find(n);
        groups.entry(r).or_default().0.insert(p);
    }
    let mut nodes: HashMap<usize, Vec<(usize, &str)>> = HashMap::new(); // the names on each root
    for (n, s, name, si) in &names {
        let r = uf.find(*n);
        nodes.entry(r).or_default().push((*n, name));
        groups.entry(r).or_default().1.push((*s, name, *si));
    }
    // (name, sheet the name came from, pins)
    let mut nets: Vec<(String, usize, Vec<PinRef>, usize)> = vec![];
    let mut about = HashMap::new();
    for (root, (pins, mut nm)) in groups {
        if pins.is_empty() {
            continue;
        }
        harness::drop_addresses(&mut nm, &signals);
        naming.sort(&mut nm);
        let number = nm.first().and_then(|best| naming.number(project, best, &nm));
        // A name local to one channel carries the channel; one that channels share does not.
        let suffix = nm.iter().take_while(|x| (x.0, x.1) == (nm[0].0, nm[0].1)).map(|x| suffix_of(x.2).to_string()).reduce(|a, b| channels::common(&a, &b)).unwrap_or_default();
        nm.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);
        let (name, sheet) = match nm.first() {
            Some(&(_, n, si)) => {
                // Two different names from labels, power ports or ports are a conflict; a repeated
                // sheet's port has to join nets of other names.
                let others: BTreeMap<String, &str> = nm.iter().rev().filter(|x| x.0 > Strength::Entry && !same(x.1, n) && (x.0 != Strength::Port || suffix_of(x.2).is_empty())).map(|x| (fold(x.1), x.1)).collect();
                let mut unplaced = vec![];
                for other in others.into_values() {
                    let of = |name: &str| nodes[&root].iter().filter(|x| same(x.1, name)).map(|x| x.0).collect::<Vec<_>>();
                    let Some((t, wire)) = ties.get_or_insert_with(|| ties::Ties::new(&touches, &wire_nodes)).between(&of(n), &of(other)) else {
                        unplaced.push(other);
                        continue;
                    };
                    let [one, two] = [n, other].map(|x| if x.is_empty() { "a blank name" } else { x });
                    let what = if wire { format!("Wire joins {one} and {two}") } else { format!("{one} and {two} touch") };
                    let said = format!("{what} at {} on {}", at_mm(t.at), project.sheets[t.sheet].name);
                    let items = [t.a, t.b].into_iter().filter_map(|x| Some(item_nodes.iter().chain(&port_nodes).find(|i| i.2 == x)?.1)).collect();
                    places.insert(said.clone(), Place { sheet: t.sheet, at: t.at, items, names: [n, other].map(str::to_string) });
                    noted.push((said.clone(), NetIssue::Names, root));
                    warnings.push(said);
                }
                if !unplaced.is_empty() {
                    warnings.push(format!("net {n} also named {}", unplaced.join(", ")));
                }
                for said in spelling::mixed(&nm) {
                    noted.push((said.clone(), NetIssue::Spelling, root));
                    warnings.push(said);
                }
                // A channel's own name already keeps its nets apart, so it takes no number too.
                (number.filter(|_| suffix.is_empty()).map_or_else(|| channels::net_name(n, &suffix), |number| naming::numbered(n, number)), si)
            }
            None if pins.len() < 2 => continue,
            None => {
                let first = pins.iter().next().unwrap();
                (format!("Net{}_{}", first.designator, first.pin), 0)
            }
        };
        nets.push((name, sheet, pins.into_iter().collect(), root));
    }
    // Sheet-local names can repeat on different sheets (hierarchical scope); the later ones
    // get the sheet name in front so every net name is unique.
    nets.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut out = vec![];
    let mut root_name: HashMap<usize, String> = HashMap::new();
    for (name, sheet, pins, root) in nets {
        let mut unique = name.clone();
        if seen.contains(&fold(&unique)) {
            let sheet_name = project.sheets.get(sheet).map(|s| s.name.replace(' ', "_")).unwrap_or_default();
            unique = format!("{sheet_name}_{name}");
            let mut k = 2;
            while seen.contains(&fold(&unique)) {
                unique = format!("{sheet_name}_{name}_{k}");
                k += 1;
            }
            // Sheet-local names repeat normally; with global names it means two nets that look like one.
            if !local_labels {
                warnings.push(format!("two separate nets are named {name}: the one on sheet {} is called {unique}. If they are one net, name both the same way (net label, power port or port); if not, rename one", project.sheets.get(sheet).map_or("", |s| s.name.as_str())));
                about.insert(warnings[warnings.len() - 1].clone(), (NetIssue::Duplicate, unique.clone()));
            }
        }
        seen.insert(fold(&unique));
        root_name.insert(root, unique.clone());
        out.push(Net { name: unique, pins });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    // One pin number is one piece of metal: a pin shared by every unit of a part can only be on one
    // net. Parts not numbered yet (`U?`) are different parts.
    let mut on: BTreeMap<&PinRef, BTreeSet<&str>> = BTreeMap::new();
    for net in &out {
        for pin in &net.pins {
            on.entry(pin).or_default().insert(&net.name);
        }
    }
    for (pin, nets) in on.into_iter().filter(|(p, n)| n.len() > 1 && !p.designator.ends_with('?')) {
        let first = nets.first().unwrap_or(&"").to_string();
        let (d, p) = (&pin.designator, &pin.pin);
        warnings.push(format!("pin {d}.{p} is on {} nets, {}, but it is one pin and the board gives it only one of them; wire it the same on every unit of {d} (if two different parts are both called {d}, rename one)", nets.len(), nets.into_iter().collect::<Vec<_>>().join(" and ")));
        about.insert(warnings[warnings.len() - 1].clone(), (NetIssue::SplitPin, first));
    }
    about.extend(noted.into_iter().filter_map(|(w, issue, n)| Some((w, (issue, root_name.get(&uf.find(n))?.clone())))));
    let entries = entry_nodes.into_iter().map(|(key, n)| {
        let root = uf.find(n);
        (key, (root, root_name.get(&root).cloned()))
    }).collect();
    let wire_ids: HashMap<usize, coppercraft_model::Id> = if corner_on_side.is_empty() { HashMap::new() } else { item_nodes.iter().map(|i| (i.2, i.1)).collect() };
    let mut unsure: Vec<Unsure> = corner_on_side.into_iter().filter(|c| uf.find(c.2) != uf.find(c.3)).map(|(sheet, at, a, b)| Unsure { sheet, at, corner: wire_ids[&a], side: wire_ids[&b] }).collect();
    unsure.dedup();
    let port_groups = port_nodes.iter().map(|&(si, id, n)| ((si, id), uf.find(n))).collect();
    let items = item_nodes.into_iter().chain(port_nodes).filter_map(|(si, id, n)| Some(((si, id), root_name.get(&uf.find(n))?.clone()))).collect();
    let mut params: BTreeMap<String, Vec<coppercraft_model::Param>> = BTreeMap::new();
    let mut bus_nets: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    for (n, labels) in bus_sets {
        if !root_name.contains_key(&uf.find(n)) {
            let nets: BTreeSet<String> = labels.into_iter().filter_map(|l| root_name.get(&uf.find(*global.get(&l)?)).cloned()).collect();
            bus_nets.insert(n, nets.into_iter().collect());
        }
    }
    // A net's own directives come before those of its bus, so they win.
    psets.sort_by_key(|(n, _)| bus_nets.contains_key(n));
    for (n, ps) in psets {
        match root_name.get(&uf.find(n)) {
            Some(name) => params.entry(name.clone()).or_default().extend(ps),
            None if on_blanket.contains(&n) => {}
            None if bus_nets.get(&n).is_some_and(|b| !b.is_empty()) => {
                // A pair by name is two nets, so only `DifferentialPair=True` (by the _P and _N of each net) fits a bus.
                let named = !coppercraft_model::param(&ps, "DifferentialPair").unwrap_or("True").eq_ignore_ascii_case("true");
                let ps: Vec<_> = ps.into_iter().filter(|p| !named || !["DifferentialPair", "Polarity"].iter().any(|x| p.name.eq_ignore_ascii_case(x))).collect();
                bus_nets[&n].iter().for_each(|net| params.entry(net.clone()).or_default().extend(ps.iter().cloned()));
            }
            None => warnings.push(format!("a parameter set ({}) touches no net; put its tip on a wire", ps.iter().map(|p| format!("{}={}", p.name, p.value)).collect::<Vec<_>>().join(", "))),
        }
    }
    let bus_directives = pset_items.iter().filter_map(|(si, id, n)| Some(((*si, *id), bus_nets.get(n)?.clone()))).collect();
    let directives = pset_items.into_iter().filter_map(|(si, id, n)| Some(((si, id), root_name.get(&uf.find(n))?.clone()))).collect();
    if project.sheets.len() > design.instances.iter().map(|i| i.sheet + 1).max().unwrap_or(0) {
        // Each channel says the same of its own copy of the sheet.
        let mut said = HashSet::new();
        warnings.retain(|w| said.insert(w.clone()));
    }
    // A drawn sheet's own index holds its first channel.
    let mut first_channel = BTreeMap::new();
    for (k, _) in design.instances.iter().enumerate().filter(|(k, i)| *k == i.sheet && !i.suffix.is_empty()) {
        for item in &project.sheets[k].items {
            if let Kind::Component(c) = &item.kind && let Some(d) = design.drawn.get(&c.designator) {
                first_channel.insert(d.clone(), c.designator.clone());
            }
        }
    }
    Netlist { nets: out, warnings, about, items, loose_labels, port_groups, entries, params, directives, bus_directives, drawn: design.instances.iter().map(|i| i.sheet).collect(), first_channel, drawn_names: design.drawn_names(), places, unsure, altium_differs }
}

/// A point as messages give it.
fn at_mm(p: Point) -> String {
    format!("({:.2}mm, {:.2}mm)", to_mm(p.x), to_mm(p.y))
}

/// The member of `bus` that channel `ch` of a Repeat takes. Channel 3 takes member 3; when the bus
/// counts differently (D[0..3] for channels 1 to 4), the third takes the third.
fn fan_member(bus: &str, ch: &channels::Repeat) -> Option<String> {
    let (prefix, a, b, suffix) = bus_range(bus)?;
    let within = |n: i64| (a.min(b)..=a.max(b)).contains(&n);
    let k = if within(ch.first) && within(ch.last) { ch.index.abs_diff(a) } else { ch.index.abs_diff(ch.first) };
    let index = if a <= b { a.checked_add_unsigned(k) } else { a.checked_sub_unsigned(k) };
    index.filter(|i| within(*i)).map(|i| format!("{prefix}{i}{suffix}"))
}

/// The net label that names what the `Repeat(port)` entry `e` of `ss` gives channel `ch` on the
/// symbol's own sheet: a member of the bus the entry is wired to. `None` for any other entry, and
/// for one that reaches no bus.
pub fn repeat_net(sheet: &coppercraft_model::sch::Sheet, ss: &SheetSymbol, e: &SheetEntry, ch: &channels::Repeat) -> Option<String> {
    let port = channels::repeat_port(&e.name)?;
    fan_member(&fan_bus(sheet, entry_point(ss, e), port)?, ch)
}

/// The range name of the bus a `Repeat(port)` entry at `at` reaches: on the bus itself, or through
/// a wire (and bus entry) that ends on it. Without a drawn way there, a bus named after the port.
fn fan_bus(sheet: &coppercraft_model::sch::Sheet, at: Point, port: &str) -> Option<String> {
    let touch = |p: Point, line: &[Point]| line.windows(2).any(|w| on(p, w[0], w[1]));
    let of = |bus: bool| {
        let mut out: Vec<Vec<Point>> = vec![];
        for i in &sheet.items {
            match &i.kind {
                Kind::Bus { points, .. } if bus => out.push(points.clone()),
                Kind::Wire { points, .. } if !bus => out.push(points.clone()),
                Kind::BusEntry { a, b } if !bus => out.push(vec![*a, *b]),
                _ => {}
            }
        }
        out
    };
    // Everything joined end to end with the lines already in `net`.
    let flood = |lines: &[Vec<Point>], mut net: Vec<bool>| {
        loop {
            let more: Vec<usize> = (0..lines.len()).filter(|&i| !net[i] && (0..lines.len()).any(|j| net[j] && meet(&lines[i], &lines[j]))).collect();
            if more.is_empty() { return net }
            more.into_iter().for_each(|i| net[i] = true);
        }
    };
    let (wires, buses) = (of(false), of(true));
    let mine = flood(&wires, wires.iter().map(|w| touch(at, w)).collect());
    let reached = |b: &Vec<Point>| touch(at, b) || wires.iter().zip(&mine).any(|(w, m)| *m && [w.first(), w.last()].into_iter().flatten().any(|p| touch(*p, b)));
    let mine = flood(&buses, buses.iter().map(reached).collect());
    let ranges: Vec<(&str, Point)> = sheet.items.iter().filter_map(|i| if let Kind::NetLabel(l) = &i.kind { bus_range(&l.text).map(|_| (l.text.as_str(), l.at)) } else { None }).collect();
    let on_mine = |p: Point| buses.iter().zip(&mine).any(|(b, m)| *m && touch(p, b));
    ranges.iter().find(|r| on_mine(r.1)).or_else(|| ranges.iter().find(|r| bus_range(r.0).is_some_and(|b| same(b.0, port) && b.3.is_empty()))).map(|r| r.0.to_string())
}

/// Whether an end of one line lies on the other.
fn meet(a: &[Point], b: &[Point]) -> bool {
    let ends = |x: &[Point], y: &[Point]| [x.first(), x.last()].into_iter().flatten().any(|p| y.windows(2).any(|w| on(*p, w[0], w[1])));
    ends(a, b) || ends(b, a)
}

#[cfg(test)]
mod bus_ends_tests;
#[cfg(test)]
mod contact_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use coppercraft_model::geom::{Placement, mil, pt};
    use coppercraft_model::sch::{self, PowerPort, PowerStyle};
    use coppercraft_model::{Id, Project};

    fn place(sheet: &mut sch::Sheet, id: &str, designator: &str, at: (f64, f64), rotation: f64) {
        let part = coppercraft_parts::Library::default().get(id).unwrap().clone();
        sheet.items.push(sch::Item {
            id: Id(sheet.items.len() as u64 + 1),
            origin: None,
            style: Default::default(),
            kind: Kind::Component(sch::Component {
                designator: designator.into(),
                part: 1,
                part_count: 1,
                placement: Placement { at: pt(mil(at.0), mil(at.1)), rotation, mirror: false },
                symbol: part.symbol,
                lib_ref: part.id,
                description: String::new(),
                params: vec![],
                footprints: vec![part.footprint.name],
                unique_id: String::new(),
                shown: None, attrs: Default::default(),
            }),
        }.into());
    }
    fn wire(sheet: &mut sch::Sheet, pts: &[(f64, f64)]) {
        let points = pts.iter().map(|p| pt(mil(p.0), mil(p.1))).collect();
        sheet.items.push(sch::Item { id: Id(sheet.items.len() as u64 + 1), origin: None, style: Default::default(), kind: Kind::Wire { points, style: Default::default() } }.into());
    }
    #[test]
    fn pin_nets_finds_what_net_of_does() {
        let pin = |d: &str, p: &str| PinRef { designator: d.into(), pin: p.into() };
        let net = |name: &str, pins: Vec<PinRef>| Net { name: name.into(), pins };
        // R2.1 is on two nets, and R1 is drawn once for its channels R1.1 and R1.2.
        let n = Netlist {
            nets: vec![net("A", vec![pin("R1.1", "1"), pin("R2", "1")]), net("B", vec![pin("R2", "1"), pin("R1.2", "1"), pin("R1.1", "2")])],
            first_channel: BTreeMap::from([("R1".into(), "R1.1".into())]),
            ..Default::default()
        };
        let all = PinNets::new(&n);
        for (d, p, want) in [("R2", "1", Some("A")), ("R1.2", "1", Some("B")), ("R1", "1", Some("A")), ("R1", "2", Some("B")), ("R1", "3", None), ("R3", "1", None)] {
            assert_eq!((all.get(d, p).map(|n| n.name.as_str()), n.net_of(d, p)), (want, want), "{d}.{p}");
        }
    }
    /// Altium's coordinates round to a few nanometres, up to 275 nm on LimeSDR-USB 1v4, so what
    /// meets on its sheet can be that far apart here. A real gap stays a gap.
    #[test]
    fn a_rounding_error_apart_still_connects_and_a_gap_does_not() {
        let nets = |off: i64| {
            let mut p = Project::new("t");
            let mut s = sch::Sheet { name: "a".into(), ..Default::default() };
            place(&mut s, "RES-0603", "R1", (1000.0, 1000.0), 0.0);
            place(&mut s, "RES-0603", "R2", (3000.0, 1000.0), 0.0);
            let end = |s: &sch::Sheet, i: usize, pin: usize| match &s.items[i].kind { Kind::Component(c) => c.placement.apply(c.symbol.pins[pin].hot()), _ => unreachable!() };
            let (a, b) = (end(&s, 0, 1), end(&s, 1, 0));
            let far = end(&s, 1, 1);
            wire(&mut s, &[(0.0, 0.0), (1.0, 0.0)]);
            let Kind::Wire { points, .. } = &mut s.items.last_mut().unwrap().kind else { unreachable!() };
            points.copy_from_slice(&[pt(a.x + off, a.y), pt(b.x, b.y - off)]);
            power(&mut s, "VCC", (0.0, 0.0));
            let Kind::PowerPort(port) = &mut s.items.last_mut().unwrap().kind else { unreachable!() };
            port.at = pt(far.x, far.y + off);
            p.sheets.push(s.into());
            let n = netlist(&p);
            let joined = |a: &str, b: &str| n.nets.iter().any(|n| [a, b].iter().all(|q| n.pins.iter().any(|r| format!("{}.{}", r.designator, r.pin) == *q)));
            let vcc = n.nets.iter().any(|n| n.name == "VCC" && n.pins.len() == 1);
            (joined("R1.2", "R2.1"), vcc)
        };
        for off in [0, 1, 3, 99, 275, -99, 2_540, 40_005] {
            assert_eq!(nets(off), (true, true), "{off} nm apart");
        }
        assert_eq!(nets(73_660), (false, false), "2.9 mil is a gap");
    }

    fn power(sheet: &mut sch::Sheet, net: &str, at: (f64, f64)) {
        sheet.items.push(sch::Item {
            id: Id(sheet.items.len() as u64 + 1),
            origin: None,
            style: Default::default(),
            kind: Kind::PowerPort(PowerPort { at: pt(mil(at.0), mil(at.1)), net: net.into(), style: PowerStyle::Bar, angle: 90.0, show_net: true, label: Default::default(), ..Default::default() }),
        }.into());
    }

    #[test]
    fn a_label_and_a_power_port_of_one_name_join_across_sheets_only_with_global_labels() {
        let sheet = |name: &str, designator: &str, mark: fn(&mut sch::Sheet)| {
            let mut s = sch::Sheet { name: name.into(), ..Default::default() };
            place(&mut s, "RES-0603", designator, (1500.0, 1000.0), 0.0); // (1300,1000) (1700,1000)
            wire(&mut s, &[(1100.0, 1000.0), (1300.0, 1000.0)]);
            mark(&mut s);
            s
        };
        let labelled = sheet("One", "R1", |s| label(s, "GND", (1200.0, 1000.0)));
        let powered = sheet("Two", "R2", |s| power(s, "GND", (1100.0, 1000.0)));
        for (scope, one_net) in [("Global", true), ("Hierarchical", false)] {
            for sheets in [[&labelled, &powered], [&powered, &labelled]] {
                let mut p = Project::new("t");
                p.params.push(coppercraft_model::Param { name: SCOPE_PARAM.into(), value: scope.into() });
                p.sheets = sheets.into_iter().map(|s| s.clone().into()).collect();
                let n = netlist(&p);
                assert_eq!(n.net_of("R1", "1") == n.net_of("R2", "1"), one_net, "{scope:?} {:?} {:?}", n.nets, n.warnings);
                assert!(!n.warnings.iter().any(|w| w.contains("separate nets")), "{:?}", n.warnings);
            }
        }
        // A port and a label of one name still make two nets: with global labels, say so.
        let ported = sheet("Two", "R2", |s| port(s, "GND", (1100.0, 1000.0)));
        let mut p = Project::new("t");
        p.params.push(coppercraft_model::Param { name: SCOPE_PARAM.into(), value: "Global".into() });
        p.sheets = vec![labelled.into(), ported.into()];
        let n = netlist(&p);
        assert_ne!(n.net_of("R1", "1"), n.net_of("R2", "1"));
        let w = n.warnings.iter().find(|w| w.contains("two separate nets are named GND")).unwrap_or_else(|| panic!("{:?}", n.warnings));
        assert!(w.contains("Two_GND") && w.contains("sheet Two"), "{w}");
    }

    /// J1 (header) feeds R1 and D1 in series: VCC -> R1 -> D1 -> GND.
    #[test]
    fn led_circuit() {
        let mut p = Project::new("t");
        let mut s = sch::Sheet::default();
        place(&mut s, "HDR-1x02-2.54", "J1", (1000.0, 1000.0), 0.0); // pin ends (900,1000), (900,900)
        place(&mut s, "RES-0603", "R1", (1500.0, 1200.0), 0.0); // (1300,1200) (1700,1200)
        place(&mut s, "LED-0603", "D1", (2100.0, 1200.0), 0.0); // A (1900,1200) K (2300,1200)
        power(&mut s, "VCC", (800.0, 1000.0));
        wire(&mut s, &[(900.0, 1000.0), (800.0, 1000.0)]);
        wire(&mut s, &[(800.0, 1000.0), (800.0, 1200.0), (1300.0, 1200.0)]);
        wire(&mut s, &[(1700.0, 1200.0), (1900.0, 1200.0)]);
        power(&mut s, "GND", (2300.0, 1200.0));
        power(&mut s, "GND", (900.0, 900.0));
        p.sheets.push(s.into());
        let n = netlist(&p);
        assert_eq!(n.net_of("J1", "1"), Some("VCC"));
        assert_eq!(n.net_of("R1", "1"), Some("VCC"));
        assert_eq!(n.net_of("J1", "2"), Some("GND"));
        assert_eq!(n.net_of("D1", "1"), Some("GND"));
        assert_eq!(n.net_of("R1", "2"), n.net_of("D1", "2"));
        assert_eq!(n.net_of("R1", "2"), Some("NetD1_2"));
        assert_eq!(n.nets.len(), 3, "{:#?}", n.nets);
        assert!(n.warnings.is_empty());
    }

    #[test]
    fn a_shared_pin_wired_differently_on_two_units_is_a_warning() {
        let mut p = Project::new("t");
        let mut s = sch::Sheet::default();
        // Two units of U1; the pin on the right belongs to both.
        for (unit, y) in [(1, 1000.0), (2, 2000.0)] {
            place(&mut s, "RES-0603", "U1", (1500.0, y), 0.0); // (1300,y) (1700,y)
            let item = s.items.last_mut().unwrap();
            let Kind::Component(c) = &mut item.kind else { unreachable!() };
            (c.part, c.part_count) = (unit, 2);
            let mut left = c.symbol.pins[0].clone();
            (left.part, left.number) = (2, "3".into());
            c.symbol.pins[0].part = 1;
            c.symbol.pins[1].part = 0;
            c.symbol.pins.push(left);
            wire(&mut s, &[(1700.0, y), (1800.0, y)]);
        }
        power(&mut s, "VCC", (1800.0, 1000.0));
        power(&mut s, "VCC", (1800.0, 2000.0));
        p.sheets.push(s.clone().into());
        assert_eq!(netlist(&p).warnings, Vec::<String>::new(), "the same net on both units is fine");
        let item = s.items.last_mut().unwrap();
        let Kind::PowerPort(port) = &mut item.kind else { unreachable!() };
        port.net = "GND".into();
        p.sheets = vec![s.into()];
        let w = netlist(&p).warnings;
        assert!(w.iter().any(|w| w.starts_with("pin U1.2 ") && w.contains("GND") && w.contains("VCC")), "{w:?}");
    }

    #[test]
    fn crossing_wires_need_a_junction() {
        let mut p = Project::new("t");
        let mut s = sch::Sheet::default();
        place(&mut s, "RES-0603", "R1", (0.0, 0.0), 90.0); // ends (0,-200) (0,200)
        place(&mut s, "RES-0603", "R2", (0.0, 600.0), 0.0); // ends (-200,600) (200,600)
        wire(&mut s, &[(0.0, 200.0), (0.0, 800.0)]);
        wire(&mut s, &[(-200.0, 600.0), (-200.0, 500.0), (200.0, 500.0), (200.0, 600.0)]); // crosses x=0 at 500
        p.sheets.push(s.clone().into());
        assert_ne!(netlist(&p).net_of("R1", "2"), netlist(&p).net_of("R2", "1"));
        s.items.push(sch::Item { id: Id(99), origin: None, style: Default::default(), kind: Kind::Junction { at: pt(0, mil(500.0)) } }.into());
        p.sheets[0] = s.into();
        let n = netlist(&p);
        assert_eq!(n.net_of("R1", "2"), n.net_of("R2", "1"));
        assert!(n.net_of("R1", "2").is_some());
    }

    /// Connections are found through a grid of wire segments: a wire much longer than a grid cell,
    /// a T into its middle, a label on its middle and wires at negative coordinates all still join.
    #[test]
    fn long_wires_join_along_their_whole_length() {
        let mut p = Project::new("t");
        let mut s = sch::Sheet::default();
        place(&mut s, "RES-0603", "R1", (0.0, 0.0), 0.0); // ends (-200,0) (200,0)
        place(&mut s, "RES-0603", "R2", (40000.0, 30000.0), 0.0); // ends (39800,30000) (40200,30000)
        place(&mut s, "RES-0603", "R3", (10000.0, 35200.0), 90.0); // ends (10000,35000) (10000,35400)
        place(&mut s, "RES-0603", "R4", (-5000.0, -5000.0), 0.0); // ends (-5200,-5000) (-4800,-5000)
        wire(&mut s, &[(200.0, 0.0), (200.0, 30000.0), (39800.0, 30000.0)]); // about a metre long
        wire(&mut s, &[(10000.0, 30000.0), (10000.0, 35000.0)]); // a T into the middle of it
        s.items.push(sch::Item { id: Id(60), origin: None, style: Default::default(), kind: Kind::NetLabel(sch::Label { at: pt(mil(25000.0), mil(30000.0)), text: "MID".into(), angle: 0.0, size: 0, justify: Default::default(), font: Default::default() }) }.into());
        wire(&mut s, &[(-5200.0, -5000.0), (-5200.0, -40000.0), (-30000.0, -40000.0)]);
        power(&mut s, "GND", (-30000.0, -40000.0));
        p.sheets.push(s.into());
        let n = netlist(&p);
        for pin in [("R1", "2"), ("R2", "1"), ("R3", "1")] {
            assert_eq!(n.net_of(pin.0, pin.1), Some("MID"), "{pin:?} {:#?}", n.nets);
        }
        assert_eq!(n.net_of("R4", "1"), Some("GND"));
        assert_eq!(n.net_of("R1", "1"), None);
        assert!(n.warnings.is_empty(), "{:?}", n.warnings);
    }

    /// A net label named like a power port on the same sheet joins the power net.
    #[test]
    fn a_label_named_like_a_power_port_joins_it() {
        let mut p = Project::new("t");
        let mut s = sch::Sheet::default();
        place(&mut s, "RES-0603", "R1", (1500.0, 1200.0), 0.0); // ends (1300,1200) (1700,1200)
        power(&mut s, "GND", (1300.0, 1200.0));
        s.items.push(sch::Item { id: Id(50), origin: None, style: Default::default(), kind: Kind::NetLabel(sch::Label { at: pt(mil(1700.0), mil(1200.0)), text: "GND".into(), angle: 0.0, size: 0, justify: Default::default(), font: Default::default() }) }.into());
        wire(&mut s, &[(1700.0, 1200.0), (1800.0, 1200.0)]);
        p.sheets.push(s.into());
        let n = netlist(&p);
        assert_eq!(n.net_of("R1", "1"), Some("GND"));
        assert_eq!(n.net_of("R1", "2"), Some("GND"), "{:#?}", n.nets);
    }

    /// A wire drawn across a pin end joins it and gets a dot; one stopping short of the pin does not.
    #[test]
    fn a_wire_across_a_pin_joins_it() {
        let mut p = Project::new("t");
        let mut s = sch::Sheet::default();
        place(&mut s, "RES-0603", "R1", (1000.0, 1000.0), 0.0); // ends (800,1000) (1200,1000)
        place(&mut s, "RES-0603", "R2", (1000.0, 2000.0), 0.0); // ends (800,2000) (1200,2000)
        wire(&mut s, &[(700.0, 1000.0), (700.0, 2000.0), (800.0, 2000.0)]); // ends on R2.1 only
        wire(&mut s, &[(600.0, 1500.0), (700.0, 1500.0)]);
        p.sheets.push(s.clone().into());
        assert_eq!(netlist(&p).net_of("R1", "1"), None);
        wire(&mut s, &[(800.0, 900.0), (800.0, 1100.0), (600.0, 1100.0), (600.0, 1500.0)]); // crosses R1.1's end
        p.sheets[0] = s.into();
        assert!(sch::junction_points(&p.sheets[0]).contains(&pt(mil(800.0), mil(1000.0))), "a dot where the wire crosses the pin");
        let n = netlist(&p);
        assert_eq!(n.net_of("R1", "1"), n.net_of("R2", "1"));
        assert!(n.net_of("R1", "1").is_some());
        // Every wire is mapped to its net, for highlighting on the sheet.
        let wires: Vec<_> = p.sheets[0].items.iter().filter(|i| matches!(i.kind, Kind::Wire { .. })).map(|i| n.items.get(&(0, i.id)).map(String::as_str)).collect();
        assert_eq!(wires, vec![n.net_of("R1", "1"); 3]);
    }

    fn push(sheet: &mut sch::Sheet, kind: Kind) {
        sheet.items.push(sch::Item { id: Id(sheet.items.len() as u64 + 1), origin: None, style: Default::default(), kind }.into());
    }
    fn label(sheet: &mut sch::Sheet, text: &str, at: (f64, f64)) {
        push(sheet, Kind::NetLabel(sch::Label { at: pt(mil(at.0), mil(at.1)), text: text.into(), angle: 0.0, size: 0, justify: Default::default(), font: Default::default() }));
    }
    fn port(sheet: &mut sch::Sheet, name: &str, at: (f64, f64)) {
        push(sheet, Kind::Port(sch::Port { at: pt(mil(at.0), mil(at.1)), name: name.into(), io: sch::PortIo::Bidirectional, width: mil(100.0), height: mil(100.0), vertical: false, ..Default::default() }));
    }
    fn named(name: &str) -> sch::Sheet {
        sch::Sheet { name: name.into(), file: format!("{name}.SchDoc"), ..Default::default() }
    }
    /// A sheet symbol for `child` with its top left at `at`; entries at 200 mil steps down the left.
    fn symbol(sheet: &mut sch::Sheet, child: &str, at: (f64, f64), entries: &[&str]) {
        let entries = entries.iter().enumerate().map(|(i, n)| sch::SheetEntry { name: (*n).into(), side: sch::Side::Left, offset: mil(200.0 * (i as f64 + 1.0)), io: sch::PortIo::Bidirectional, ..Default::default() }).collect();
        push(sheet, Kind::SheetSymbol(sch::SheetSymbol { at: pt(mil(at.0), mil(at.1)), size: pt(mil(1000.0), mil(1000.0)), name: child.into(), file: format!("{child}.SchDoc"), entries, ..Default::default() }));
    }

    /// Two sheets both called Top.SchDoc, the second in folder B, as the Altium import names them.
    #[test]
    fn a_symbol_opens_the_sheet_of_its_folder_among_sheets_of_one_file_name() {
        let mut p = Project::new("t");
        let mut main = named("Main");
        for (k, name) in ["One", "Two"].into_iter().enumerate() {
            symbol(&mut main, name, (1000.0, 1000.0 + 3000.0 * k as f64), &[]);
        }
        p.sheets = vec![main.into(), named("Top").into(), sch::Sheet { file: "B/Top.SchDoc".into(), ..named("Top") }.into()];
        let ss = |file: &str| SheetSymbol { name: "Any".into(), file: file.into(), ..Default::default() };
        for (file, child) in [("Top.SchDoc", 1), ("B/Top.SchDoc", 2), ("B\\Top.SchDoc", 2), (".\\b\\top.schdoc", 2), ("B\\Top", 2), ("Top", 1)] {
            assert_eq!(child_sheet(&p, &ss(file)), Some(child), "{file}");
        }
    }

    /// Altium's documentation: labels `abc` and `ABC` are one net.
    #[test]
    fn names_that_differ_only_in_capital_letters_are_one_net() {
        type Place = fn(&mut sch::Sheet, &str, (f64, f64));
        let named_by = |scope: &str, kinds: [Place; 2], sheets: usize| {
            let mut p = Project::new("t");
            p.params.push(coppercraft_model::Param { name: SCOPE_PARAM.into(), value: scope.into() });
            let mut drawn = vec![named("One"), named("Two")];
            for (k, (d, name)) in [("R1", "M1_NCS"), ("R2", "M1_nCS")].into_iter().enumerate() {
                let (s, y) = (&mut drawn[k.min(sheets - 1)], 1000.0 + 1000.0 * k as f64);
                place(s, "RES-0603", d, (1000.0, y), 0.0); // pin 2 at (1200,y)
                wire(s, &[(1200.0, y), (1400.0, y)]);
                kinds[k](s, name, (1400.0, y));
            }
            p.sheets = drawn.into_iter().map(Into::into).collect();
            netlist(&p)
        };
        for (scope, kinds, sheets, one) in [
            ("Global", [label as Place, label], 1, true),
            ("Global", [label, label], 2, true),
            ("Hierarchical", [label, label], 2, false),
            ("Hierarchical", [label, power], 1, true),
            ("Hierarchical", [power, power], 2, true),
            ("StrictHierarchical", [power, power], 2, false),
            ("Flat", [port, port], 2, true),
        ] {
            let n = named_by(scope, kinds, sheets);
            let said: Vec<_> = n.warnings.iter().filter(|w| w.contains("is also spelled")).collect();
            assert_eq!(n.net_of("R1", "2") == n.net_of("R2", "2"), one, "{scope} {sheets}: {:?}", n.nets);
            assert_eq!(said.len(), usize::from(one), "{scope} {sheets}: {:?}", n.warnings);
            assert!(!n.warnings.iter().any(|w| w.contains("also named") || w.contains(" and ") && w.contains("joins")), "{:?}", n.warnings);
            if one {
                assert_eq!(n.about[said[0]].0, NetIssue::Spelling);
            } else {
                // Two nets, and names a program that ignores capital letters still tells apart.
                assert!(!same(n.net_of("R1", "2").unwrap(), n.net_of("R2", "2").unwrap()), "{:?}", n.nets);
            }
        }
    }

    #[test]
    fn a_sheet_entry_and_a_bus_reach_the_port_whatever_its_capital_letters() {
        let mut p = two_sheets();
        let before = netlist(&p);
        assert_eq!(before.net_of("R1", "2"), before.net_of("R2", "1"));
        for i in &mut p.sheets[1].items {
            if let Kind::Port(x) = &mut i.kind {
                x.name = x.name.to_lowercase();
            }
        }
        let n = netlist(&p);
        assert_eq!(n.net_of("R1", "2"), n.net_of("R2", "1"), "{:?}", n.warnings);
        assert!(!n.warnings.iter().any(|w| w.contains("has no port")), "{:?}", n.warnings);
        assert!(n.warnings.iter().any(|w| w.contains("is also spelled")), "{:?}", n.warnings);
        // One spelling for a program that tells them apart, and the same nets.
        let one = netlist(&spelling::one_way(&p));
        assert_eq!(one.nets.iter().map(|n| &n.pins).collect::<BTreeSet<_>>(), n.nets.iter().map(|n| &n.pins).collect::<BTreeSet<_>>());
        assert!(one.warnings.is_empty(), "{:?}", one.warnings);
    }

    /// R1.2 -> parent wire -> sheet entry SIG -> child port SIG -> wire -> R2.1.
    fn two_sheets() -> Project {
        let mut top = named("Top");
        place(&mut top, "RES-0603", "R1", (1000.0, 1000.0), 0.0); // pins (800,1000) (1200,1000)
        wire(&mut top, &[(1200.0, 1000.0), (1200.0, 1200.0), (1600.0, 1200.0)]);
        symbol(&mut top, "Child", (1600.0, 1400.0), &["SIG"]); // entry at (1600, 1200)
        let mut child = named("Child");
        port(&mut child, "SIG", (500.0, 1000.0));
        wire(&mut child, &[(500.0, 1000.0), (800.0, 1000.0)]);
        place(&mut child, "RES-0603", "R2", (1000.0, 1000.0), 0.0);
        let mut p = Project::new("t");
        p.sheets = vec![top.into(), child.into()];
        p
    }

    #[test]
    fn a_sheet_entry_joins_the_port_below_it() {
        let p = two_sheets();
        let n = netlist(&p);
        assert_eq!(n.net_of("R1", "2"), Some("SIG"), "{:#?}", n);
        assert_eq!(n.net_of("R2", "1"), Some("SIG"));
        assert_ne!(n.net_of("R1", "1"), Some("SIG"));
        assert!(n.warnings.is_empty(), "{:?}", n.warnings);
    }

    /// `two_sheets` numbered 1 and 2 with the options in `on`, after `draw` on the top sheet and the child.
    fn names_with(on: &[&str], draw: impl Fn(&mut sch::Sheet, &mut sch::Sheet)) -> Netlist {
        let mut p = two_sheets();
        let (top, child) = p.sheets.split_at_mut(1);
        draw(&mut top[0], &mut child[0]);
        for (sheet, number) in p.sheets.iter_mut().zip(["1", "2"]) {
            sheet.params.push(coppercraft_model::Param { name: "SheetNumber".into(), value: number.into() });
        }
        p.params = on.iter().map(|o| o.split_once('=').unwrap_or((o, "1"))).map(|(name, value)| coppercraft_model::Param { name: name.into(), value: value.into() }).collect();
        netlist(&p)
    }

    #[test]
    fn a_net_that_stays_on_its_sheet_takes_the_sheets_number() {
        // The child's R2.2 is at (1200,1000), and the net of both sheets passes (1400,1200) above and (600,1000) below.
        let low = |on: &[&str], text: &str| names_with(on, |_, c| label(c, text, (1200.0, 1000.0))).net_of("R2", "2").map(str::to_string).unwrap_or_default();
        let single = |text: &str| {
            let n = names_with(&[NUMBERS_PARAM], |_, c| {
                wire(c, &[(1200.0, 1000.0), (1400.0, 1000.0)]);
                place(c, "RES-0603", "R3", (1600.0, 1000.0), 0.0);
                label(c, text, (1300.0, 1000.0));
            });
            n.net_of("R2", "2").unwrap().to_string()
        };
        assert_eq!([single("CLK"), single("CLK_P"), single("clk_n"), single("A+")], ["CLK_2", "CLK_2_P", "clk_2_n", "A+_2"]);
        for on in [&[][..], &["AppendSheetNumberToLocalNets=0"], &[NUMBERS_PARAM, "NetIdentifierScope=Global"]] {
            assert_eq!(low(on, "CLK"), "CLK", "{on:?}");
        }
        assert_eq!(low(&[NUMBERS_PARAM], "CLK"), "CLK_2");
        let both = |draw: fn(&mut sch::Sheet, &mut sch::Sheet)| {
            let n = names_with(&[NUMBERS_PARAM], draw);
            assert_eq!(n.net_of("R1", "2"), n.net_of("R2", "1"));
            n.net_of("R1", "2").unwrap().to_string()
        };
        assert_eq!(both(|_, _| ()), "SIG", "a port names it");
        assert_eq!(both(|t, _| label(t, "TOP", (1400.0, 1200.0))), "TOP_1", "a sheet entry below does not take it off the sheet");
        assert_eq!(both(|_, c| label(c, "LOW", (600.0, 1000.0))), "LOW", "it reaches a higher sheet");
        assert_eq!(both(|t, _| { label(t, "TOP", (1400.0, 1200.0)); power(t, "VCC", (1400.0, 1200.0)); }), "TOP", "a power port reaches every sheet");
        // A member of a labelled bus keeps its name.
        let bus = names_with(&[NUMBERS_PARAM], |_, c| {
            push(c, Kind::Bus { points: vec![pt(mil(3000.0), mil(3000.0)), pt(mil(4000.0), mil(3000.0))], style: Default::default() });
            label(c, "D[0..3]", (3500.0, 3000.0));
            label(c, "D2", (1200.0, 1000.0));
        });
        assert_eq!(bus.net_of("R2", "2"), Some("D2"));
    }

    #[test]
    fn the_project_says_whether_a_power_port_or_the_higher_sheet_names_a_net() {
        let name = |on: &[&str], draw: fn(&mut sch::Sheet, &mut sch::Sheet)| names_with(on, draw).net_of("R1", "2").unwrap().to_string();
        let powered = |t: &mut sch::Sheet, c: &mut sch::Sheet| { label(t, "TOP", (1400.0, 1200.0)); power(c, "VCC", (600.0, 1000.0)); };
        assert_eq!([name(&[], powered), name(&[POWER_PARAM], powered)], ["TOP", "VCC"]);
        let labelled = |t: &mut sch::Sheet, c: &mut sch::Sheet| { label(t, "TOP", (1400.0, 1200.0)); label(c, "LOW", (600.0, 1000.0)); };
        assert_eq!([name(&[], labelled), name(&[HIGHER_PARAM], labelled)], ["LOW", "TOP"]);
        // A label below still beats the sheet entry above it.
        assert_eq!(name(&[HIGHER_PARAM], |_, c| label(c, "LOW", (600.0, 1000.0))), "LOW");
    }

    #[test]
    fn off_sheet_connectors_join_by_name_even_when_hierarchical() {
        let mut p = two_sheets();
        // Two unrelated sheets under a hierarchical project: plain ports stay apart, off sheet connectors join.
        let mut a = named("A");
        place(&mut a, "RES-0603", "R5", (1000.0, 1000.0), 0.0);
        wire(&mut a, &[(800.0, 1000.0), (600.0, 1000.0)]);
        port(&mut a, "FAR", (600.0, 1000.0));
        let mut b = named("B");
        place(&mut b, "RES-0603", "R6", (1000.0, 1000.0), 0.0);
        wire(&mut b, &[(800.0, 1000.0), (600.0, 1000.0)]);
        port(&mut b, "FAR", (600.0, 1000.0));
        p.sheets.push(a.into());
        p.sheets.push(b.into());
        let n = netlist(&p);
        assert_ne!(n.net_of("R5", "1"), n.net_of("R6", "1"), "plain ports in a hierarchy stay apart");
        for sh in p.sheets.iter_mut().skip(2) {
            for it in &mut sh.items {
                if let Kind::Port(x) = &mut it.kind { x.io = sch::PortIo::OffSheet }
            }
        }
        let n = netlist(&p);
        assert_eq!(n.net_of("R5", "1"), n.net_of("R6", "1"));
        assert!(n.net_of("R5", "1").is_some());
    }

    #[test]
    fn a_missing_port_is_a_warning() {
        let mut p = two_sheets();
        p.sheets[1].items.retain(|i| !matches!(i.kind, Kind::Port(_)));
        let n = netlist(&p);
        assert_ne!(n.net_of("R1", "2"), n.net_of("R2", "1"));
        assert!(n.warnings.iter().any(|w| w.contains("no port SIG")), "{:?}", n.warnings);
    }

    #[test]
    fn flat_scope_joins_ports_only_and_strict_hierarchical_keeps_power_ports_local() {
        let build = |scope: &str| {
            let mut a = named("A");
            place(&mut a, "RES-0603", "R1", (1000.0, 1000.0), 0.0);
            wire(&mut a, &[(800.0, 1000.0), (600.0, 1000.0)]);
            label(&mut a, "L", (600.0, 1000.0));
            place(&mut a, "RES-0603", "R3", (1000.0, 2000.0), 0.0);
            wire(&mut a, &[(800.0, 2000.0), (600.0, 2000.0)]);
            port(&mut a, "P", (600.0, 2000.0));
            place(&mut a, "RES-0603", "R5", (1000.0, 3000.0), 0.0);
            wire(&mut a, &[(800.0, 3000.0), (600.0, 3000.0)]);
            power(&mut a, "VCC", (600.0, 3000.0));
            let mut b = named("B");
            place(&mut b, "RES-0603", "R2", (1000.0, 1000.0), 0.0);
            wire(&mut b, &[(800.0, 1000.0), (600.0, 1000.0)]);
            label(&mut b, "L", (600.0, 1000.0));
            place(&mut b, "RES-0603", "R4", (1000.0, 2000.0), 0.0);
            wire(&mut b, &[(800.0, 2000.0), (600.0, 2000.0)]);
            port(&mut b, "P", (600.0, 2000.0));
            place(&mut b, "RES-0603", "R6", (1000.0, 3000.0), 0.0);
            wire(&mut b, &[(800.0, 3000.0), (600.0, 3000.0)]);
            power(&mut b, "VCC", (600.0, 3000.0));
            let mut p = Project::new("t");
            p.sheets = vec![a.into(), b.into()];
            p.params.push(coppercraft_model::Param { name: SCOPE_PARAM.into(), value: scope.into() });
            let n = netlist(&p);
            // (label net spans both sheets, port net does, power net does)
            (n.net_of("R1", "1") == n.net_of("R2", "1"), n.net_of("R3", "1") == n.net_of("R4", "1"), n.net_of("R5", "1") == n.net_of("R6", "1"))
        };
        assert_eq!(build("Global"), (true, true, true));
        assert_eq!(build("Flat"), (false, true, true));
        assert_eq!(build("Automatic"), (true, true, true));
        assert_eq!(build("Hierarchical"), (false, false, true));
        assert_eq!(build("Strict Hierarchical"), (false, false, false));
    }

    #[test]
    fn automatic_scope_with_symbols_but_no_entries_joins_ports() {
        let build = |ports: bool, entries: &[&str]| {
            let sheet = |name: &str, part: [&str; 2]| {
                let mut s = named(name);
                for (r, y) in part.iter().zip([1000.0, 2000.0]) {
                    place(&mut s, "RES-0603", r, (1000.0, y), 0.0);
                    wire(&mut s, &[(800.0, y), (600.0, y)]);
                }
                label(&mut s, "L", (600.0, 1000.0));
                if ports {
                    port(&mut s, "P", (600.0, 2000.0));
                }
                s
            };
            let mut top = named("Top");
            symbol(&mut top, "A", (3000.0, 3000.0), entries);
            symbol(&mut top, "B", (6000.0, 3000.0), entries);
            let mut p = Project::new("t");
            p.sheets = vec![top.into(), sheet("A", ["R1", "R3"]).into(), sheet("B", ["R2", "R4"]).into()];
            let n = netlist(&p);
            // (the label joins the two sheets, the port does)
            (n.net_of("R1", "1") == n.net_of("R2", "1"), n.net_of("R3", "1").is_some() && n.net_of("R3", "1") == n.net_of("R4", "1"))
        };
        assert_eq!(build(true, &[]), (false, true)); // Flat
        assert!(build(false, &[]).0); // Global
        assert_eq!(build(true, &["P"]), (false, false)); // Hierarchical, the entries not wired together
    }

    #[test]
    fn strict_hierarchical_keeps_hidden_pins_global() {
        let mut project = Project::new("Hidden supply");
        project.params.push(coppercraft_model::Param {
            name: SCOPE_PARAM.into(),
            value: "Strict Hierarchical".into(),
        });
        for (name, hidden, visible) in [("A", "R1", "R3"), ("B", "R2", "R4")] {
            let mut sheet = named(name);
            place(&mut sheet, "RES-0603", hidden, (1000.0, 1000.0), 0.0);
            let Kind::Component(component) = &mut sheet.items[0].kind else { unreachable!() };
            let pin = component.symbol.pins.iter_mut().find(|pin| pin.number == "1").unwrap();
            pin.hidden = true;
            pin.name = "VCC".into();
            place(&mut sheet, "RES-0603", visible, (1000.0, 2000.0), 0.0);
            wire(&mut sheet, &[(800.0, 2000.0), (600.0, 2000.0)]);
            power(&mut sheet, "VCC", (600.0, 2000.0));
            project.sheets.push(sheet.into());
        }

        let nets = netlist(&project);
        let hidden_net = nets.net_of("R1", "1").unwrap();
        assert_eq!(nets.net_of("R2", "1").unwrap(), hidden_net);
        assert_ne!(nets.net_of("R3", "1").unwrap(), hidden_net);
        assert_ne!(nets.net_of("R4", "1").unwrap(), hidden_net);
        assert_ne!(nets.net_of("R3", "1").unwrap(), nets.net_of("R4", "1").unwrap());
    }

    #[test]
    fn scope_decides_whether_labels_reach_other_sheets() {
        let mut a = named("A");
        place(&mut a, "RES-0603", "R1", (1000.0, 1000.0), 0.0);
        wire(&mut a, &[(800.0, 1000.0), (600.0, 1000.0)]);
        label(&mut a, "X", (600.0, 1000.0));
        let mut b = named("B");
        place(&mut b, "RES-0603", "R2", (1000.0, 1000.0), 0.0);
        wire(&mut b, &[(800.0, 1000.0), (600.0, 1000.0)]);
        label(&mut b, "X", (600.0, 1000.0));
        let mut p = Project::new("t");
        p.sheets = vec![a.into(), b.into()];
        // With no sheet symbols, Automatic uses Global, so X is one net.
        let n = netlist(&p);
        assert_eq!(n.get("X").unwrap().pins.len(), 2);
        // Hierarchical keeps each label on its sheet; the second net is named after its sheet.
        p.params.push(coppercraft_model::Param { name: SCOPE_PARAM.into(), value: "Hierarchical".into() });
        let n = netlist(&p);
        assert_eq!(n.get("X").unwrap().pins.len(), 1);
        assert_eq!(n.net_of("R2", "1"), Some("B_X"));
        // Global joins them again even with a sheet symbol present.
        p.params[0].value = "Global".into();
        symbol(&mut p.sheets[0], "B", (3000.0, 3000.0), &[]);
        assert_eq!(netlist(&p).get("X").unwrap().pins.len(), 2);
        assert_eq!(NetScope::parse("Strict Hierarchical"), Some(NetScope::StrictHierarchical));
        assert_eq!(NetScope::parse("Flat"), Some(NetScope::Flat));
        assert_eq!(net_scope(&p), NetScope::Global);
    }

    #[test]
    fn flat_bus_ports_join_only_the_matching_members() {
        let mut project = Project::new("Flat bus ports");
        for (name, port_name, parts) in [
            ("A", "D[0..9223372036854775807]", ["R1", "R2"]),
            ("B", "D[0..9223372036854775807]", ["R3", "R4"]),
            ("C", "P", ["R5", "R6"]),
        ] {
            let mut sheet = named(name);
            port(&mut sheet, port_name, (500.0, 600.0));
            push(&mut sheet, Kind::Bus {
                points: vec![pt(mil(600.0), mil(600.0)), pt(mil(600.0), mil(2100.0))],
                style: Default::default(),
            });
            for (designator, name, y) in [(parts[0], "D0", 1000.0), (parts[1], "D1", 2000.0)] {
                place(&mut sheet, "RES-0603", designator, (1000.0, y), 0.0);
                wire(&mut sheet, &[(800.0, y), (700.0, y)]);
                label(&mut sheet, name, (700.0, y));
                push(&mut sheet, Kind::BusEntry { a: pt(mil(700.0), mil(y)), b: pt(mil(600.0), mil(y - 100.0)) });
            }
            project.sheets.push(sheet.into());
        }

        project.params = vec![coppercraft_model::Param { name: SCOPE_PARAM.into(), value: "Flat".into() }];
        let nets = netlist(&project);
        let d0 = nets.net_of("R1", "1").unwrap();
        let d1 = nets.net_of("R2", "1").unwrap();
        assert_eq!(nets.net_of("R3", "1").unwrap(), d0);
        assert_eq!(nets.net_of("R4", "1").unwrap(), d1);
        assert_ne!(d0, d1);
        assert_ne!(nets.net_of("R5", "1").unwrap(), d0);
        assert_ne!(nets.net_of("R6", "1").unwrap(), d1);
    }

    /// One label must not be able to ask for a billion nets.
    #[test]
    fn an_absurd_bus_range_is_one_name() {
        assert_eq!(expand("D[0..4095]").len(), 4096);
        for name in ["D[0..4096]", "D[99999..0]", "D[-9223372036854775808..9223372036854775807]"] {
            assert_eq!(expand(name), [name]);
        }
        // A channel still finds its own net in one.
        let ch = channels::Repeat { first: 1, last: 4, index: 3 };
        assert_eq!(["D[0..999999999]", "D[4..1]", "D[0..3]", "D[0..1]"].map(|b| fan_member(b, &ch)), [Some("D3".into()), Some("D3".into()), Some("D2".into()), None]);
    }

    #[test]
    fn bus_ranges_expand_and_join_member_nets() {
        assert_eq!(expand("D[0..3]"), ["D0", "D1", "D2", "D3"]);
        assert_eq!(expand("A[2..0]B"), ["A2B", "A1B", "A0B"]);
        assert_eq!(expand("CLK"), ["CLK"]);
        let mut top = named("Top");
        place(&mut top, "RES-0603", "R1", (1000.0, 1000.0), 0.0); // pin 2 at (1200,1000)
        place(&mut top, "RES-0603", "R3", (1000.0, 2000.0), 0.0); // pin 2 at (1200,2000)
        for (y, name) in [(1000.0, "D0"), (2000.0, "D1")] {
            wire(&mut top, &[(1200.0, y), (1400.0, y)]);
            label(&mut top, name, (1400.0, y));
        }
        // One bus runs down x = 1500 and across to the sheet entry at (1700, 600).
        push(&mut top, Kind::Bus { points: vec![pt(mil(1500.0), mil(2000.0)), pt(mil(1500.0), mil(600.0)), pt(mil(1700.0), mil(600.0))], style: Default::default() });
        for y in [1000.0, 2000.0] {
            push(&mut top, Kind::BusEntry { a: pt(mil(1400.0), mil(y)), b: pt(mil(1500.0), mil(y - 100.0)) });
        }
        symbol(&mut top, "Child", (1700.0, 800.0), &["D[0..1]"]);
        let mut child = named("Child");
        port(&mut child, "D[0..1]", (500.0, 600.0));
        push(&mut child, Kind::Bus { points: vec![pt(mil(600.0), mil(600.0)), pt(mil(1000.0), mil(600.0))], style: Default::default() });
        place(&mut child, "RES-0603", "R2", (1000.0, 1000.0), 0.0); // pin 1 (800,1000)
        place(&mut child, "RES-0603", "R4", (1000.0, 2000.0), 0.0); // pin 1 (800,2000)
        for (y, name) in [(1000.0, "D0"), (2000.0, "D1")] {
            wire(&mut child, &[(800.0, y), (600.0, y)]);
            label(&mut child, name, (600.0, y));
        }
        let mut p = Project::new("t");
        p.sheets = vec![top.into(), child.into()];
        let n = netlist(&p);
        assert_eq!(n.net_of("R1", "2"), Some("D0"), "{:#?}", n);
        assert_eq!(n.net_of("R2", "1"), Some("D0"));
        assert_eq!(n.net_of("R3", "2"), Some("D1"));
        assert_eq!(n.net_of("R4", "1"), Some("D1"));
        assert_eq!(n.get("D0").unwrap().pins.len(), 2);
        assert!(n.warnings.is_empty(), "{:?}", n.warnings);
        // Without the bus members joining, hierarchical labels would be separate nets.
        p.sheets[1].items.retain(|i| !matches!(i.kind, Kind::Bus { .. }));
        let n = netlist(&p);
        assert!(n.warnings.iter().any(|w| w.contains("not drawn on a bus")), "{:?}", n.warnings);
    }

    #[test]
    fn name_priority_is_label_then_power_then_port_then_entry() {
        // One wire carrying a label, a power port and a port: the label wins, and the other
        // two names are reported.
        let mut s = named("S");
        place(&mut s, "RES-0603", "R1", (1000.0, 1000.0), 0.0);
        place(&mut s, "RES-0603", "R2", (1600.0, 1000.0), 0.0); // pin 1 at (1400,1000)
        wire(&mut s, &[(1200.0, 1000.0), (1400.0, 1000.0)]);
        power(&mut s, "VCC", (1300.0, 1000.0));
        port(&mut s, "IN", (1250.0, 1000.0));
        let mut p = Project::new("t");
        p.sheets = vec![s.into()];
        let n = netlist(&p);
        assert_eq!(n.net_of("R1", "2"), Some("VCC"), "power beats port");
        assert_eq!(n.warnings.len(), 1);
        assert_eq!(n.warnings, ["Wire joins VCC and IN at (31.75mm, 25.40mm) on S"]);
        label(&mut p.sheets[0], "SIG", (1350.0, 1000.0));
        let n = netlist(&p);
        assert_eq!(n.net_of("R1", "2"), Some("SIG"), "label beats power");
        assert!(n.warnings[0].starts_with("SIG and IN touch at ") && n.warnings[1].starts_with("Wire joins SIG and VCC at "), "{:?}", n.warnings);
        // A port beats a sheet entry, and an entry beats the Net<designator>_<pin> fallback.
        let mut p = two_sheets();
        p.sheets[1].items.iter_mut().for_each(|i| {
            if let Kind::Port(x) = &mut i.kind {
                x.name = "SIG".into();
            }
        });
        assert_eq!(netlist(&p).net_of("R1", "2"), Some("SIG"));
        p.sheets[1].items.retain(|i| !matches!(i.kind, Kind::Port(_)));
        assert_eq!(netlist(&p).net_of("R1", "2"), Some("SIG"), "the entry names the net when nothing stronger does");
        p.sheets[0].items.retain(|i| !matches!(i.kind, Kind::SheetSymbol(_)));
        p.sheets[0].items.push(sch::Item { id: Id(99), origin: None, style: Default::default(), kind: Kind::Wire { points: vec![pt(mil(1200.0), mil(1000.0)), pt(mil(1200.0), mil(1200.0))], style: Default::default() } }.into());
        place(&mut p.sheets[0], "RES-0603", "R9", (1000.0, 1400.0), 90.0); // pin ends (1000,1200) and (1000,1600)
        wire(&mut p.sheets[0], &[(1000.0, 1200.0), (1200.0, 1200.0)]);
        assert_eq!(netlist(&p).net_of("R1", "2"), Some("NetR1_2"));
    }
    /// Child: port SIG - R2.1, R2.2 - label MID. `tops` are the symbols on Top, one per 2000 mil.
    fn repeated(tops: &[(&str, &[&str])]) -> Project {
        let mut p = two_sheets();
        let mut top = named("Top");
        for (i, (name, entries)) in tops.iter().enumerate() {
            let y = 20000.0 - 2000.0 * i as f64;
            symbol(&mut top, "Child", (1600.0, y), entries);
            if let Kind::SheetSymbol(ss) = &mut top.items.last_mut().unwrap().kind {
                ss.name = (*name).into();
            }
        }
        let child = &mut *p.sheets[1];
        wire(child, &[(1200.0, 1000.0), (1400.0, 1000.0)]);
        label(child, "MID", (1400.0, 1000.0));
        p.sheets[0] = top.into();
        p
    }
    fn parts(p: &Project) -> Vec<String> {
        let d = channels::expand(p);
        let mut v: Vec<String> = d.project.sch_components().map(|(_, c)| c.designator.clone()).collect();
        v.sort();
        v
    }

    #[test]
    fn a_sheet_used_once_compiles_as_drawn() {
        let p = two_sheets();
        let d = channels::expand(&p);
        assert!(matches!(d.project, std::borrow::Cow::Borrowed(_)) && !d.repeated() && d.issues.is_empty());
        let n = netlist(&p);
        assert_eq!(n.net_of("R1", "2"), n.net_of("R2", "1"));
        // Repeat(X, 3, 3) is one channel, and one use keeps the plain name.
        assert_eq!(parts(&repeated(&[("Repeat(Ch, 3, 3)", &[])])), ["R2"]);
    }

    #[test]
    fn a_wire_end_a_rounding_error_off_another_wire_joins_it() {
        // LimeSDR-USB has two such ends, 275 nm off, that Altium's board has as one net.
        let joined = |off: i64| {
            let mut s = sch::Sheet::default();
            for (id, x, y) in [(1, 0.0, 0.0), (2, 2000.0, 1000.0)] {
                place(&mut s, "RES-0603", &format!("R{id}"), (x, y), 0.0);
            }
            let pin = |n: usize| match &s.items[n].kind { Kind::Component(c) => c.placement.apply(c.symbol.pins[1 - n].hot()), _ => unreachable!() };
            let (a, b) = (pin(0), pin(1));
            let corner = pt(b.x, a.y);
            let wires = [vec![a, corner + pt(mil(500.0), 0)], vec![b, corner + pt(0, off)]];
            for (i, points) in wires.into_iter().enumerate() {
                s.items.push(sch::Item { id: Id(20 + i as u64), origin: None, style: Default::default(), kind: Kind::Wire { points, style: Default::default() } }.into());
            }
            let mut p = Project::new("t");
            p.sheets.push(s.into());
            let n = netlist(&p);
            n.net_of("R1", "2").is_some_and(|x| n.net_of("R2", "1") == Some(x))
        };
        assert!(joined(0) && joined(275) && joined(mil(1.0)));
        assert!(!joined(mil(2.9)));
    }

    #[test]
    fn a_label_is_loose_until_it_touches_a_wire_bus_or_pin() {
        let mut p = two_sheets();
        let s = &mut p.sheets[0];
        s.items.clear();
        push(s, Kind::Wire { points: vec![pt(0, 0), pt(mil(1000.0), 0)], style: Default::default() });
        push(s, Kind::Bus { points: vec![pt(0, mil(500.0)), pt(mil(1000.0), mil(500.0))], style: Default::default() });
        let mut at = |text: &str, x: f64, y: f64| {
            label(s, text, (x, y));
            s.items.last().unwrap().id
        };
        let (wire, bus) = (at("A", 500.0, 0.0), at("D[0..3]", 300.0, 500.0));
        let off = [at("B", 500.0, 25.0), at("C", 2000.0, 0.0), at("C2", 2000.0, 0.0)];
        push(s, Kind::PowerPort(sch::PowerPort { at: pt(mil(3000.0), 0), ..sch::PowerPort::default() }));
        label(s, "P", (3000.0, 0.0));
        let n = netlist(&p);
        assert_eq!(n.loose_labels, off.into_iter().map(|id| (0, id)).collect());
        assert!(!n.loose_labels.contains(&(0, wire)) && !n.loose_labels.contains(&(0, bus)));
    }

    #[test]
    fn two_symbols_for_one_sheet_are_two_channels() {
        let mut p = repeated(&[("A", &["SIG"]), ("B", &["SIG"])]);
        assert_eq!(parts(&p), ["R2.1", "R2.2"]);
        let n = netlist(&p);
        assert_ne!(n.net_of("R2.1", "1"), n.net_of("R2.2", "1"), "{:?}", n.nets);
        assert_eq!((n.net_of("R2.1", "2"), n.net_of("R2.2", "2")), (Some("MID.1"), Some("MID.2")));
        // The drawn part stands for its first channel; the drawn label is on a net in each.
        assert_eq!(n.net_of("R2", "2"), Some("MID.1"));
        let label = p.sheets[1].items.last().unwrap().id;
        assert_eq!(n.nets_at(1, label).collect::<Vec<_>>(), ["MID.1", "MID.2"]);
        assert_eq!(channels::names(&p, "R2"), ["R2.1", "R2.2"]);
        // One wire to both entries joins the channels, on purpose.
        wire(&mut p.sheets[0], &[(1600.0, 19800.0), (1600.0, 17800.0)]);
        let n = netlist(&p);
        assert_eq!(n.net_of("R2.1", "1"), n.net_of("R2.2", "1"));
        // A power port is shared under every scope; a global label too when labels are global.
        power(&mut p.sheets[1], "GND", (800.0, 1000.0));
        assert_eq!(netlist(&p).net_of("R2.1", "1"), Some("GND"));
        p.params.push(coppercraft_model::Param { name: SCOPE_PARAM.into(), value: "Global".into() });
        let n = netlist(&p);
        assert_eq!((n.net_of("R2.1", "2"), n.net_of("R2.2", "2")), (Some("MID"), Some("MID")));
    }

    #[test]
    fn channels_take_the_names_of_the_projects_format() {
        let mut p = repeated(&[("A", &["SIG"]), ("B", &["SIG"])]);
        let format = |p: &mut Project, f: &str| {
            p.params.retain(|q| q.name != channel_names::FORMAT_PARAM);
            p.params.push(coppercraft_model::Param { name: channel_names::FORMAT_PARAM.into(), value: f.into() });
        };
        format(&mut p, "$Component$ChannelAlpha");
        assert_eq!(parts(&p), ["R2A", "R2B"]);
        assert_eq!(channels::names(&p, "R2"), ["R2A", "R2B"]);
        assert_eq!(channels::expand(&p).drawn_names(), [("R2A", "R2"), ("R2B", "R2")].map(|(a, b)| (a.to_string(), b.to_string())).into());
        // Nets keep CopperCraft's own names, and the drawn part still stands for its first channel.
        let n = netlist(&p);
        assert_eq!((n.net_of("R2A", "2"), n.net_of("R2B", "2"), n.net_of("R2", "2")), (Some("MID.1"), Some("MID.2"), Some("MID.1")));
        format(&mut p, "$Component_$ChannelPrefix$ChannelIndex");
        assert_eq!(parts(&p), ["R2_A1", "R2_B2"]);
        let mut p = repeated(&[("Repeat(Ch, 2, 3)", &["SIG"])]);
        format(&mut p, "$Component_$ChannelPrefix$ChannelIndex");
        assert_eq!(parts(&p), ["R2_Ch2", "R2_Ch3"]);
        // A room's name is not known, so such a format changes nothing.
        format(&mut p, "$Component_$RoomName");
        assert_eq!(parts(&p), ["R2.2", "R2.3"]);
    }

    /// The AFC v3 board: one copy is inside a sheet whose symbol comes first, and is channel A there.
    #[test]
    fn an_altium_channel_inside_an_earlier_symbol_comes_first() {
        let mut p = repeated(&[]);
        let mut mid = named("Mid");
        for y in [1000.0, 2000.0, 3000.0] {
            wire(&mut mid, &[(1000.0, y), (1200.0, y)]);
        }
        symbol(&mut mid, "Child", (1600.0, 4000.0), &[]);
        symbol(&mut p.sheets[0], "Mid", (1600.0, 4000.0), &[]);
        symbol(&mut p.sheets[0], "Child", (1600.0, 2000.0), &[]);
        p.sheets.push(mid.into());
        let at = |p: &Project| channels::expand(p).instances.iter().filter(|i| i.sheet == 1).map(|i| (i.name("R2"), i.path.clone())).collect::<BTreeMap<_, _>>();
        let want = |v: [(&str, &str); 2]| v.map(|(a, b)| (a.to_string(), b.to_string())).into();
        // CopperCraft's own numbers go by age, so a new copy never renumbers the others.
        assert_eq!(at(&p), want([("R2.1", "2"), ("R2.2", "1/4")]));
        p.params.push(coppercraft_model::Param { name: channel_names::FORMAT_PARAM.into(), value: "$Component$ChannelAlpha".into() });
        assert_eq!(at(&p), want([("R2A", "1/4"), ("R2B", "2")]));
    }

    #[test]
    fn repeat_names_channels_by_its_range_and_fans_a_bus_out() {
        let mut p = repeated(&[("Repeat(Ch, 2, 4)", &["Repeat(SIG)"])]);
        assert_eq!(parts(&p), ["R2.2", "R2.3", "R2.4"]);
        // Entry at (1600, 19800), on a bus D[1..4]; R9 on D3.
        let top = &mut *p.sheets[0];
        push(top, Kind::Bus { points: vec![pt(mil(1000.0), mil(19800.0)), pt(mil(1600.0), mil(19800.0))], style: Default::default() });
        label(top, "D[1..4]", (1000.0, 19800.0));
        place(top, "RES-0603", "R9", (5000.0, 5000.0), 0.0);
        wire(top, &[(5200.0, 5000.0), (5400.0, 5000.0)]);
        label(top, "D3", (5400.0, 5000.0));
        let n = netlist(&p);
        assert_eq!(n.net_of("R9", "2"), n.net_of("R2.3", "1"), "{:?} {:?}", n.nets, n.warnings);
        assert!(n.net_of("R9", "2").is_some());
        assert_eq!((n.net_of("R2.2", "1"), n.net_of("R2.4", "1")), (Some("SIG.2"), Some("SIG.4")));
        assert_eq!(n.warnings, Vec::<String>::new());
        // A plain entry on a Repeat joins every channel.
        let p = repeated(&[("Repeat(Ch, 1, 2)", &["SIG"])]);
        let n = netlist(&p);
        assert_eq!(n.net_of("R2.1", "1"), n.net_of("R2.2", "1"));
        assert!(n.net_of("R2.1", "1").is_some());
    }

    #[test]
    fn bad_repeats_say_what_is_wrong() {
        let why = |name: &str| {
            let d = channels::expand(&repeated(&[(name, &[])])).issues;
            d.first().map(|i| i.message.clone()).unwrap_or_default()
        };
        assert!(why("Repeat(Ch, 4, 1)").contains("the first channel 4 is after the last 1"), "{}", why("Repeat(Ch, 4, 1)"));
        assert!(why("Repeat(Ch, 1)").contains("needs a name, a first channel and a last"));
        assert!(why("Repeat(Ch, a, b)").contains("whole numbers"));
        assert!(why("Repeat(Ch, -1, 2)").contains("negative"));
        assert!(why("Repeat(Ch, 0, 9000000000000000000)").contains("more than"));
        let p = repeated(&[("Repeat(A, 1, 2)", &[]), ("Repeat(B, 2, 3)", &[])]);
        let d = channels::expand(&p);
        assert!(d.issues.len() == 1 && d.issues[0].message.contains("both make channel 2"), "{:?}", d.issues);
        assert_eq!(parts(&p), ["R2.1", "R2.2"]);
        // A plain symbol takes a number the Repeat leaves free.
        assert_eq!(parts(&repeated(&[("X", &[]), ("Repeat(A, 1, 2)", &[])])), ["R2.1", "R2.2", "R2.3"]);
    }

    #[test]
    fn repeats_nest_and_loops_are_refused() {
        // Top has two Mid; Mid has two Child, whose part is R2.
        let mut p = repeated(&[("A", &[]), ("B", &[])]);
        let mut mid = named("Mid");
        place(&mut mid, "RES-0603", "R5", (9000.0, 9000.0), 0.0);
        symbol(&mut mid, "Child", (1600.0, 4000.0), &[]);
        symbol(&mut mid, "Child", (1600.0, 2000.0), &[]);
        let mut top = named("Top");
        symbol(&mut top, "Mid", (1600.0, 4000.0), &[]);
        symbol(&mut top, "Mid", (1600.0, 2000.0), &[]);
        p.sheets[0] = top.into();
        p.sheets.push(mid.into());
        assert_eq!(parts(&p), ["R2.1.1", "R2.1.2", "R2.2.1", "R2.2.2", "R5.1", "R5.2"]);
        let n = netlist(&p);
        assert_eq!(n.net_of("R2.2.1", "2"), Some("MID.2.1"), "{:?}", n.nets);
        // Child opens Mid again: the loop is cut and reported.
        symbol(&mut p.sheets[1], "Mid", (9000.0, 4000.0), &[]);
        let d = channels::expand(&p);
        assert!(d.issues.iter().any(|i| i.message.contains("would never end")), "{:?}", d.issues);
        // A sheet that opens itself.
        let mut p = two_sheets();
        symbol(&mut p.sheets[1], "Child", (9000.0, 4000.0), &[]);
        assert!(netlist(&p).warnings.iter().any(|w| w.contains("would never end")));
    }

    #[test]
    fn links_stay_when_symbols_move_or_are_added() {
        let link = |p: &Project, name: &str| {
            let d = channels::expand(p);
            d.project.sch_components().find(|(_, c)| c.designator == name).unwrap().1.unique_id.clone()
        };
        let mut p = repeated(&[("A", &[]), ("B", &[])]);
        let (one, two) = (link(&p, "R2.1"), link(&p, "R2.2"));
        assert!(one != two && channels::linked_item(&one).is_some());
        symbol(&mut p.sheets[0], "Child", (9000.0, 30000.0), &[]);
        if let Kind::SheetSymbol(ss) = &mut p.sheets[0].items[0].kind {
            ss.at.x += 1000;
        }
        assert_eq!((link(&p, "R2.1"), link(&p, "R2.2")), (one, two.clone()));
        // Without A, B is channel 1 and its parts keep their link.
        p.sheets[0].items.remove(0);
        assert_eq!(link(&p, "R2.1"), two);
        // Alone, B's part has its plain name and the same link.
        p.sheets[0].items.pop();
        let d = channels::expand(&p);
        assert_eq!(d.link(1, channels::linked_item(&two).unwrap()), two);
    }
}
