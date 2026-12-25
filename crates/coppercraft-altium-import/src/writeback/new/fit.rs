//! Where the symbol of an alternate part goes. Altium draws an alternate from its library at the
//! place of the part itself, turned and mirrored as that is, and joins its pins to what is there. So
//! the symbol is moved in its library until each pin ends where the part's pin of that number does.

use super::{BTreeMap, Component, Placement, T};
use crate::library::{drawn, owned};
use coppercraft_altium::ole::Compound;
use coppercraft_altium::sch::{Record, SchDoc, SchLib};
use coppercraft_model::geom::{NM_PER_MIL, Point};
use coppercraft_model::sch::{Pin, Symbol};
use coppercraft_parts::Part;

/// The place of each part's units in the frame of its library symbol, by part and unit.
pub(super) type Places = BTreeMap<(String, u32), Placement>;

/// What the alternates of an export are held against.
#[derive(Default)]
pub(super) struct Fit {
    /// The parts of the sheets as they are written.
    sheets: Vec<Component>,
    /// The units of the symbols that the file of alternates has already.
    there: BTreeMap<String, Vec<Symbol>>,
    pub places: Places,
}

impl Fit {
    /// `files` are those of the export, and `was` is the file of alternates that is there.
    pub fn new(files: &[(String, Vec<u8>)], was: Option<&[u8]>) -> coppercraft_altium::Result<Fit> {
        let mut out = Fit::default();
        for (_, bytes) in files.iter().filter(|f| f.0.to_ascii_lowercase().ends_with(".schdoc")) {
            let doc = SchDoc::from_compound(Compound::from_bytes(bytes)?)?;
            let head = doc.objects().iter().find(|r| r.kind() == Some(T::Sheet));
            out.sheets.extend(drawn(doc.objects(), head, false).into_iter().flatten());
        }
        let lib = was.map(|b| SchLib::from_compound(Compound::from_bytes(b)?)).transpose()?;
        for (_, s) in lib.iter().flat_map(|l| &l.symbols) {
            let names = ["LIBREFERENCE", "DESIGNITEMID"].map(|k| s.records.first().and_then(|r: &Record| r.get_str(k)));
            for units in drawn(&owned(&s.records), None, true) {
                let units: Vec<Symbol> = units.into_iter().map(|c| c.symbol).collect();
                out.there.extend(names.iter().flatten().map(|n| (n.clone(), units.clone())));
            }
        }
        Ok(out)
    }

    /// The part a variant's line is about, with each of its units: by the end of its id path, or by
    /// its name when it has none.
    fn part(&self, path: &str, designator: &str) -> Vec<&Component> {
        let id = path.rsplit('\\').next().unwrap_or_default();
        let own = self.sheets.iter().find(|c| !id.is_empty() && c.unique_id == id);
        let name = own.map_or(designator, |c| &c.designator);
        self.sheets.iter().filter(|c| own.is_some_and(|o| std::ptr::eq(o, *c)) || c.designator == name && own.is_none_or(|o| o.part_count > 1)).collect()
    }

    /// Whether `alternate` can take the place of a part with every pin on the wire of the pin it
    /// replaces. Its symbol is then placed so.
    pub fn takes(&mut self, path: &str, designator: &str, alternate: &Part) -> bool {
        let mut new = Places::new();
        let units = self.part(path, designator);
        let there = self.there.get(&alternate.id);
        let count = there.map_or(alternate.unit_count(), |u| u.len() as u32);
        let mut fits = |c: &&Component| {
            let part = c.part.max(1);
            if count != c.part_count.max(1) {
                return false;
            }
            if let Some(units) = there {
                return units.get(part as usize - 1).is_some_and(|u| lands(&c.symbol.pins, &u.pins, Placement::default()));
            }
            let (key, pins) = ((alternate.id.clone(), part), alternate.unit(part).pins);
            // One symbol serves all the parts it is an alternate of.
            let place = match self.places.get(&key).or_else(|| new.get(&key)) {
                Some(p) => Some(*p).filter(|p| lands(&c.symbol.pins, &pins, *p)),
                None => place(&c.symbol.pins, &pins),
            };
            place.is_some_and(|p| {
                new.insert(key, p);
                true
            })
        };
        let all = !units.is_empty() && units.iter().all(&mut fits);
        if all {
            self.places.extend(new);
        }
        all
    }
}

/// The net a hidden pin joins. The library of the alternates holds none, so there it is the name.
fn net(p: &Pin) -> &str {
    p.hidden_net.as_deref().unwrap_or(&p.name)
}

/// Whether each pin of `new`, placed at `at`, ends where a pin of `own` with its number does, and no
/// pin of `own` is left over: its net would lose it. A hidden pin joins its net wherever it is. A
/// library counts in steps of 10 mil.
fn lands(own: &[Pin], new: &[Pin], at: Placement) -> bool {
    let on_grid = |p: Point| p.x % (10 * NM_PER_MIL) == 0 && p.y % (10 * NM_PER_MIL) == 0;
    let same = |p: &Pin, q: &Pin| p.number == q.number && p.hidden == q.hidden && if p.hidden { net(q) == p.name } else { at.apply(p.hot()) == q.hot() };
    let mut free: Vec<&Pin> = own.iter().collect();
    new.iter().all(|p| on_grid(at.apply(p.at)) && on_grid(at.apply(p.hot())) && free.iter().position(|q| same(p, q)).map(|k| free.swap_remove(k)).is_some()) && free.is_empty()
}

/// Where a symbol with the pins `new` goes in the frame of a part with the pins `own`: as it is
/// drawn if it can, then moved, turned, and mirrored last.
fn place(own: &[Pin], new: &[Pin]) -> Option<Placement> {
    let Some(first) = new.iter().find(|p| !p.hidden) else { return Some(Placement::default()).filter(|at| lands(own, new, *at)) };
    let turns = [false, true].into_iter().flat_map(|mirror| [0.0, 90.0, 180.0, 270.0].map(|rotation| Placement { at: Point::ZERO, rotation, mirror }));
    let mut all = turns.flat_map(|t| own.iter().filter(|q| q.number == first.number && !q.hidden).map(move |q| Placement { at: q.hot() - t.apply(first.hot()), ..t }));
    all.find(|at| lands(own, new, *at))
}
