//! The sheets as a variant builds them: which parts it leaves off, which it swaps for another, and
//! the values it changes. The sheet editor and the schematic PDF both draw from this.

use crate::channels::{Design, LeftOff, left_off};
use coppercraft_model::params::component_params;
use coppercraft_model::sch::{Component, Kind, LabelPlace, LabelRoom, Sheet, label_rect};
use coppercraft_model::geom::Rect;
use coppercraft_model::{Id, Param, Project, Variant, param};
use std::collections::{HashMap, HashSet};

/// How a variant changes one drawn part.
#[derive(Debug)]
pub struct Part {
    pub off: LeftOff,
    /// Another library part is fitted in its place, in some channel at least.
    pub alternate: bool,
    /// Its parameters as built, when that is the same in every channel.
    params: Option<Vec<Param>>,
    /// What the drawing cannot show by itself, to write beside the part ("R1.2: 4k7").
    pub note: String,
}

/// Every drawn part a variant changes, by sheet and item id.
#[derive(Debug, Default)]
pub struct Built(HashMap<(usize, Id), Part>);

/// A sheet drawn as built, with the box of each text the variant changes.
pub struct Drawn {
    pub sheet: Sheet,
    pub changed: Vec<Rect>,
}

impl Built {
    /// `v` is the variant by the designators of the sheets, and `off` says what is not fitted: the
    /// schematic PDF asks the board too.
    pub fn new(project: &Project, design: &Design, v: &Variant, off: impl Fn(&str) -> bool) -> Built {
        let changed: HashSet<&str> = v.overrides.iter().map(|(d, _)| d.as_str()).collect();
        let mut out = HashMap::new();
        for (si, sheet) in project.sheets.iter().enumerate() {
            for it in &sheet.items {
                let Kind::Component(c) = &it.kind else { continue };
                let mut names = design.designators(si, &c.designator);
                if names.is_empty() {
                    names.push(c.designator.clone());
                }
                let mark = left_off(&names, &off);
                // A part that is not fitted is only crossed out.
                let fitted: Vec<&String> = names.iter().filter(|n| !off(n)).collect();
                if mark == LeftOff::None && !fitted.iter().any(|n| changed.contains(n.as_str())) {
                    continue;
                }
                let part = Part { alternate: fitted.iter().any(|n| v.alternate(n).is_some()), params: None, note: String::new(), off: mark };
                out.insert((si, it.id), values(c, v, &fitted, part));
            }
        }
        Built(out)
    }

    pub fn part(&self, sheet: usize, id: Id) -> Option<&Part> {
        self.0.get(&(sheet, id))
    }

    /// `sheet`, which is sheet `si` as it is now or as a drag would leave it, with the values the
    /// variant gives its parts. `None` when it changes none.
    pub fn draw(&self, si: usize, sheet: &Sheet) -> Option<Drawn> {
        let new = |id| self.part(si, id).and_then(|p| p.params.as_ref());
        if !sheet.items.iter().any(|i| new(i.id).is_some()) {
            return None;
        }
        let mut drawn = sheet.clone();
        for it in &mut drawn.items {
            let Some(params) = new(it.id) else { continue };
            let alternate = self.part(si, it.id).is_some_and(|p| p.alternate);
            if let Kind::Component(c) = &mut it.kind {
                c.params.clone_from(params);
                if alternate {
                    let of = |name| param(params, name).unwrap_or_default().to_string();
                    (c.lib_ref, c.description) = (of("LibReference"), of("Description"));
                }
            }
        }
        let room = LabelRoom::new(&drawn);
        let changed = sheet.items.iter().zip(&drawn.items).filter(|(i, _)| new(i.id).is_some()).flat_map(|(was, is)| match (&was.kind, &is.kind) {
            (Kind::Component(a), Kind::Component(b)) => changed_texts(a, b, &room),
            _ => vec![],
        }).collect();
        Some(Drawn { sheet: drawn, changed })
    }
}

/// Give `part` the values of `c` in the channels `fitted`, or name them when they differ.
fn values(c: &Component, v: &Variant, fitted: &[&String], mut part: Part) -> Part {
    let mut each = fitted.iter().map(|n| {
        let mut params = c.params.clone();
        v.apply(n, &mut params);
        (n, params)
    });
    let Some((_, first)) = each.next() else { return part };
    if each.all(|(_, p)| p == first) {
        part.params = (first != c.params).then_some(first);
    } else {
        part.note = fitted.iter().filter_map(|n| Some(format!("{n}: {}", v.shown_value(n, &c.params)?))).collect::<Vec<_>>().join(", ");
    }
    part
}

fn changed_texts(was: &Component, is: &Component, room: &LabelRoom) -> Vec<Rect> {
    let comment = |c: &Component| room.labels(c).1.map(|l| (String::from("Comment"), l));
    let texts = |c: &Component| -> Vec<(String, LabelPlace)> { component_params(c).into_iter().chain(comment(c)).filter(|(_, l)| !l.text.is_empty()).collect() };
    let old = texts(was);
    texts(is).into_iter().filter(|(n, l)| !old.iter().any(|(m, o)| m == n && o.text == l.text)).map(|(_, l)| label_rect(&l)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::channels;
    use coppercraft_model::Shared;
    use coppercraft_model::sch::{Item, SheetSymbol, Symbol};

    fn part(id: u64, designator: &str) -> Shared<Item> {
        let c = Component {
            designator: designator.into(), part: 1, part_count: 1, placement: Default::default(), symbol: Symbol::default(), lib_ref: "RES".into(), description: "Resistor".into(),
            params: [("Value", "10k"), ("MPN", "INVENTED-10K")].map(|(n, v)| Param { name: n.into(), value: v.into() }).to_vec(),
            footprints: vec![], unique_id: String::new(), shown: None, attrs: Default::default(),
        };
        Item { id: Id(id), origin: None, style: Default::default(), kind: Kind::Component(c.into()) }.into()
    }

    fn symbol(id: u64, name: &str) -> Shared<Item> {
        Item { id: Id(id), origin: None, style: Default::default(), kind: Kind::SheetSymbol(SheetSymbol { name: name.into(), file: "Channel".into(), ..SheetSymbol::default() }.into()) }.into()
    }

    fn built(p: &Project, overrides: &[(&str, &str, &str)], off: &[&str]) -> Built {
        let v = Variant { name: "Lite".into(), overrides: overrides.iter().map(|(d, n, v)| (d.to_string(), Param { name: n.to_string(), value: v.to_string() })).collect(), ..Default::default() };
        Built::new(p, &channels::parts(p), &v, |d| off.contains(&d))
    }

    fn project() -> Project {
        let main = Sheet { name: "Main".into(), items: vec![symbol(1, "Repeat(Ch, 1, 2)"), part(2, "R9"), part(3, "R8")], ..Default::default() };
        let channel = Sheet { name: "Channel".into(), file: "Channel.ccsch".into(), items: vec![part(4, "R1")], ..Default::default() };
        Project { sheets: vec![main.into(), channel.into()], ..Default::default() }
    }

    #[test]
    fn a_changed_value_is_drawn_and_marked_and_the_rest_is_left_alone() {
        let p = project();
        let b = built(&p, &[("R9", "Value", "4k7")], &[]);
        let d = b.draw(0, &p.sheets[0]).unwrap();
        let Kind::Component(c) = &d.sheet.items[1].kind else { panic!() };
        assert_eq!((param(&c.params, "Value"), c.lib_ref.as_str(), d.changed.len()), (Some("4k7"), "RES", 1));
        assert_eq!(d.sheet.items[2], p.sheets[0].items[2]);
        assert!(!b.part(0, Id(2)).unwrap().alternate && b.part(0, Id(3)).is_none() && b.draw(1, &p.sheets[1]).is_none());
        // An order number is not drawn, so there is no text to mark.
        assert!(built(&p, &[("R9", "MPN", "INVENTED-X")], &[]).draw(0, &p.sheets[0]).unwrap().changed.is_empty());
    }

    #[test]
    fn an_alternate_is_drawn_as_the_other_part() {
        let p = project();
        let b = built(&p, &[("R9", "LibReference", "RES-ALT"), ("R9", "Value", "9k1")], &[]);
        assert!(b.part(0, Id(2)).unwrap().alternate);
        let d = b.draw(0, &p.sheets[0]).unwrap();
        let Kind::Component(c) = &d.sheet.items[1].kind else { panic!() };
        assert_eq!((c.lib_ref.as_str(), c.description.as_str(), param(&c.params, "MPN")), ("RES-ALT", "", Some("")));
        // Not fitted wins: it is crossed out, not marked as an alternate.
        let b = built(&p, &[("R9", "LibReference", "RES-ALT")], &["R9"]);
        let r9 = b.part(0, Id(2)).unwrap();
        assert!(r9.off == LeftOff::All && !r9.alternate && b.draw(0, &p.sheets[0]).is_none());
    }

    #[test]
    fn channels_that_differ_are_named_beside_the_one_drawing() {
        let p = project();
        let b = built(&p, &[("R1.2", "Value", "4k7")], &["R1.1"]);
        assert_eq!(b.part(1, Id(4)).unwrap().off, LeftOff::Some("R1.1".into()));
        let b = built(&p, &[("R1.2", "Value", "4k7")], &[]);
        assert_eq!(b.part(1, Id(4)).unwrap().note, "R1.2: 4k7");
        assert!(b.draw(1, &p.sheets[1]).is_none());
        let b = built(&p, &[("R1.1", "Value", "4k7"), ("R1.2", "Value", "4k7")], &[]);
        assert!(b.part(1, Id(4)).unwrap().note.is_empty() && b.draw(1, &p.sheets[1]).is_some());
        let b = built(&p, &[], &["R1.1", "R1.2"]);
        assert_eq!(b.part(1, Id(4)).unwrap().off, LeftOff::All);
    }
}
