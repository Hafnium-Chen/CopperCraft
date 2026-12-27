//! Net labels as KiCad's. Its plain label is text on the wire, as ours is, but names a net only on
//! its own sheet (`/SDA`). Its global label gives the net our name on every sheet, but is a box the
//! wire must not run through. So one label of each name on a sheet is global, where its box has
//! room, and the others are plain: KiCad joins the two by name and calls the net what we do.

use crate::fields::TEXT_MM;
use crate::util::quarter;
use coppercraft_connect::channels::Design;
use coppercraft_connect::{Netlist, PinRef, entry_point, port_ends};
use coppercraft_model::contact::ROUNDING;
use coppercraft_model::geom::{Point, Rect, distance_to_segment, mm, pt};
use coppercraft_model::sch::{Kind, Label, LabelRoom, PinType, Sheet, parse_overbar};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// How a net label is written.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Written {
    pub local: bool,
    pub at: Point,
    pub angle: f64,
}

/// The label as drawn: its angle says which way the text runs from its point.
pub fn as_drawn(l: &Label, local: bool) -> Written {
    let (angle, (x, _)) = l.readable();
    Written { local, at: l.at, angle: quarter(if x > 0.75 { angle + 180.0 } else { angle }) }
}

/// Names whose labels all stay global: those on a net with more than one name, and members of a
/// bus. KiCad picks one name for such a net and may not look for the others among plain labels.
pub fn entangled(design: &Design, nets: &Netlist) -> HashSet<String> {
    let mut on: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    let mut out: HashSet<String> = HashSet::new();
    let pins: HashMap<&PinRef, &str> = nets.nets.iter().flat_map(|n| n.pins.iter().map(|p| (p, n.name.as_str()))).collect();
    for (si, sheet) in design.project.sheets.iter().enumerate() {
        for i in &sheet.items {
            let name = match &i.kind {
                Kind::NetLabel(l) => &l.text,
                Kind::Port(p) => &p.name,
                Kind::PowerPort(p) => &p.net,
                Kind::Component(c) => {
                    for p in c.symbol.pins.iter().filter(|p| p.hidden && p.electrical == PinType::Power) {
                        if let Some(net) = pins.get(&PinRef { designator: c.designator.clone(), pin: p.number.clone() }) {
                            on.entry(net).or_default().insert(&p.name);
                        }
                    }
                    continue;
                }
                _ => continue,
            };
            let members = coppercraft_connect::expand(name);
            if members.len() > 1 {
                out.extend(members);
                out.insert(name.clone());
            }
            if let Some(net) = nets.items.get(&(si, i.id)) {
                on.entry(net).or_default().insert(name);
            }
        }
    }
    out.extend(on.into_values().filter(|names| names.len() > 1).flatten().map(str::to_string));
    out
}

/// The way from `a` to `b`, to the nearest quarter turn.
fn heading(a: Point, b: Point) -> f64 {
    let d = b - a;
    quarter((d.y as f64).atan2(d.x as f64).to_degrees())
}

/// The box KiCad draws round a global label.
fn flag(text: &str, at: Point, angle: f64) -> Rect {
    let long = mm(TEXT_MM * (0.95 * parse_overbar(text).0.chars().count() as f64 + 1.2));
    let half = mm(TEXT_MM * 0.8);
    Rect::new(at + pt(0, -half).rotated(angle), at + pt(long, half).rotated(angle))
}

/// Where a label's text or box is in KiCad, which draws a plain label a little above its wire (left
/// of an upright one).
fn area(text: &str, w: &Written) -> Rect {
    if !w.local {
        return flag(text, w.at, w.angle);
    }
    let long = flag(text, Point::default(), 0.0).max.x * if w.angle >= 180.0 { -1 } else { 1 };
    let (low, high) = (mm(TEXT_MM * 0.3), mm(TEXT_MM * 1.4));
    Rect::new(w.at + pt(0, low).rotated(w.angle % 180.0), w.at + pt(long, high).rotated(w.angle % 180.0))
}

/// A sheet while its labels are given places.
struct Places<'a> {
    sheet: &'a Sheet,
    room: LabelRoom,
    /// Each net label as it is written so far, by its place in the items.
    written: HashMap<usize, (&'a str, Written)>,
}

impl Places<'_> {
    fn wires(&self) -> impl Iterator<Item = &Vec<Point>> {
        self.sheet.items.iter().filter_map(|i| if let Kind::Wire { points, .. } | Kind::Bus { points, .. } = &i.kind { Some(points) } else { None })
    }

    /// The ways wires and pins leave `q`.
    fn taken(&self, q: Point) -> Vec<f64> {
        let near = |p: Point| p.distance(q) <= ROUNDING;
        let mut out: Vec<f64> = vec![];
        for w in self.wires().flat_map(|p| p.windows(2)).filter(|w| distance_to_segment(q, w[0], w[1]) <= ROUNDING) {
            out.extend(w.iter().filter(|&&p| !near(p)).map(|&p| heading(q, p)));
        }
        for c in self.sheet.items.iter().filter_map(|i| if let Kind::Component(c) = &i.kind { Some(c) } else { None }) {
            let pins = c.symbol.pins.iter().filter(|p| !p.hidden && (p.part == 0 || p.part == c.part) && p.length > 0);
            out.extend(pins.filter(|p| near(c.placement.apply(p.hot()))).map(|p| heading(q, c.placement.apply(p.at))));
        }
        out
    }

    /// Whether only the end of one wire is at `q`, so a label can be put there.
    fn free_end(&self, q: Point) -> bool {
        let near = |p: Point| p.distance(q) <= ROUNDING;
        self.taken(q).len() == 1
            && !self.sheet.items.iter().any(|i| match &i.kind {
                Kind::Component(c) => c.symbol.pins.iter().any(|p| near(c.placement.apply(p.hot()))),
                Kind::NetLabel(l) => near(l.at),
                Kind::PowerPort(p) => near(p.at),
                Kind::Port(p) => port_ends(p).into_iter().any(near),
                Kind::SheetSymbol(s) => s.entries.iter().any(|e| near(entry_point(s, e))),
                Kind::BusEntry { a, b } => near(*a) || near(*b),
                Kind::NoErc { at, .. } => near(*at),
                _ => false,
            })
    }

    /// Whether the box of label `ii`, written at `at`, is clear of everything else.
    fn clear(&self, ii: usize, text: &str, at: Point, angle: f64) -> bool {
        let mine = flag(text, at, angle);
        let inner = mine.inflate(-100_000);
        self.room.free(mine) && !self.written.iter().any(|(&k, (t, w))| k != ii && area(t, w).intersects(&inner))
    }

    /// Whether the box of another name's label is over `name` written as `plain`.
    fn boxed_over(&self, name: &str, plain: &Written) -> bool {
        let r = area(name, plain).inflate(-100_000);
        self.written.values().any(|(t, w)| *t != name && !w.local && flag(t, w.at, w.angle).intersects(&r))
    }

    /// The best place for label `ii` as a global one, and how good it is (less is better): where it
    /// is with the box off its wire, else a free end of the wire facing away, else standing on the
    /// wire at right angles, there or further along. Places with room for the box come first.
    fn global(&self, ii: usize, l: &Label) -> ((bool, usize), Written) {
        let own = as_drawn(l, false);
        let here = |angle: f64| Written { angle: quarter(angle), ..own };
        let taken = self.taken(l.at);
        let off = |w: &Written| !taken.contains(&w.angle);
        // Each with its rank, so the labels of one name can be compared too.
        let mut tries: Vec<(usize, Written)> = [own, here(0.0), here(180.0)].into_iter().filter(off).map(|w| (0, w)).collect();
        let wire = self.wires().find(|p| p.windows(2).any(|w| distance_to_segment(l.at, w[0], w[1]) <= ROUNDING));
        if let Some(points) = wire {
            for end in [points.first(), points.last()].into_iter().flatten().filter(|&&q| self.free_end(q)) {
                tries.push((1, Written { at: *end, angle: quarter(self.taken(*end)[0] + 180.0), ..own }));
            }
        }
        tries.extend([here(90.0), here(270.0)].into_iter().filter(off).map(|w| (2, w)));
        if let Some(w) = wire.and_then(|p| p.windows(2).find(|w| distance_to_segment(l.at, w[0], w[1]) <= ROUNDING)) {
            let along = pt(mm(TEXT_MM), 0).rotated(heading(w[0], w[1]));
            for k in 1..=8 {
                for at in [l.at + along * k, l.at - along * k] {
                    // Off the wire's own ends, where other things join it.
                    if distance_to_segment(at, w[0], w[1]) <= ROUNDING && w.iter().all(|p| p.distance(at) > ROUNDING) {
                        let taken = self.taken(at);
                        tries.extend([90.0, 270.0].map(|a| Written { at, ..here(a) }).into_iter().filter(|w| !taken.contains(&w.angle)).map(|w| (2 + k as usize, w)));
                    }
                }
            }
        }
        tries.into_iter().map(|(rank, w)| ((!self.clear(ii, &l.text, w.at, w.angle), rank), w)).min_by_key(|t| t.0).unwrap_or(((true, usize::MAX), own))
    }
}

/// How each net label of `sheet` is written, by its place in the items, where names reach every
/// sheet. `entangled` are the names whose labels all stay global.
pub fn place(sheet: &Sheet, entangled: &HashSet<String>) -> HashMap<usize, Written> {
    let mut by_name: BTreeMap<&str, Vec<(usize, &Label)>> = BTreeMap::new();
    let mut carried: HashSet<&str> = HashSet::new();
    for (ii, i) in sheet.items.iter().enumerate() {
        match &i.kind {
            Kind::NetLabel(l) => by_name.entry(&l.text).or_default().push((ii, l)),
            // These are global in KiCad too, so they give the net its name.
            Kind::Port(p) => { carried.insert(&p.name); }
            Kind::PowerPort(p) => { carried.insert(&p.net); }
            _ => {}
        }
    }
    let mut bare = sheet.clone();
    bare.items.retain(|i| !matches!(i.kind, Kind::NetLabel(_)));
    let mut places = Places { sheet, room: LabelRoom::new(&bare), written: HashMap::new() };
    places.written.extend(by_name.iter().flat_map(|(&name, labels)| labels.iter().map(move |&(ii, l)| (ii, (name, as_drawn(l, true))))));
    by_name.retain(|name, _| entangled.contains(*name) || !carried.contains(name));
    // Three times: a box has no room above a plain label's text but has above another box, so what is
    // clear goes first, and what never is clear is written last where it is least bad.
    for last in [false, false, true] {
        for (&name, labels) in &by_name {
            let all = entangled.contains(name);
            let mut best: Vec<_> = labels.iter().map(|&(ii, l)| {
                let ((blocked, rank), w) = places.global(ii, l);
                let under = !all && labels.iter().any(|&(k, l)| k != ii && places.boxed_over(name, &as_drawn(l, true)));
                ((usize::from(blocked) + usize::from(under), rank), ii, w)
            }).collect();
            if !all {
                best = best.into_iter().min_by_key(|b| b.0).into_iter().collect();
            }
            places.written.extend(labels.iter().map(|&(ii, l)| (ii, (name, as_drawn(l, true)))));
            places.written.extend(best.into_iter().filter(|b| last || b.0.0 == 0).map(|(_, ii, w)| (ii, (name, w))));
        }
    }
    places.written.into_iter().map(|(ii, (_, w))| (ii, w)).collect()
}
