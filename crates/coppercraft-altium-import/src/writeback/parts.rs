//! Parts deleted here, or given another footprint, in the Altium file they came from.

use super::{copper::Known, part_texts::shows, set_bool};
use coppercraft_altium::pcb::{Data, PcbDoc, Primitive};
use coppercraft_model::pcb::{Board, Component, Item, Kind};
use std::collections::{BTreeMap, BTreeSet};

/// Every stream of things a component can own.
const OWNED: [&str; 10] = ["Tracks6", "Arcs6", "Vias6", "Pads6", "Fills6", "Texts6", "Regions6", "ShapeBasedRegions6", "ComponentBodies6", "ShapeBasedComponentBodies6"];

/// The record `c` has in `file`.
pub(super) fn index(c: &Component, file: &str) -> Option<u32> {
    c.origin.as_ref().filter(|o| o.file == file && o.stream == "Components6").map(|o| o.index)
}

/// The new parts of `board` that took the place of a deleted one of the same name, each now that
/// part with another footprint: its record keeps its unique id and its link to the schematic.
/// `None` when there are none.
pub(super) fn adopted(board: &Board, reference: &Board, file: &str) -> Option<Board> {
    let kept: BTreeSet<u32> = board.components.iter().filter_map(|c| index(c, file)).collect();
    let mut lost: BTreeMap<&str, &Component> = reference.components.iter().filter(|c| index(c, file).is_some_and(|i| !kept.contains(&i))).map(|c| (c.designator.as_str(), &**c)).collect();
    let places: Vec<_> = board.components.iter().enumerate().filter(|(_, c)| c.origin.is_none()).filter_map(|(k, c)| Some((k, lost.remove(c.designator.as_str())?.origin.clone()))).collect();
    if places.is_empty() {
        return None;
    }
    let mut out = board.clone();
    for (k, origin) in places {
        out.components[k].origin = origin;
    }
    Some(out)
}

/// Whether `now` has another footprint than `was`, the same part in the file: nothing but its
/// texts is from there.
pub(super) fn swapped(now: &Component, was: &Component) -> bool {
    fn drawn(c: &Component) -> impl Iterator<Item = &Item> {
        c.footprint.items.iter().filter(|i| !matches!(i.kind, Kind::Text(_)))
    }
    drawn(now).all(|i| i.origin.is_none()) && (now.footprint.name != was.footprint.name || drawn(now).next().is_some() && drawn(was).next().is_some())
}

/// Give component record `i` the footprint of `c`. The library Altium had the old one from does
/// not hold this one, as far as we know, so it is no longer named.
pub(super) fn name_footprint(doc: &mut PcbDoc, i: usize, c: &Component) {
    let rec = &mut doc.components_mut()[i];
    super::setup::set_text(rec, "PATTERN", &c.footprint.name);
    super::setup::set_text(rec, "FOOTPRINTDESCRIPTION", &c.footprint.description);
    rec.remove("SOURCEFOOTPRINTLIBRARY");
    set_bool(rec, "NAMEON", shows(c, true, &Known::default()));
    set_bool(rec, "COMMENTON", shows(c, false, &Known::default()));
}

/// Run `$do` on the records of a stream whose objects can belong to a part, as `$r`.
macro_rules! owned {
    ($data:expr, $r:ident => $do:expr, $other:expr) => {
        match $data {
            Data::Tracks($r) => $do,
            Data::Arcs($r) => $do,
            Data::Vias($r) => $do,
            Data::Pads($r) => $do,
            Data::Fills($r) => $do,
            Data::Texts($r) => $do,
            Data::Regions($r) => $do,
            Data::Bodies($r) => $do,
            _ => $other,
        }
    };
}

/// Mark for deletion in `gone` the parts `lost` with all they own, and all that the parts
/// `swapped` own but what `stays`.
pub(super) fn remove(doc: &PcbDoc, lost: &BTreeSet<u16>, swapped: &BTreeSet<u16>, stays: impl Fn(&str, u32) -> bool, gone: &mut BTreeMap<&str, Vec<usize>>) {
    if lost.is_empty() && swapped.is_empty() {
        return;
    }
    for stream in OWNED {
        let Some(data) = doc.streams.get(stream) else { continue };
        let owners: Vec<Option<u16>> = owned!(data, r => r.items.iter().map(Primitive::component).collect(), vec![]);
        let mine = |i: usize, c: u16| lost.contains(&c) || swapped.contains(&c) && !stays(stream, i as u32);
        let mine: Vec<usize> = owners.iter().enumerate().filter(|(i, c)| c.is_some_and(|c| mine(*i, c))).map(|(i, _)| i).collect();
        if !mine.is_empty() {
            gone.entry(stream).or_default().extend(mine);
        }
    }
    if !lost.is_empty() {
        gone.insert("Components6", lost.iter().map(|&c| usize::from(c)).collect());
    }
}

/// Components `gone` are about to be removed: take their lists out of PrimitiveParameters, and give
/// the lists of later parts their new number. A list is a record with a `COUNT`, then that many
/// parameters. It names its part as `Component#3`, or in some files by unique id only.
pub(super) fn close_lists(doc: &mut PcbDoc, gone: &BTreeSet<usize>) {
    let ids = |lost: bool| doc.components().iter().enumerate().filter(|(k, _)| gone.contains(k) == lost).filter_map(|(_, c)| c.get("UNIQUEID")).collect::<BTreeSet<_>>();
    let lost: BTreeSet<_> = ids(true).difference(&ids(false)).cloned().collect();
    let Some(Data::Props(r)) = doc.streams.get_mut("PrimitiveParameters") else { return };
    let (mut left, mut drop) = (0, false);
    r.items.retain_mut(|r| {
        if left > 0 {
            left -= 1;
            return !drop;
        }
        left = r.get_i64("COUNT").and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
        let part = r.get("ID").and_then(|v| v.strip_prefix("Component#")?.parse::<usize>().ok());
        drop = part.map_or_else(|| r.get("PRIMITIVEID").is_some_and(|id| lost.contains(&id)), |k| gone.contains(&k));
        if let Some(k) = part.filter(|_| !drop) {
            let before = gone.range(..k).count();
            if before > 0 {
                r.set("ID", &format!("Component#{}", k - before));
            }
        }
        !drop
    });
}

/// Components `gone` were removed: give every object that belongs to a later one its new number.
pub(super) fn renumber(doc: &mut PcbDoc, gone: &BTreeSet<usize>) {
    for data in doc.streams.values_mut() {
        owned!(data, r => for x in &mut r.items {
            let Some(c) = x.component().map(usize::from) else { continue };
            let before = gone.range(..c).count();
            if before > 0 && !gone.contains(&c) {
                x.set_component(Some((c - before) as u16));
            }
        }, {});
    }
}
