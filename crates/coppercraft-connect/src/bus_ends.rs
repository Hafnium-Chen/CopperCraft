//! Buses on ports and sheet entries: which nets the members of `D[0..7]` are on a sheet.
//!
//! The bus drawn on the port or entry says it, not the name alone. Members go to those of the bus's
//! net label: by index when both have one name, otherwise by their place in the range. On a bus with
//! no such label, the ports and entries on it go to each other the same way. What cannot be matched
//! is said, and joins nothing.

use crate::spelling::{fold, same};
use crate::{MAX_BUS, Strength, Uf, at_mm, bus_range, expand};
use coppercraft_model::contact::Lines;
use coppercraft_model::geom::Point;
use coppercraft_model::sch::{Kind, Sheet};
use std::collections::{BTreeMap, HashMap, HashSet};

/// A port or sheet entry with a range name.
struct End<'a> {
    node: usize,
    at: Point,
    name: &'a str,
    what: &'static str,
}

/// A bus and what is on it.
#[derive(Default)]
struct Bus<'a> {
    /// The range names of its net labels, each once.
    labels: Vec<&'a str>,
    ends: Vec<End<'a>>,
    /// The net labels of the wires that enter it, each once.
    wires: Vec<&'a str>,
    /// It is on a harness entry too, which [`crate::harness_bus`] joins by the names on the sheet.
    harness: bool,
}

/// What a member of an end joins.
pub(crate) enum To {
    /// A net label of the sheet.
    Label(String),
    /// A member of another end: its node, and the place in its range.
    Member(usize, usize),
}

/// Something to say of an end, or of a bus.
pub(crate) struct Note {
    pub at: Point,
    /// The port or entry.
    pub node: usize,
    pub message: String,
}

/// What each member (an end's node, the place in its range) joins, and what could not be joined.
type Joined = (Vec<((usize, usize), To)>, Vec<Note>);

/// The members of `a` and `b` that are one net, by their places in the two ranges.
fn pairs(a: &str, b: &str) -> Vec<(usize, usize)> {
    let range = |n| bus_range(n).filter(|r| r.1.abs_diff(r.2) < MAX_BUS);
    let (Some(x), Some(y)) = (range(a), range(b)) else { return vec![] };
    let last = |r: (&str, i64, i64, &str)| r.1.abs_diff(r.2) as usize;
    if !one_name(a, b) {
        return if last(x) == last(y) { (0..=last(x)).map(|i| (i, i)).collect() } else { vec![] };
    }
    let index = |i: usize| if x.1 <= x.2 { x.1 + i as i64 } else { x.1 - i as i64 };
    (0..=last(x)).filter(|&i| (y.1.min(y.2)..=y.1.max(y.2)).contains(&index(i))).map(|i| (i, index(i).abs_diff(y.1) as usize)).collect()
}

/// Whether two ranges are of one name: `D[0..7]` and `D[8..15]`.
fn one_name(a: &str, b: &str) -> bool {
    matches!((bus_range(a), bus_range(b)), (Some(x), Some(y)) if same(x.0, y.0) && same(x.3, y.3))
}

fn add_once<'a>(list: &mut Vec<&'a str>, name: &'a str) {
    if !list.iter().any(|n| same(n, name)) {
        list.push(name);
    }
}

/// The joins on one sheet. `names` and `points` are the sheet's own, with their nodes; `harness`
/// are the nodes of its harness entries.
pub(crate) fn on_sheet(sheet: &Sheet, names: &[(usize, Strength, String, usize)], points: &[(usize, Point, bool)], [buses, wires]: [&Lines<usize>; 2], harness: &HashSet<usize>, uf: &mut Uf) -> Joined {
    let mut out: Joined = (vec![], vec![]);
    if !names.iter().any(|n| matches!(n.1, Strength::Port | Strength::Entry) && bus_range(&n.2).is_some()) {
        return out;
    }
    let mut bus_at = |p: Point| buses.joined(p, None).first().map(|b| uf.find(*b));
    let mut on: BTreeMap<usize, Bus> = BTreeMap::new();
    let mut at: HashMap<usize, (usize, Point)> = HashMap::new(); // the bus of each node on one, and where
    for &(n, p, _) in points {
        if let Some(bus) = bus_at(p) {
            at.entry(n).or_insert((bus, p));
            on.entry(bus).or_default().harness |= harness.contains(&n);
        }
    }
    // Wires on a bus, through a bus entry or by an end of their own.
    let mut entered: Vec<(usize, usize)> = vec![];
    for i in &sheet.items {
        let ends = match &i.kind {
            Kind::BusEntry { a, b } => vec![(*a, *b), (*b, *a)],
            Kind::Wire { points, .. } => [points.first(), points.last()].into_iter().flatten().map(|p| (*p, *p)).collect(),
            _ => continue,
        };
        for (p, q) in ends {
            if let Some(bus) = bus_at(p) {
                entered.extend(wires.joined(q, None).into_iter().map(|w| (w, bus)));
            }
        }
    }
    let mut buses_of: HashMap<usize, Vec<usize>> = HashMap::new(); // by the root of the wire
    for (w, bus) in entered {
        buses_of.entry(uf.find(w)).or_default().push(bus);
    }
    let mut apart = HashSet::new(); // the net labels on no bus: a bus with a net of that name has it
    for (n, strength, name, _) in names {
        let range = bus_range(name).is_some();
        match (strength, at.get(n)) {
            (Strength::Label, Some((bus, _))) if range => add_once(&mut on.entry(*bus).or_default().labels, name),
            (Strength::Port | Strength::Entry, Some(&(bus, at))) if range => {
                let what = if *strength == Strength::Port { "port" } else { "sheet entry" };
                on.entry(bus).or_default().ends.push(End { node: *n, at, name, what });
            }
            (Strength::Label, _) if !range => match buses_of.get(&uf.find(*n)) {
                Some(buses) => buses.iter().for_each(|bus| add_once(&mut on.entry(*bus).or_default().wires, name)),
                None => { apart.insert(fold(name)); }
            },
            _ => {}
        }
    }
    on.values().for_each(|bus| bus.join(&sheet.name, &apart, &mut out));
    out
}

impl Bus<'_> {
    fn join(&self, sheet: &str, apart: &HashSet<String>, (joined, notes): &mut Joined) {
        let wires: HashSet<String> = self.wires.iter().map(|w| fold(w)).collect();
        let mut used = HashSet::new();
        for (k, end) in self.ends.iter().enumerate() {
            let members = expand(end.name);
            if members.len() == 1 && members[0] == end.name {
                continue;
            }
            if self.harness {
                joined.extend(members.into_iter().enumerate().map(|(i, m)| ((end.node, i), To::Label(m))));
                continue;
            }
            let named: Vec<&str> = self.labels.iter().copied().filter(|l| one_name(l, end.name)).collect();
            let mut left: Vec<bool> = vec![true; members.len()];
            if self.labels.is_empty() || !named.is_empty() {
                for (i, m) in members.iter().enumerate().filter(|(_, m)| wires.contains(&fold(m)) || apart.contains(&fold(m))) {
                    left[i] = false;
                    used.insert(fold(m));
                    joined.push(((end.node, i), To::Label(m.clone())));
                }
            }
            let fits: Vec<&str> = if named.is_empty() { self.labels.iter().copied().filter(|l| !pairs(end.name, l).is_empty()).collect() } else { named };
            if fits.iter().all(|l| one_name(l, end.name)) || fits.len() == 1 {
                for l in &fits {
                    let nets = expand(l);
                    for (i, j) in pairs(end.name, l) {
                        left[i] = false;
                        joined.push(((end.node, i), To::Label(nets[j].clone())));
                    }
                }
            }
            let others: Vec<&str> = if self.labels.is_empty() {
                for (o, other) in self.ends.iter().enumerate().filter(|o| o.0 != k) {
                    for (i, j) in pairs(end.name, other.name) {
                        left[i] = false;
                        if o < k {
                            joined.push(((end.node, i), To::Member(other.node, j)));
                        }
                    }
                }
                self.ends.iter().filter(|o| o.node != end.node).map(|o| o.name).collect()
            } else {
                self.labels.clone()
            };
            let open: Vec<&str> = members.iter().zip(&left).filter(|m| *m.1).map(|m| m.0.as_str()).collect();
            if let (Some(first), Some(from), Some(to)) = (others.first(), open.first(), open.last()) {
                let which = if open.len() == members.len() { "none of its nets join".to_string() } else if open.len() == 1 { format!("{from} joins nothing") } else { format!("{} of its nets ({from} to {to}) join nothing", open.len()) };
                let why = if others.len() > 1 && fits.len() > 1 { format!("which has several names ({})", others.join(", ")) } else { format!("with {} of {} nets", others.join(" and "), expand(first).len()) };
                notes.push(Note { at: end.at, node: end.node, message: format!("{} {} at {} on {sheet} has {} nets and is on a bus {why}, so {which}", end.what, end.name, at_mm(end.at), members.len()) });
            }
        }
        // Wires on a bus that nothing names, of which no port or entry has the net.
        if let (true, false, Some(end)) = (self.labels.is_empty(), self.harness, self.ends.first())
            && let Some(wire) = self.wires.iter().find(|w| !used.contains(&fold(w)))
        {
            notes.push(Note { at: end.at, node: end.node, message: format!("the bus on {} {} at {} on {sheet} has no net label, so {wire} on it does not join {}", end.what, end.name, at_mm(end.at), end.name) });
        }
    }
}
