//! Variants name parts by designator, so they follow a part the schematic renames. This runs after
//! every editing command and matches parts by item id, so swaps and chains come out right.

use crate::Error;
use coppercraft_connect::channels::expand;
use coppercraft_model::{Id, Param, Project, designator_key, sch};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// Commands that rename on the board and carry the variants themselves.
const BOARD_RENAMES: [&str; 2] = ["pcb.component.set", "pcb.tools.reannotate.re_annotate"];

/// Commands that give the sheet the names the board has.
const FROM_BOARD: [&str; 2] = ["sch.update_from_pcb", "sch.back_annotate"];

/// A part before and after the command: a drawn one, or one channel of it (R1.2).
struct Named {
    was: String,
    now: String,
    lib: String,
    unit: u32,
    units: u32,
}

/// What each variant says about a name: left off, and its overrides.
type State = Vec<(bool, Vec<(String, String)>)>;

fn state(p: &Project, d: &str) -> State {
    p.variants.iter().map(|v| {
        let mut with: Vec<(String, String)> = v.overrides.iter().filter(|(x, _)| x == d).map(|(_, q)| (q.name.to_ascii_lowercase(), q.value.clone())).collect();
        with.sort();
        (v.not_fitted.iter().any(|x| x == d), with)
    }).collect()
}

/// The channel names of the parts on repeated sheets, by what ties a board part to each.
fn channel_names(p: &Project) -> HashMap<(String, Id), String> {
    let d = expand(p);
    let mut out = HashMap::new();
    for (k, (sheet, i)) in d.project.sheets.iter().zip(&d.instances).enumerate().filter(|(_, (_, i))| !i.suffix.is_empty()) {
        for item in &sheet.items {
            if let sch::Kind::Component(c) = &item.kind {
                out.insert((d.link(k, item.id), item.id), c.designator.clone());
            }
        }
    }
    out
}

fn drawn_parts(p: &Project) -> impl Iterator<Item = (Id, &sch::Component)> {
    p.sheets.iter().flat_map(|s| &s.items).filter_map(|i| match &i.kind { sch::Kind::Component(c) => Some((i.id, c)), _ => None })
}

/// Every part that was there before command `before` and still is, when the command renamed any.
fn parts(before: &Project, after: &Project) -> Vec<Named> {
    let old: HashMap<Id, &sch::Component> = drawn_parts(before).collect();
    let both: Vec<(Id, &sch::Component, &sch::Component)> = drawn_parts(after).filter_map(|(id, c)| Some((id, *old.get(&id)?, c))).collect();
    let renamed: HashSet<Id> = both.iter().filter(|(_, a, b)| a.designator != b.designator).map(|(id, ..)| *id).collect();
    if renamed.is_empty() {
        return vec![];
    }
    let named = |c: &sch::Component, was: String, now: String| Named { was, now, lib: c.lib_ref.clone(), unit: c.part, units: c.part_count };
    let mut out: Vec<Named> = both.iter().map(|(_, a, b)| named(b, a.designator.clone(), b.designator.clone())).collect();
    let (was, now) = (channel_names(before), channel_names(after));
    for (key, w) in was {
        let Some((_, _, c)) = both.iter().find(|(id, ..)| *id == key.1) else { continue };
        let n = now.get(&key).filter(|_| renamed.contains(&key.1)).unwrap_or(&w).clone();
        out.push(named(c, w, n));
    }
    out
}

/// Carry the variant entries along with the parts command `id` renamed on the schematic. Refused
/// when the new names could not say which part an entry means.
pub(crate) fn follow(id: &str, before: &Project, after: &mut Project) -> Result<(), Error> {
    if BOARD_RENAMES.contains(&id) || after.variants.iter().all(|v| v.not_fitted.is_empty() && v.overrides.is_empty()) {
        return Ok(());
    }
    let parts = parts(before, after);
    let stay: HashSet<&str> = parts.iter().filter(|p| p.was == p.now).map(|p| p.was.as_str()).collect();
    let mut moved: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for p in parts.iter().filter(|p| p.was != p.now) {
        moved.entry(&p.was).or_default().insert(&p.now);
    }
    if moved.is_empty() {
        return Ok(());
    }
    let held: HashSet<&str> = parts.iter().map(|p| p.was.as_str()).collect();
    let targets: HashSet<&str> = moved.values().flatten().copied().collect();
    let entries: BTreeSet<&str> = after.variants.iter().flat_map(|v| v.not_fitted.iter().chain(v.overrides.iter().map(|(d, _)| d))).map(String::as_str).collect();

    // Unnumbered parts are all called R?, so an entry could not tell one from another.
    let mut lost: Vec<&str> = entries.iter().copied().filter(|d| !d.ends_with('?') && !stay.contains(d) && moved.get(d).is_some_and(|n| n.iter().any(|n| n.ends_with('?')))).collect();
    if !lost.is_empty() {
        lost.sort_by_cached_key(|d| designator_key(d));
        let list: Vec<String> = lost.iter().map(|d| {
            let names: Vec<&str> = after.variants.iter().filter(|v| v.not_fitted.iter().chain(v.overrides.iter().map(|(x, _)| x)).any(|x| x == d)).map(|v| v.name.as_str()).collect();
            format!("{d} (variant {})", names.join(", "))
        }).collect();
        return Err(Error::Refused(format!("{} would be unnumbered, and variants name parts by designator, so their entries would be lost. To number the parts again, use sch.tools.annotation.force_annotate_all_schematics (the entries follow); or take the parts out of the variants first with project.variant.exclude {{\"designators\": {}}}", list.join(", "), serde_json::json!(lost))));
    }

    // Two parts that come to share a name must be alike in every variant.
    let empty: State = after.variants.iter().map(|_| (false, vec![])).collect();
    let takes = |p: &Named| if p.was != p.now && stay.contains(p.was.as_str()) { empty.clone() } else { state(after, &p.was) };
    for p in parts.iter().filter(|p| p.was != p.now) {
        let mine = takes(p);
        for q in parts.iter().filter(|q| q.now == p.now && !(q.lib == p.lib && q.units > 1 && q.unit != p.unit)) {
            if let Some((v, _)) = after.variants.iter().zip(mine.iter().zip(takes(q))).find(|(_, (a, b))| *a != b) {
                return Err(Error::Refused(format!("{} would share the name {} with another part that variant {} treats differently, and variants name parts by designator. Rename {} first, or swap or move several names at once with sch.back_annotate", p.was, p.now, v.name, p.now)));
            }
        }
    }

    // Back annotation takes names from the board, where an entry may be under the new one already.
    let board: HashSet<&str> = before.boards.iter().filter(|_| FROM_BOARD.contains(&id)).flat_map(|b| &b.components).map(|c| c.designator.as_str()).collect();
    let of = |d: &str| -> Vec<String> {
        match moved.get(d) {
            Some(to) if !stay.contains(d) => to.iter().map(|n| n.to_string()).collect(),
            // Left by a part that has gone: the part taking its name is another one.
            _ if !held.contains(d) && targets.contains(d) && !board.contains(d) => vec![],
            _ => vec![d.to_string()],
        }
    };
    let mut variants = after.variants.clone();
    for v in &mut variants {
        let mut off: Vec<String> = vec![];
        for n in v.not_fitted.iter().flat_map(|d| of(d)) {
            if !off.contains(&n) { off.push(n) }
        }
        let mut with: Vec<(String, Param)> = vec![];
        for (d, q) in &v.overrides {
            for n in of(d) {
                if !with.iter().any(|(x, o)| *x == n && o.name.eq_ignore_ascii_case(&q.name)) { with.push((n, q.clone())) }
            }
        }
        if (&off, &with) != (&v.not_fitted, &v.overrides) {
            off.sort_by_cached_key(|d| designator_key(d));
            with.sort_by_cached_key(|(d, _)| designator_key(d));
            (v.not_fitted, v.overrides) = (off, with);
        }
    }
    after.variants = variants;
    Ok(())
}
