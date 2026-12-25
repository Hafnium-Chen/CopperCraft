//! Capital letters in net names. Altium's documentation: "net names defined by net identifiers are
//! case-insensitive", so net labels `abc` and `ABC` are one net where the scope lets them join.

use crate::Strength;
use coppercraft_model::Project;
use coppercraft_model::sch::Kind;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

/// A name as names are joined: without regard to capital letters.
pub fn fold(name: &str) -> String {
    name.to_lowercase()
}

/// Whether two names are one name to the netlist.
pub fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b) || !(a.is_ascii() && b.is_ascii()) && fold(a) == fold(b)
}

/// What is said of one name written two ways.
pub(crate) fn said(name: &str, others: &[&str]) -> String {
    format!("{name} is also spelled {}; capital letters make no difference in a net name, so they are one net", others.join(", "))
}

/// A warning for each name among `names`, strongest first, that is spelled more than one way.
pub(crate) fn mixed(names: &[(Strength, &str, usize)]) -> Vec<String> {
    let mut by: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for (_, name, _) in names {
        let ways = by.entry(fold(name)).or_default();
        if !ways.contains(name) {
            ways.push(name);
        }
    }
    by.values().filter(|w| w.len() > 1).map(|w| said(w[0], &w[1..])).collect()
}

/// The names one object of a sheet joins nets by.
fn names_of(kind: &mut Kind) -> Vec<&mut String> {
    match kind {
        Kind::NetLabel(l) => vec![&mut l.text],
        Kind::PowerPort(p) => vec![&mut p.net],
        Kind::Port(p) => vec![&mut p.name],
        Kind::SheetSymbol(s) => s.entries.iter_mut().map(|e| &mut e.name).collect(),
        _ => vec![],
    }
}

/// The project with each name spelled one way, for a program that tells `clk` from `CLK`: as a
/// hidden pin has it, since a pin's name stays, else as the first by the alphabet.
pub fn one_way(project: &Project) -> Cow<'_, Project> {
    let mut ways: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut pins: BTreeMap<String, String> = BTreeMap::new();
    for item in project.sheets.iter().flat_map(|s| &s.items) {
        match &item.kind {
            Kind::Component(c) => pins.extend(c.symbol.pins.iter().filter_map(|p| p.power_net()).map(|n| (fold(n), n.to_string()))),
            Kind::NetLabel(_) | Kind::PowerPort(_) | Kind::Port(_) | Kind::SheetSymbol(_) => {
                for name in names_of(&mut item.kind.clone()) {
                    ways.entry(fold(name)).or_default().insert(std::mem::take(name));
                }
            }
            _ => {}
        }
    }
    let chosen: BTreeMap<String, String> = ways.into_iter().filter_map(|(key, ways)| {
        let name = pins.get(&key).or(ways.first())?.clone();
        (ways.len() > 1 || !ways.contains(&name)).then_some((key, name))
    }).collect();
    if chosen.is_empty() {
        return Cow::Borrowed(project);
    }
    let mut p = project.clone();
    for item in p.sheets.iter_mut().flat_map(|s| &mut s.items) {
        for name in names_of(&mut item.kind) {
            if let Some(one) = chosen.get(&fold(name)) {
                name.clone_from(one);
            }
        }
    }
    Cow::Owned(p)
}
