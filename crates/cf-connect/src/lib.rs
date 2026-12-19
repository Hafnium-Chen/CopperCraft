//! Schematic connectivity: which pins are joined, and what each net is called.
//!
//! Rules follow Altium's flat-design defaults: wires join where an end lands on another wire
//! (or where a junction sits), pin ends join wires they touch, net labels and power ports
//! name the wire they sit on, power ports and hidden power pins are global by name, and net
//! labels and ports are global by name when the project has no sheet symbols.

use cf_model::Project;
use cf_model::geom::{Point, distance_to_segment, pt};
use cf_model::sch::{Kind, Port, SheetEntry, SheetSymbol, Side};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};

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

#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct Netlist {
    pub nets: Vec<Net>,
    pub warnings: Vec<String>,
}

impl Netlist {
    pub fn net_of(&self, designator: &str, pin: &str) -> Option<&str> {
        self.nets.iter().find(|n| n.pins.iter().any(|p| p.designator == designator && p.pin == pin)).map(|n| n.name.as_str())
    }
    pub fn get(&self, name: &str) -> Option<&Net> {
        self.nets.iter().find(|n| n.name == name)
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
/// entry, as in Altium.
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
    /// Global when the project has no sheet symbols, hierarchical when it has.
    #[default]
    Automatic,
    /// Net labels and ports join by name across every sheet; sheet entries still join the
    /// ports of their child sheet.
    Global,
    /// Net labels stay on their sheet; ports join the sheet entries of the symbol above them.
    /// Power ports stay global.
    Hierarchical,
}

impl NetScope {
    pub fn parse(s: &str) -> Option<NetScope> {
        match s.trim().to_ascii_lowercase().replace([' ', '_', '-'], "").as_str() {
            "automatic" | "auto" => Some(NetScope::Automatic),
            "global" | "flat" => Some(NetScope::Global),
            "hierarchical" | "stricthierarchical" => Some(NetScope::Hierarchical),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            NetScope::Automatic => "Automatic",
            NetScope::Global => "Global",
            NetScope::Hierarchical => "Hierarchical",
        }
    }
}

/// The scope stored in the project (Automatic when unset or unreadable).
pub fn net_scope(project: &Project) -> NetScope {
    cf_model::param(&project.params, SCOPE_PARAM).and_then(NetScope::parse).unwrap_or_default()
}

/// `D[0..7]` -> D0..D7 (and `D[7..0]` -> D7..D0); a name without a range is itself.
pub fn expand(name: &str) -> Vec<String> {
    let range = name.find('[').and_then(|l| name[l..].find(']').map(|r| (l, l + r)));
    if let Some((l, r)) = range
        && let Some((a, b)) = name[l + 1..r].split_once("..")
        && let (Ok(a), Ok(b)) = (a.trim().parse::<i64>(), b.trim().parse::<i64>())
    {
        let (pre, post) = (&name[..l], &name[r + 1..]);
        let idx: Vec<i64> = if a <= b { (a..=b).collect() } else { (b..=a).rev().collect() };
        return idx.into_iter().map(|i| format!("{pre}{i}{post}")).collect();
    }
    vec![name.to_string()]
}

fn is_bus_name(name: &str) -> bool {
    expand(name).len() > 1 || (expand(name).first().is_some_and(|n| n != name))
}

fn on(p: Point, a: Point, b: Point) -> bool {
    distance_to_segment(p, a, b) < 1.0
}

/// Where a sheet entry meets the edge of its symbol (symbol `at` is the top left, Y up).
pub fn entry_point(ss: &SheetSymbol, e: &SheetEntry) -> Point {
    let (x, y) = (ss.at.x, ss.at.y);
    match e.side {
        Side::Left => pt(x, y - e.offset),
        Side::Right => pt(x + ss.size.x, y - e.offset),
        Side::Top => pt(x + e.offset, y),
        Side::Bottom => pt(x + e.offset, y - ss.size.y),
    }
}

/// The two ends where a port connects.
pub fn port_ends(p: &Port) -> [Point; 2] {
    if p.vertical { [p.at, pt(p.at.x, p.at.y + p.width)] } else { [p.at, pt(p.at.x + p.width, p.at.y)] }
}

/// The sheet a sheet symbol stands for: by file name, then file stem, then sheet name.
pub fn child_sheet(project: &Project, ss: &SheetSymbol) -> Option<usize> {
    let low = |s: &str| s.to_lowercase();
    let stem = |s: &str| low(s.rsplit_once('.').map_or(s, |x| x.0));
    project
        .sheets
        .iter()
        .position(|s| !ss.file.is_empty() && low(&s.file) == low(&ss.file))
        .or_else(|| project.sheets.iter().position(|s| !ss.file.is_empty() && stem(&s.file) == stem(&ss.file)))
        .or_else(|| project.sheets.iter().position(|s| !ss.name.is_empty() && low(&s.name) == low(&ss.name)))
}

fn group(uf: &mut Uf, global: &mut HashMap<(Strength, String), usize>, key: (Strength, String)) -> usize {
    *global.entry(key).or_insert_with(|| uf.add())
}

pub fn netlist(project: &Project) -> Netlist {
    let has_symbols = project.sheets.iter().any(|s| s.items.iter().any(|i| matches!(i.kind, Kind::SheetSymbol(_))));
    let hier = match net_scope(project) {
        NetScope::Automatic => has_symbols,
        NetScope::Global => false,
        NetScope::Hierarchical => true,
    };
    let label_key = |si: usize, text: &str| if hier { format!("{si}/{text}") } else { text.to_string() };
    let mut uf = Uf(vec![]);
    let mut pins: Vec<(usize, PinRef)> = vec![];
    let mut names: Vec<(usize, Strength, String)> = vec![];
    let mut global: HashMap<(Strength, String), usize> = HashMap::new();
    let mut warnings = vec![];
    // (sheet, name, node, touches a bus) for ports; entries carry the symbol's child sheet.
    let mut ports: Vec<(usize, String, usize, bool)> = vec![];
    let mut entries: Vec<(usize, usize, String, usize, bool)> = vec![]; // (sheet, child, name, node, on bus)
    let mut symbol_notes: Vec<(usize, String, Option<usize>)> = vec![];

    for (si, sheet) in project.sheets.iter().enumerate() {
        // Every connectable thing on this sheet: (node, kind of contact).
        let mut segs: Vec<(usize, Point, Point)> = vec![];
        let mut ends: Vec<(usize, Point)> = vec![]; // wire ends
        let mut points: Vec<(usize, Point)> = vec![]; // pin ends, labels, ports, power ports
        let mut junctions = vec![];
        let mut bsegs: Vec<(usize, Point, Point)> = vec![];
        let mut bends: Vec<(usize, Point)> = vec![];
        let mut sheet_ports: Vec<(usize, String, Vec<Point>)> = vec![];
        let mut sheet_entries: Vec<(usize, usize, String, Vec<Point>)> = vec![];
        for item in &sheet.items {
            match &item.kind {
                Kind::Wire { points: pts } => {
                    let n = uf.add();
                    for w in pts.windows(2) {
                        segs.push((n, w[0], w[1]));
                    }
                    if let (Some(a), Some(b)) = (pts.first(), pts.last()) {
                        ends.push((n, *a));
                        ends.push((n, *b));
                    }
                }
                Kind::Bus { points: pts } => {
                    let n = uf.add();
                    for w in pts.windows(2) {
                        bsegs.push((n, w[0], w[1]));
                    }
                    if let (Some(a), Some(b)) = (pts.first(), pts.last()) {
                        bends.push((n, *a));
                        bends.push((n, *b));
                    }
                }
                Kind::Junction { at } => junctions.push(*at),
                Kind::Component(c) => {
                    for pin in &c.symbol.pins {
                        if pin.part != 0 && pin.part != c.part {
                            continue;
                        }
                        let n = uf.add();
                        let at = c.placement.apply(pin.hot());
                        if pin.hidden {
                            // Hidden power pins join the net named after them, as in Altium.
                            let g = group(&mut uf, &mut global, (Strength::Power, pin.name.clone()));
                            uf.join(n, g);
                            names.push((n, Strength::Power, pin.name.clone()));
                        }
                        pins.push((n, PinRef { designator: c.designator.clone(), pin: pin.number.clone() }));
                        points.push((n, at));
                    }
                }
                Kind::NetLabel(l) => {
                    let n = uf.add();
                    names.push((n, Strength::Label, l.text.clone()));
                    let g = group(&mut uf, &mut global, (Strength::Label, label_key(si, &l.text)));
                    uf.join(n, g);
                    points.push((n, l.at));
                }
                Kind::PowerPort(p) => {
                    let n = uf.add();
                    names.push((n, Strength::Power, p.net.clone()));
                    let g = group(&mut uf, &mut global, (Strength::Power, p.net.clone()));
                    uf.join(n, g);
                    points.push((n, p.at));
                }
                Kind::Port(p) => {
                    let n = uf.add();
                    names.push((n, Strength::Port, p.name.clone()));
                    if !hier {
                        let g = group(&mut uf, &mut global, (Strength::Port, p.name.clone()));
                        uf.join(n, g);
                    }
                    let ends = port_ends(p);
                    points.extend(ends.iter().map(|e| (n, *e)));
                    sheet_ports.push((n, p.name.clone(), ends.to_vec()));
                }
                Kind::SheetSymbol(ss) => {
                    let child = child_sheet(project, ss).filter(|&c| c != si);
                    symbol_notes.push((si, ss.name.clone(), child));
                    for e in &ss.entries {
                        let n = uf.add();
                        names.push((n, Strength::Entry, e.name.clone()));
                        let at = entry_point(ss, e);
                        points.push((n, at));
                        if let Some(c) = child {
                            sheet_entries.push((n, c, e.name.clone(), vec![at]));
                        }
                    }
                }
                _ => {}
            }
        }
        // Wire ends landing on wires, and junctions on crossings.
        for &(n, e) in &ends {
            for &(m, a, b) in &segs {
                if n != m && on(e, a, b) {
                    uf.join(n, m);
                }
            }
        }
        for j in junctions {
            let hit: Vec<usize> = segs.iter().filter(|(_, a, b)| on(j, *a, *b)).map(|s| s.0).collect();
            for w in hit.windows(2) {
                uf.join(w[0], w[1]);
            }
        }
        // Buses join the same way, apart from wires.
        for &(n, e) in &bends {
            for &(m, a, b) in &bsegs {
                if n != m && on(e, a, b) {
                    uf.join(n, m);
                }
            }
        }
        // Pins, labels and ports onto wires, and onto each other.
        for &(n, p) in &points {
            for &(m, a, b) in &segs {
                if on(p, a, b) {
                    uf.join(n, m);
                }
            }
        }
        let mut by_point: HashMap<Point, usize> = HashMap::new();
        for &(n, p) in &points {
            match by_point.get(&p) {
                Some(&m) => uf.join(n, m),
                None => {
                    by_point.insert(p, n);
                }
            }
        }
        let on_bus = |pts: &[Point]| pts.iter().any(|p| bsegs.iter().any(|(_, a, b)| on(*p, *a, *b)));
        for (n, name, pts) in sheet_ports {
            ports.push((si, name, n, on_bus(&pts)));
        }
        for (n, c, name, pts) in sheet_entries {
            entries.push((si, c, name, n, on_bus(&pts)));
        }
    }

    // Hierarchy: a sheet entry is the port of the same name on the sheet below it. A bus entry
    // also joins each member net (D[0..7] -> D0..D7) of the two sheets.
    for (si, name, child) in &symbol_notes {
        if child.is_none() {
            warnings.push(format!("sheet symbol {name} on {}: no sheet to open (check its file name)", project.sheets[*si].name));
        }
    }
    for (si, child, name, node, on_bus) in &entries {
        let mut found = false;
        for (psi, pname, pnode, port_on_bus) in &ports {
            if psi != child || pname != name {
                continue;
            }
            found = true;
            uf.join(*node, *pnode);
            if is_bus_name(name) {
                if !(*on_bus && *port_on_bus) {
                    warnings.push(format!("bus {name} between {} and {} is not drawn on a bus at both ends", project.sheets[*si].name, project.sheets[*child].name));
                }
                for m in expand(name) {
                    let a = group(&mut uf, &mut global, (Strength::Label, label_key(*si, &m)));
                    let b = group(&mut uf, &mut global, (Strength::Label, label_key(*child, &m)));
                    uf.join(a, b);
                }
            }
        }
        if !found {
            warnings.push(format!("sheet entry {name} on {} has no port {name} on sheet {}", project.sheets[*si].name, project.sheets[*child].name));
        }
    }

    // Group pins and names by root.
    type Group = (BTreeSet<PinRef>, Vec<(Strength, String)>);
    let mut groups: BTreeMap<usize, Group> = BTreeMap::new();
    for (n, p) in pins {
        let r = uf.find(n);
        groups.entry(r).or_default().0.insert(p);
    }
    for (n, s, name) in names {
        let r = uf.find(n);
        groups.entry(r).or_default().1.push((s, name));
    }
    let mut nets = vec![];
    for (_, (pins, mut nm)) in groups {
        if pins.is_empty() {
            continue;
        }
        nm.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        nm.dedup();
        let name = match nm.first() {
            Some((_, n)) => {
                // Two different names from labels, power ports or ports are a conflict.
                let others: BTreeSet<&str> = nm.iter().filter(|x| x.0 > Strength::Entry && x.1 != *n).map(|x| x.1.as_str()).collect();
                if !others.is_empty() {
                    warnings.push(format!("net {n} also named {}", others.into_iter().collect::<Vec<_>>().join(", ")));
                }
                n.clone()
            }
            None if pins.len() < 2 => continue,
            None => {
                let first = pins.iter().next().unwrap();
                format!("Net{}_{}", first.designator, first.pin)
            }
        };
        nets.push(Net { name, pins: pins.into_iter().collect() });
    }
    nets.sort_by(|a, b| a.name.cmp(&b.name));
    // Two different groups can end up with one name (e.g. the same label on unjoined sheets
    // in a hierarchical design); merge them so names stay unique.
    let mut merged: Vec<Net> = vec![];
    for n in nets {
        match merged.last_mut() {
            Some(m) if m.name == n.name => {
                m.pins.extend(n.pins);
                m.pins.sort();
            }
            _ => merged.push(n),
        }
    }
    Netlist { nets: merged, warnings }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cf_model::geom::{Placement, mil, pt};
    use cf_model::sch::{self, PowerPort, PowerStyle};
    use cf_model::{Id, Project};

    fn place(sheet: &mut sch::Sheet, id: &str, designator: &str, at: (f64, f64), rotation: f64) {
        let part = cf_parts::Library::default().get(id).unwrap().clone();
        sheet.items.push(sch::Item {
            id: Id(sheet.items.len() as u64 + 1),
            origin: None,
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
            }),
        });
    }
    fn wire(sheet: &mut sch::Sheet, pts: &[(f64, f64)]) {
        let points = pts.iter().map(|p| pt(mil(p.0), mil(p.1))).collect();
        sheet.items.push(sch::Item { id: Id(sheet.items.len() as u64 + 1), origin: None, kind: Kind::Wire { points } });
    }
    fn power(sheet: &mut sch::Sheet, net: &str, at: (f64, f64)) {
        sheet.items.push(sch::Item {
            id: Id(sheet.items.len() as u64 + 1),
            origin: None,
            kind: Kind::PowerPort(PowerPort { at: pt(mil(at.0), mil(at.1)), net: net.into(), style: PowerStyle::Bar, angle: 90.0, show_net: true }),
        });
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
        p.sheets.push(s);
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
    fn crossing_wires_need_a_junction() {
        let mut p = Project::new("t");
        let mut s = sch::Sheet::default();
        place(&mut s, "RES-0603", "R1", (0.0, 0.0), 90.0); // ends (0,-200) (0,200)
        place(&mut s, "RES-0603", "R2", (0.0, 600.0), 0.0); // ends (-200,600) (200,600)
        wire(&mut s, &[(0.0, 200.0), (0.0, 800.0)]);
        wire(&mut s, &[(-200.0, 600.0), (-200.0, 500.0), (200.0, 500.0), (200.0, 600.0)]); // crosses x=0 at 500
        p.sheets.push(s.clone());
        assert_ne!(netlist(&p).net_of("R1", "2"), netlist(&p).net_of("R2", "1"));
        s.items.push(sch::Item { id: Id(99), origin: None, kind: Kind::Junction { at: pt(0, mil(500.0)) } });
        p.sheets[0] = s;
        let n = netlist(&p);
        assert_eq!(n.net_of("R1", "2"), n.net_of("R2", "1"));
        assert!(n.net_of("R1", "2").is_some());
    }
}
