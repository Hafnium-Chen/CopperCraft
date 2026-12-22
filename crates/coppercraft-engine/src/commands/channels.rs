//! Multi-channel designs: which board part is which channel's part, and pin references to parts
//! drawn once but used several times (R1 on the sheet; R1.1, R1.2 on the board).

use crate::{Error, Session};
use coppercraft_connect::channels::{self, linked_item};
use coppercraft_model::{Id, Param, Project, pcb, sch};
use std::collections::{BTreeMap, HashSet};

/// A part the board should have, with the name its channel gives it.
pub(super) struct Want {
    pub part: sch::Component,
    /// Where it belongs on the board: its drawn sheet, then the channel.
    pub block: (usize, usize),
    /// The designator on the sheet: R1 for R1.2.
    pub drawn: String,
    /// Whether its sheet is there more than once.
    pub channel: bool,
    /// See [`channels::Design::link`].
    pub link: String,
}

/// Every part of the compiled design once, by sheet, channel and designator.
pub(super) fn wanted(design: &channels::Design) -> Vec<Want> {
    let mut out: Vec<Want> = vec![];
    let mut seen = HashSet::new();
    for (si, (sheet, inst)) in design.project.sheets.iter().zip(&design.instances).enumerate() {
        for item in &sheet.items {
            let sch::Kind::Component(c) = &item.kind else { continue };
            if seen.insert(c.designator.clone()) {
                let drawn = c.designator.strip_suffix(inst.suffix.as_str()).unwrap_or(&c.designator).to_string();
                out.push(Want { part: c.clone(), block: (inst.sheet, si), drawn, channel: !inst.suffix.is_empty(), link: design.link(si, item.id) });
            }
        }
    }
    out.sort_by_cached_key(|w| (w.block, coppercraft_model::designator_key(&w.part.designator)));
    out
}

/// A link without the channel numbers, which `Repeat(X, 1, 2)` renamed to plain `X` loses.
fn symbols_of(link: &str) -> String {
    let Some((path, item)) = link.rsplit_once('/') else { return link.to_string() };
    format!("{}/{item}", path.split('/').map(|s| s.rsplit_once(':').filter(|x| x.0 != "channel").map_or(s, |x| x.0)).collect::<Vec<_>>().join("/"))
}

/// Give the board's parts the names and links of the channels they belong to, before parts are
/// added and removed. A part is found by its link, then by designator; a part of a sheet that was
/// used once becomes its first channel's, and the other way round, keeping its place. Returns the
/// renames, and the parts of channels that are gone (another part may have their name now).
pub(super) fn follow(b: &mut pcb::Board, wanted: &[Want]) -> (Vec<(String, String)>, Vec<Id>) {
    if !wanted.iter().any(|w| w.channel) && !b.components.iter().any(|c| linked_item(&c.unique_id).is_some()) {
        return Default::default();
    }
    let mut is: Vec<Option<usize>> = vec![None; b.components.len()]; // the wanted part each one is
    let mut has = vec![false; wanted.len()];
    let mut claim = |rule: &dyn Fn(&pcb::Component, &Want) -> bool| {
        for (w, want) in wanted.iter().enumerate() {
            if !has[w] && let Some(k) = (0..is.len()).find(|&k| is[k].is_none() && rule(&b.components[k], want)) {
                (is[k], has[w]) = (Some(w), true);
            }
        }
    };
    claim(&|c, w| c.unique_id == w.link);
    claim(&|c, w| c.designator == w.part.designator);
    claim(&|c, w| linked_item(&c.unique_id).is_some() && symbols_of(&c.unique_id) == symbols_of(&w.link));
    claim(&|c, w| w.channel && c.designator == w.drawn && linked_item(&c.unique_id).is_none());
    let (mut renames, mut gone) = (vec![], vec![]);
    for (k, w) in is.iter().enumerate() {
        let c = &b.components[k];
        let linked = linked_item(&c.unique_id).is_some();
        match w.map(|w| &wanted[w]) {
            Some(w) => {
                let link = if w.channel { w.link.clone() } else if linked { String::new() } else { c.unique_id.clone() };
                if c.designator != w.part.designator {
                    renames.push((c.designator.clone(), w.part.designator.clone()));
                    super::edit2::rename(&mut b.components[k], w.part.designator.clone());
                }
                if b.components[k].unique_id != link {
                    b.components[k].unique_id = link;
                }
            }
            None if linked || wanted.iter().any(|w| w.channel && w.part.designator == c.designator) => gone.push(c.id),
            None => {}
        }
    }
    (renames, gone)
}

/// The unique ids of the parts as drawn, by item; the compiled design has links in their place.
pub(super) fn sheet_ids(p: &Project) -> BTreeMap<Id, String> {
    p.sheets.iter().flat_map(|s| s.items.iter()).filter_map(|i| match &i.kind {
        sch::Kind::Component(c) if !c.unique_id.is_empty() => Some((i.id, c.unique_id.clone())),
        _ => None,
    }).collect()
}

/// Refuse an update that would remove placed parts which look like channels of a drawn part, and
/// put new ones beside the board: Altium names them its own way (R1A, R1_CH1), so [`follow`]
/// (which runs first) finds no match. They are known by the unique id of the part on the sheet,
/// (`ids`, see [`sheet_ids`]) or by name when no channel of that part is on the board.
pub(super) fn known(b: &pcb::Board, wanted: &[Want], gone: &[Id], ids: &BTreeMap<Id, String>) -> Result<(), Error> {
    let have: HashSet<&str> = b.components.iter().filter(|c| !gone.contains(&c.id)).map(|c| c.designator.as_str()).collect();
    let missing: Vec<&Want> = wanted.iter().filter(|w| w.channel && !have.contains(w.part.designator.as_str())).collect();
    if missing.is_empty() {
        return Ok(());
    }
    let names: HashSet<&str> = wanted.iter().map(|w| w.part.designator.as_str()).collect();
    let placed: HashSet<&str> = wanted.iter().filter(|w| w.channel && have.contains(w.part.designator.as_str())).map(|w| w.drawn.as_str()).collect();
    let is = |c: &pcb::Component, w: &Want| {
        let by_id = linked_item(&w.link).and_then(|i| ids.get(&i)).is_some_and(|id| c.unique_id.rsplit(['\\', '/']).next() == Some(id.as_str()));
        let after = c.designator.strip_prefix(w.drawn.as_str()).is_some_and(|r| !r.starts_with(|x: char| x.is_ascii_digit()));
        let before = c.designator.strip_suffix(w.drawn.as_str()).is_some_and(|r| r.ends_with(|x: char| !x.is_alphanumeric()));
        by_id || (!placed.contains(w.drawn.as_str()) && (after || before))
    };
    let mut found: Vec<(&str, &Want)> = b.components.iter().filter(|c| !gone.contains(&c.id) && !names.contains(c.designator.as_str()) && linked_item(&c.unique_id).is_none())
        .filter_map(|c| missing.iter().find(|w| is(c, w)).map(|w| (c.designator.as_str(), *w))).collect();
    found.sort_by_cached_key(|(d, _)| coppercraft_model::designator_key(d));
    let Some((first, want)) = found.first() else { return Ok(()) };
    let mut list = found.iter().take(12).map(|(d, _)| *d).collect::<Vec<_>>().join(", ");
    if found.len() > 12 { list += &format!(" and {} more", found.len() - 12) }
    let (d, one) = (&want.part.designator, found.len() == 1);
    Err(Error::Refused(format!("{list} on the board {} of a repeated sheet with names other than the ones CopperCraft gives channels (such as {d}), so the update would remove {} and add new parts beside the board. Tie each one to its channel first, for example pcb.component_link.set {{\"component\": \"{first}\", \"schematic\": \"{d}\"}} if {first} is that channel (pcb.component_links lists the names), or delete {} from the board if you do want new ones",
        if one { "looks like a part" } else { "look like parts" }, if one { "it" } else { "them" }, if one { "it" } else { "them" })))
}

/// The names of a board's channel parts, by link.
pub(super) fn linked(b: &pcb::Board) -> BTreeMap<String, String> {
    b.components.iter().filter(|c| linked_item(&c.unique_id).is_some()).map(|c| (c.unique_id.clone(), c.designator.clone())).collect()
}

/// Carry what [`follow`] did on board `board` into the variants: entries of renamed parts follow
/// them, entries of parts `gone` with their channel go too, and an entry for a part that is now
/// in several channels goes to each. What a variant already gives the new name wins over what
/// moves there ([`replaces`]). The boards share the variants, so when another board already
/// follows the schematic its update has done this, and names the design has now are left alone.
/// `was` is [`linked`] before the update. Returns a warning when the boards were at different
/// stages, so that an entry could mean either board's part.
pub(super) fn follow_variants(p: &mut Project, board: usize, was: &BTreeMap<String, String>, renames: &[(String, String)], gone: &[String], wanted: &[Want]) -> Option<String> {
    if p.variants.iter().all(|v| v.not_fitted.is_empty() && v.overrides.is_empty()) {
        return None;
    }
    let (mut done, mut unsure) = (false, None);
    if !renames.is_empty() || !gone.is_empty() {
        for (_, other) in p.boards.iter().enumerate().filter(|(i, _)| *i != board) {
            let names = linked(other);
            let (r, g) = follow(&mut (**other).clone(), wanted);
            if r.is_empty() && g.is_empty() {
                done |= !names.is_empty() || !wanted.iter().any(|w| w.channel);
            } else if names.iter().any(|(link, n)| was.get(link).is_some_and(|m| m != n)) {
                unsure = Some(format!("board {} was last updated at a different time from this one and its channels had other numbers, so a variant entry could mean either: check the variants (project.variant.list), then update that board too", other.name));
            }
        }
    }
    let now: HashSet<&str> = wanted.iter().map(|w| w.part.designator.as_str()).collect();
    let to: BTreeMap<&str, &str> = renames.iter().map(|(from, to)| (from.as_str(), to.as_str())).collect();
    let of = |d: &str| -> Vec<String> {
        if done && now.contains(d) {
            return vec![d.to_string()];
        }
        let all: Vec<String> = wanted.iter().filter(|w| w.channel && w.drawn == d && !now.contains(d)).map(|w| w.part.designator.clone()).collect();
        match to.get(d) {
            _ if !all.is_empty() => all,
            Some(to) => vec![to.to_string()],
            None if gone.iter().any(|g| g == d) => vec![],
            None => vec![d.to_string()],
        }
    };
    for v in &mut p.variants {
        let mut seen = HashSet::new();
        v.not_fitted = v.not_fitted.iter().flat_map(|d| of(d)).filter(|d| seen.insert(d.clone())).collect();
        let stay: Vec<(String, Param)> = v.overrides.iter().filter(|(d, _)| of(d).contains(d)).cloned().collect();
        let mut all: Vec<(String, Param)> = vec![];
        for (from, q) in &v.overrides {
            for d in of(from) {
                let moved = d != *from;
                if moved && (stay.iter().any(|(x, new)| *x == d && replaces(new, q)) || all.iter().any(|(x, r)| *x == d && r.name.eq_ignore_ascii_case(&q.name))) {
                    continue;
                }
                all.push((d, q.clone()));
            }
        }
        v.overrides = all;
    }
    unsure.filter(|_| !done)
}

/// Whether the override `new`, set on a part's new name, takes the place of `old`, moving there from
/// its old name: the same field, the other of Value and Comment (outputs show one of them as the
/// value), or an alternate part, which brings its own value, description, status and order fields.
fn replaces(new: &Param, old: &Param) -> bool {
    let is = |p: &Param, names: &[&str]| names.iter().any(|n| p.name.eq_ignore_ascii_case(n));
    let shown = ["Value", "Comment"];
    new.name.eq_ignore_ascii_case(&old.name)
        || !new.value.trim().is_empty() && (is(new, &shown) && is(old, &shown)
            || is(new, &["LibReference"]) && (is(old, &shown) || is(old, &["Description", "Verified"]) || is(old, &coppercraft_model::ORDER_FIELDS)))
}

/// The drawn part `designator` means on the sheets: itself, or R1 for the channel name R1.2.
pub(super) fn drawn(p: &Project, designator: &str) -> String {
    if p.sch_components().any(|(_, c)| c.designator == designator) {
        return designator.to_string();
    }
    channels::expand(p).drawn_names().remove(designator).unwrap_or_else(|| designator.to_string())
}

/// Why there is no component `designator` in the schematic, naming its channels or drawn part.
pub(super) fn no_component(p: &Project, designator: &str, or: &str) -> Error {
    let names = channels::names(p, designator);
    let d = drawn(p, designator);
    Error::Refused(if names.iter().any(|n| n != designator) {
        format!("{designator} is on a sheet used {} times, so it is {}: name one of those", names.len(), names.join(", "))
    } else if d != designator {
        format!("{designator} is one channel of {d}, which is drawn once for all of them: change {d}")
    } else {
        or.to_string()
    })
}

/// The board part of a pad reference such as "R1.2", or "R1.2.1" for pad 1 of channel part R1.2.
pub(crate) fn part_index(b: &pcb::Board, designator: &str, pad: &str) -> Result<usize, Error> {
    let at = |d: &str| b.components.iter().position(|c| c.designator == d);
    if let Some(i) = at(designator) {
        return Ok(i);
    }
    let whole = format!("{designator}.{pad}");
    let channels: Vec<&str> = b.components.iter().map(|c| c.designator.as_str()).filter(|d| d.strip_prefix(designator).is_some_and(|r| r.starts_with('.'))).collect();
    Err(Error::Refused(if at(&whole).is_some() {
        format!("{whole} is a part (one channel of {designator}), not a pad: write {whole}.1 for its pad 1")
    } else if let Some(first) = channels.first() {
        format!("{designator} is on the board once for each channel ({}): write {first}.{pad} for pad {pad} of {first}", channels.join(", "))
    } else {
        format!("no component {designator} on the board (update the PCB first)")
    }))
}

/// Refuse to go on when a repeated sheet symbol makes no sense.
pub(super) fn sound(design: &channels::Design) -> Result<(), Error> {
    match design.issues.first() {
        Some(i) => Err(Error::Refused(format!("{}: {}", i.message, i.fix))),
        None => Ok(()),
    }
}

/// What a change of `from` to `to` on the board means for the drawn part, or why it means nothing.
/// `None` when the board only needs Update PCB.
pub(super) fn drawn_rename(names: &BTreeMap<String, String>, from: &str, to: &str) -> Option<Result<(String, String), String>> {
    let Some(d) = names.get(from) else { return Some(Ok((from.into(), to.into()))) };
    if to == d {
        return None;
    }
    Some(match to.strip_suffix(&from[d.len()..]).filter(|t| !t.is_empty()) {
        Some(t) => Ok((d.clone(), t.to_string())),
        None => Err(format!("{from} is called {to} on the board, but one channel of {d} cannot have a name of its own: rename {d} on the sheet, then run Update PCB")),
    })
}

/// [`drawn_rename`] for a list: one rename for each drawn part, and the reasons for the rest.
pub(super) fn drawn_renames(s: &Session, pairs: Vec<(String, String)>) -> (Vec<(String, String)>, Vec<String>) {
    let names = channels::expand(&s.project).drawn_names();
    let (mut out, mut why): (Vec<(String, String)>, Vec<String>) = (vec![], vec![]);
    for (from, to) in pairs {
        match drawn_rename(&names, &from, &to) {
            None => {}
            Some(Err(e)) => why.push(e),
            Some(Ok(pair)) => match out.iter().find(|p| p.0 == pair.0) {
                Some(p) if p.1 != pair.1 => why.push(format!("the channels of {} have different names on the board ({} and {}), so only {} is taken", p.0, p.1, pair.1, p.1)),
                Some(_) => {}
                None => out.push(pair),
            },
        }
    }
    (out, why)
}
