//! The stackups fabs publish and our own portable ones: what `pcb.stackup.presets` lists and the
//! Layer Stack Manager's picker shows. `stackups.txt` is written by docs/stackups/pack.py from
//! docs/stackups/stackups.json, which has the whole record of what was read and where.
//!
//! One line each, its fields separated by tabs:
//! - `read DATE`, `link URL` and `note TEXT`; stackups refer to links and notes by number;
//! - `any ID NAME NOMINAL ROWS PURPOSE IMPEDANCE FABS`: a portable stackup, with the fabs' builds
//!   that match it and each one's largest ply difference in percent;
//! - `fab NAME NOTE`: the stackups after it are this fab's;
//! - `STATUS ID NAME NOMINAL ROWS MASK LINK NOTE`: a published one.
//!
//! Rows go top to bottom, in um: `c35` is copper (`c43.18/1` when its weight in ounces is not the
//! nearest half), `k1065/4.6` a core with its Dk, `p99.4/4.1/3313` a prepreg with its glass, and
//! `p..+p..` plies of different glass on top of each other. `~` after a Dk says the fab does not
//! give it and it is assumed. `=` at the end: the rest is the same rows upwards from the middle one.

use coppercraft_model::geom::Coord;
use coppercraft_model::impedance::{self as imp, ImpedanceProfile, ProfileLayer};
use coppercraft_model::pcb::{Layer, LayerStack, Ply, StackKind, StackLayer};
use std::sync::OnceLock;

/// What a fab charges or asks for a stackup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Status {
    /// Ours: close to what several fabs publish.
    Portable,
    /// What the fab builds unless told otherwise.
    Default,
    /// At no extra cost.
    Standard,
    /// Has to be asked for.
    Option,
    /// Costs extra.
    Paid,
    /// Nothing published confirms it.
    Unsourced,
}

impl Status {
    pub fn text(self) -> &'static str {
        match self {
            Status::Portable => "Any fab",
            Status::Default => "Fab default",
            Status::Standard => "Standard",
            Status::Option => "Ask the fab",
            Status::Paid => "Extra cost",
            Status::Unsourced => "No source",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Row {
    Copper { thickness: Coord, oz: f64 },
    /// `sub` counts plies of different glass in one prepreg from 1; 0 for a dielectric of its own.
    Dielectric { ply: Ply, thickness: Coord, dk: f64, assumed: bool, glass: &'static str, sub: usize },
}

#[derive(Debug)]
pub struct Stackup {
    pub id: &'static str,
    pub name: &'static str,
    /// The fab's name; none for one of no particular fab.
    pub fab: Option<&'static str>,
    pub status: Status,
    /// The thickness it is sold as.
    pub nominal: Coord,
    pub rows: Vec<Row>,
    pub mask: Option<Coord>,
    pub mask_dk: Option<f64>,
    /// The page the numbers were read from; empty when there is none.
    pub source: &'static str,
    pub note: &'static str,
    pub purpose: &'static str,
    pub impedance: &'static str,
    /// Published builds close to a portable one: the id, and the largest ply difference in percent.
    pub made_by: Vec<(&'static str, f64)>,
}

/// What a fab's page says about all its stackups.
#[derive(Debug)]
pub struct Fab {
    pub name: &'static str,
    pub note: &'static str,
}

#[derive(Debug)]
pub struct Catalogue {
    /// The day the pages were read, `2026-12-24`.
    pub read: &'static str,
    pub fabs: Vec<Fab>,
    pub stackups: Vec<Stackup>,
}

/// Every stackup, read from the built-in table the first time it is asked for.
pub fn catalogue() -> &'static Catalogue {
    static ALL: OnceLock<Catalogue> = OnceLock::new();
    ALL.get_or_init(|| parse(include_str!("stackups.txt")))
}

fn um(s: &str) -> Option<Coord> {
    s.parse::<f64>().ok().map(|v| (v * 1000.0).round() as Coord)
}

fn row(s: &'static str, sub: usize) -> Option<Row> {
    let (kind, rest) = s.split_at_checked(1)?;
    let mut f = rest.split('/');
    let thickness = um(f.next()?)?;
    if kind == "c" {
        let oz = f.next().map_or(Some((thickness as f64 / 17_500.0).round() / 2.0), |o| o.parse().ok())?;
        return Some(Row::Copper { thickness, oz });
    }
    let dk = f.next()?;
    let ply = if kind == "k" { Ply::Core } else { Ply::Prepreg };
    Some(Row::Dielectric { ply, thickness, dk: dk.trim_end_matches('~').parse().ok()?, assumed: dk.ends_with('~'), glass: f.next().unwrap_or(""), sub })
}

/// `p127/4.16/2116+p96.4/4.1/2313` as its two plies. Glass has `+` too, never followed by `p`.
fn plies(mut g: &'static str) -> Vec<&'static str> {
    let mut out = vec![];
    while let Some(i) = g.find("+p") {
        out.push(&g[..i]);
        g = &g[i + 1..];
    }
    out.push(g);
    out
}

fn rows(s: &'static str) -> Vec<Row> {
    let mirrored = s.ends_with('=');
    let mut groups: Vec<Vec<&'static str>> = s.trim_end_matches([' ', '=']).split(' ').map(plies).collect();
    if mirrored {
        let up: Vec<_> = groups.iter().rev().skip(1).map(|g| g.iter().rev().copied().collect()).collect();
        groups.extend(up);
    }
    groups.iter().flat_map(|g| g.iter().enumerate().filter_map(|(i, x)| row(x, if g.len() > 1 { i + 1 } else { 0 }))).collect()
}

fn parse(text: &'static str) -> Catalogue {
    let mut c = Catalogue { read: "", fabs: vec![], stackups: vec![] };
    let (mut links, mut notes) = (vec![], vec![]);
    for line in text.lines() {
        let f: Vec<&'static str> = line.split('\t').collect();
        let at = |i: usize| f.get(i).copied().unwrap_or("");
        let from = |list: &[&'static str], i: usize| at(i).parse::<usize>().ok().and_then(|n| list.get(n).copied()).unwrap_or("");
        let status = match f[0] {
            "read" => { c.read = at(1); continue }
            "link" => { links.push(at(1)); continue }
            "note" => { notes.push(at(1)); continue }
            "fab" => { c.fabs.push(Fab { name: at(1), note: at(2) }); continue }
            "any" => Status::Portable,
            "default" => Status::Default,
            "option" => Status::Option,
            "paid" => Status::Paid,
            "unsourced" => Status::Unsourced,
            _ => Status::Standard,
        };
        let ours = status == Status::Portable;
        let (mask, mask_dk) = if ours { ("", "") } else { at(5).split_once('/').unwrap_or(("", "")) };
        c.stackups.push(Stackup {
            id: at(1),
            name: at(2),
            fab: c.fabs.last().map(|x| x.name),
            status,
            nominal: um(at(3)).unwrap_or(0),
            rows: rows(at(4)),
            mask: um(mask),
            mask_dk: mask_dk.parse().ok().filter(|dk| *dk > 0.0),
            source: if ours { "" } else { from(&links, 6) },
            note: if ours { "" } else { from(&notes, 7) },
            purpose: if ours { at(5) } else { "" },
            impedance: if ours { at(6) } else { "" },
            made_by: if ours { at(7).split(' ').filter_map(|m| m.split_once('/')).filter_map(|(id, d)| Some((id, d.parse().ok()?))).collect() } else { vec![] },
        });
    }
    c
}

/// A name without case and punctuation, for comparing what people type.
pub fn key(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase()
}

/// The presets of versions before the catalogue: a prefix that picked one of them still does.
const OLD: [&str; 5] = ["JLC 2-layer 1.6mm", "JLC04161H-7628", "JLC04161H-3313", "JLC06161H-2116", "Generic 4-layer 1.6mm"];

/// The stackup with this id or name, case and punctuation ignored, with or without the fab in
/// front; a prefix is enough when only one starts with it. Otherwise the ones it could be.
pub fn find(name: &str) -> Result<&'static Stackup, Vec<&'static Stackup>> {
    let all = &catalogue().stackups;
    let k = key(name);
    if k.is_empty() {
        return Err(vec![]);
    }
    let old = |s: &&Stackup| OLD.contains(&s.name);
    let full = |s: &Stackup| key(&format!("{}{}", s.fab.unwrap_or(""), s.name));
    let tries: [&dyn Fn(&&'static Stackup) -> bool; 4] = [
        &|s| key(s.id) == k,
        &|s| key(s.name) == k || full(s) == k,
        &|s| old(s) && key(s.name).starts_with(&k),
        &|s| key(s.id).starts_with(&k) || key(s.name).starts_with(&k) || full(s).starts_with(&k),
    ];
    for t in tries {
        let hits: Vec<&'static Stackup> = all.iter().filter(|s| t(s)).collect();
        match hits.as_slice() {
            [] => {}
            [s] => return Ok(s),
            _ => return Err(hits),
        }
    }
    Err(vec![])
}

/// What a picker narrows the list by. Everything left out matches all.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Filter {
    /// A fab's name, or `any` for the portable ones.
    pub fab: Option<String>,
    /// Copper layers, from and to.
    pub layers: Option<(usize, usize)>,
    /// The nominal board thickness, within 0.05 mm (0.062 in counts as 1.6 mm).
    pub thickness: Option<Coord>,
    /// Outer copper, oz.
    pub outer: Option<f64>,
    /// Words that must all be in the name, fab, glass, purpose, cost or thickness.
    pub search: String,
}

impl Filter {
    pub fn matches(&self, s: &Stackup) -> bool {
        self.fab.as_ref().is_none_or(|f| s.fab.map_or("any".into(), key) == key(f))
            && self.layers.is_none_or(|(lo, hi)| (lo..=hi).contains(&s.copper()))
            && self.thickness.is_none_or(|t| (s.nominal - t).abs() <= 50_000)
            && self.outer.is_none_or(|o| (s.outer_oz() - o).abs() < 0.01)
            && s.has_words(&self.search)
    }

    /// The matching stackups: a fab's default first, then by what they cost.
    pub fn list(&self) -> Vec<&'static Stackup> {
        let mut v: Vec<&Stackup> = catalogue().stackups.iter().filter(|s| self.matches(s)).collect();
        v.sort_by_key(|s| s.status);
        v
    }
}

/// Track widths on one layer, nm: 50 ohm, and 90 and 100 ohm pairs with a 0.15 mm gap.
pub type Widths = [Option<Coord>; 3];

/// The impedance targets [`Stackup::widths`] solves, and whether each is a pair.
pub const TARGETS: [(f64, bool); 3] = [(50.0, false), (90.0, true), (100.0, true)];

impl Stackup {
    pub fn copper(&self) -> usize {
        self.rows.iter().filter(|r| matches!(r, Row::Copper { .. })).count()
    }

    pub fn outer_oz(&self) -> f64 {
        self.rows.iter().find_map(|r| if let Row::Copper { oz, .. } = r { Some(*oz) } else { None }).unwrap_or(0.0)
    }

    /// Copper and dielectrics, without solder mask.
    pub fn thickness(&self) -> Coord {
        self.rows.iter().map(|r| match r { Row::Copper { thickness, .. } | Row::Dielectric { thickness, .. } => *thickness }).sum()
    }

    pub fn dielectrics(&self) -> impl Iterator<Item = &Row> {
        self.rows.iter().filter(|r| matches!(r, Row::Dielectric { .. }))
    }

    /// Which dielectrics, counted from the top, have a Dk the fab does not give.
    pub fn assumed(&self) -> Vec<usize> {
        self.dielectrics().enumerate().filter(|(_, r)| matches!(r, Row::Dielectric { assumed: true, .. })).map(|(i, _)| i).collect()
    }

    /// The fab in front of the name, where that is not in the name already.
    pub fn title(&self) -> String {
        match self.fab {
            Some(f) if self.status != Status::Unsourced => format!("{f} {}", self.name),
            _ => self.name.into(),
        }
    }

    fn has_words(&self, search: &str) -> bool {
        if search.trim().is_empty() {
            return true;
        }
        let glass: Vec<&str> = self.dielectrics().filter_map(|r| if let Row::Dielectric { glass, .. } = r { Some(*glass) } else { None }).collect();
        let text = format!("{} {} {} {} {} {} mm {} layers", self.id, self.title(), self.purpose, self.status.text(), glass.join(" "), self.nominal as f64 / 1e6, self.copper()).to_lowercase();
        search.to_lowercase().split_whitespace().all(|w| text.contains(w))
    }

    /// The dielectric rows and copper of this stackup, named: `Core 1`, `Prepreg 2`, and
    /// `Prepreg 1a`, `Prepreg 1b` for plies of different glass. `copper` gives each copper layer's
    /// name and kind, top to bottom.
    pub fn stack(&self, copper: impl Fn(usize) -> (String, StackKind)) -> LayerStack {
        let (mut cu, mut cores, mut prepregs) = (0, 0, 0);
        let layers = self.rows.iter().map(|r| match *r {
            Row::Copper { thickness, .. } => {
                let (name, kind) = copper(cu);
                cu += 1;
                StackLayer { layer: Some(Layer::Copper(cu as u8 - 1)), name, kind, thickness, material: "Copper".into(), dielectric_constant: None, ply: None, altium: None }
            }
            Row::Dielectric { ply, thickness, dk, glass, sub, .. } => {
                let n = if ply == Ply::Core { &mut cores } else { &mut prepregs };
                *n += usize::from(sub < 2);
                let letter = if sub > 0 { char::from(b'a' + (sub - 1).min(25) as u8).to_string() } else { String::new() };
                let (name, material) = match ply {
                    Ply::Core if self.copper() == 2 => ("Core".to_string(), "FR-4 core".to_string()),
                    Ply::Core => (format!("Core {n}"), "FR-4 core".to_string()),
                    Ply::Prepreg => (format!("Prepreg {n}{letter}"), format!("{} prepreg", if glass.is_empty() { "FR-4".into() } else { glass.replace('x', " x ").replace('+', " + ") })),
                };
                StackLayer { layer: None, name, kind: StackKind::Dielectric, thickness, material, dielectric_constant: Some(dk), ply: Some(ply), altium: None }
            }
        });
        LayerStack { layers: layers.collect() }
    }

    /// The copper layers that are planes when widths are worked out: the usual ones for up to 8
    /// layers, and above that the ones next to the outside.
    pub fn planes(&self) -> Vec<usize> {
        match self.copper() {
            2 => vec![],
            4 => vec![1, 2],
            6 => vec![1, 4],
            8 => vec![1, 3, 4, 6],
            n => vec![1, n - 2],
        }
    }

    /// The copper layers that copper layer `i` refers to: the rule of every impedance profile, for
    /// [`Self::planes`].
    fn references(&self, i: usize) -> [Option<usize>; 2] {
        let planes = self.planes();
        let stack = self.stack(|k| (String::new(), if planes.contains(&k) && k != i { StackKind::Plane } else { StackKind::Signal }));
        let row = stack.layers.iter().position(|l| l.layer == Some(Layer::Copper(i as u8))).unwrap_or(0);
        let index = |l: Option<Layer>| l.and_then(|l| if let Layer::Copper(k) = l { Some(k as usize) } else { None });
        let (top, bottom) = imp::default_refs(&stack, row);
        [index(top), index(bottom)]
    }

    /// Whether the widths on copper layer `i` rest on an assumed Dk.
    pub fn guessed(&self, i: usize) -> bool {
        let [top, bottom] = self.references(i);
        let mut cu = 0;
        self.rows.iter().any(|r| match r {
            Row::Copper { .. } => { cu += 1; false }
            // Below copper layer `cu - 1`.
            Row::Dielectric { assumed, .. } => *assumed && cu > top.unwrap_or(i) && cu <= bottom.unwrap_or(i),
        })
    }

    /// The first dielectrics, from the outer copper to the layer under it, and whether they are
    /// all prepreg.
    pub fn first_gap(&self) -> (Coord, bool) {
        let gap = self.rows[1..].iter().map_while(|r| if let Row::Dielectric { thickness, ply, .. } = r { Some((*thickness, *ply == Ply::Prepreg)) } else { None });
        gap.fold((0, true), |a, g| (a.0 + g.0, a.1 && g.1))
    }

    /// Track widths for [`TARGETS`] on copper layer `i` (from 0), bare copper, between the nearest
    /// [`Self::planes`]; on 2 layers the other side is the plane.
    pub fn widths(&self, i: usize) -> Widths {
        let [top_ref, bottom_ref] = self.references(i).map(|r| r.map(|k| Layer::Copper(k as u8)));
        let stack = self.stack(|k| (String::new(), if k == i { StackKind::Signal } else { StackKind::Plane }));
        let set = ProfileLayer { layer: Layer::Copper(i as u8), off: false, top_ref, bottom_ref };
        TARGETS.map(|(target, differential)| {
            let p = ImpedanceProfile { target, differential, layers: vec![set.clone()], ..Default::default() };
            imp::solve(&stack, &p).into_iter().find_map(|r| r.ok()).map(|r| r.width)
        })
    }

    /// The first inner signal layer, where one lies between planes that are worked out.
    pub fn inner(&self) -> Option<usize> {
        matches!(self.copper(), 6 | 8).then_some(2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_stackup_reads_and_has_its_source_or_says_it_has_none() {
        let c = catalogue();
        assert!(c.stackups.len() > 370 && c.fabs.len() == 10, "{} from {}", c.stackups.len(), c.fabs.len());
        let mut ids = std::collections::HashSet::new();
        for s in &c.stackups {
            assert!(ids.insert(s.id), "{} twice", s.id);
            assert!(s.copper() >= 2 && s.copper() % 2 == 0 && matches!(s.rows[0], Row::Copper { .. }) && matches!(s.rows.last(), Some(Row::Copper { .. })), "{}", s.id);
            assert_eq!(s.dielectrics().count(), s.stack(|_| (String::new(), StackKind::Signal)).layers.len() - s.copper(), "{}", s.id);
            // The plies come near what it is sold as; plating and mask are left out, so thin ones are further off.
            assert!((s.thickness() - s.nominal).abs() <= 200_000, "{} {} {}", s.id, s.thickness(), s.nominal);
            assert_eq!(s.source.starts_with("https://"), !matches!(s.status, Status::Portable | Status::Unsourced), "{}", s.id);
            if matches!(s.status, Status::Portable | Status::Unsourced) {
                assert_eq!(s.assumed().len(), s.dielectrics().count(), "{}", s.id);
            }
            for (id, _) in &s.made_by {
                assert!(c.stackups.iter().any(|x| x.id == *id), "{id}");
            }
        }
    }

    #[test]
    fn plies_of_different_glass_are_rows_of_their_own_and_mirror() {
        let s = find("JLC06161H-2116").unwrap();
        let names: Vec<(String, Coord, Option<f64>, String)> = s.stack(|_| ("Cu".into(), StackKind::Signal)).layers.into_iter().filter(|l| l.kind == StackKind::Dielectric).map(|l| (l.name, l.thickness, l.dielectric_constant, l.material)).collect();
        let want = [("Prepreg 1a", 127_000, 4.16, "2116 prepreg"), ("Prepreg 1b", 96_400, 4.1, "2313 prepreg"), ("Core 1", 300_000, 4.6, "FR-4 core"), ("Prepreg 2", 416_800, 4.4, "2 x 7628 prepreg"), ("Core 2", 300_000, 4.6, "FR-4 core"), ("Prepreg 3a", 96_400, 4.1, "2313 prepreg"), ("Prepreg 3b", 127_000, 4.16, "2116 prepreg")];
        assert_eq!(names, want.map(|(n, t, dk, m)| (n.to_string(), t, Some(dk), m.to_string())));
        assert_eq!(s.assumed(), [1, 5], "JLCPCB gives no Dk for 2313");
    }

    #[test]
    fn names_and_filters_find_stackups() {
        for old in OLD {
            assert_eq!(find(old).unwrap().name, old);
        }
        assert_eq!(find("JLC06").unwrap().name, "JLC06161H-2116");
        assert_eq!(find("jlcpcb jlc04161h 1080").unwrap().id, "jlcpcb-jlc04161h-1080");
        assert_eq!(find("everyday").unwrap().id, "portable-4l-1.6");
        assert!(find("JLC04").unwrap_err().len() == 2 && find("acme").unwrap_err().is_empty());
        let list = Filter { fab: Some("JLCPCB".into()), layers: Some((6, 6)), ..Default::default() }.list();
        assert_eq!((list[0].status, list.last().unwrap().status), (Status::Default, Status::Paid));
        assert!(list.iter().all(|s| s.copper() == 6 && s.fab == Some("JLCPCB")));
        let list = Filter { fab: Some("any".into()), search: "usb".into(), ..Default::default() }.list();
        assert_eq!(list.iter().map(|s| s.id).collect::<Vec<_>>(), ["portable-4l-1.6-thin"]);
        let inch = Filter { thickness: Some(1_600_000), search: "bittele".into(), ..Default::default() }.list();
        assert_eq!(inch.len(), 5, "0.062 in is 1.6 mm");
    }

    #[test]
    fn widths_are_the_ones_the_research_recorded() {
        let near = |got: Widths, want: [Coord; 3]| got.iter().zip(want).all(|(g, w)| (g.unwrap() - w).abs() <= 200);
        let s = find("jlcpcb-jlc06161h-3313").unwrap();
        assert!(near(s.widths(0), [175_200, 166_700, 132_700]), "{:?}", s.widths(0));
        assert!(near(s.widths(2), [509_300, 217_300, 148_800]), "{:?}", s.widths(2));
        assert!(!s.guessed(0) && !s.guessed(2));
        let s = find("JLC06161H-2116").unwrap();
        assert!(s.guessed(0) && !s.guessed(2), "the 2313 is only under the outer layers");
        assert_eq!(s.first_gap(), (223_400, true));
        assert!(near(find("everyday").unwrap().widths(0), [354_300, 273_000, 210_900]));
    }
}
