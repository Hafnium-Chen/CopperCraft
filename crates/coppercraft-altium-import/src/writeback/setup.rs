//! The board's setup over the original file: its design rules (Rules6). Only values that differ from
//! what the import reads out of the file are written; what has no place in the file is reported.

use super::{Report, letters};
use crate::pcb::checked_kinds;
use coppercraft_altium::pcb::{PcbDoc, PropRec, Record, RuleRecord};
use coppercraft_model::pcb::Board;
use coppercraft_model::rules::Rule;
use std::collections::BTreeSet;

fn ascii(v: &str) -> bool {
    v.bytes().all(|b| (b' '..=b'~').contains(&b))
}

/// Set `key`, and its `%UTF8%` twin where there is one or the text needs it. A line break Altium
/// left behind the old value stays. False, with nothing set, for text no property can hold.
fn set_text<const P: usize>(rec: &mut PropRec<P>, key: &str, value: &str) -> bool {
    if value.contains('|') || value.chars().any(char::is_control) {
        return false;
    }
    let utf = format!("%UTF8%{key}");
    let pairs = rec.pairs();
    let old = |k: &str| pairs.iter().find(|p| p.0 == k).map(|p| if p.1.ends_with('\r') { "\r" } else { "" });
    let plain: String = value.chars().map(|c| if (' '..='~').contains(&c) { c } else { '?' }).collect();
    rec.set(key, &format!("{plain}{}", old(key).unwrap_or("")));
    if old(&utf).is_some() || !ascii(value) {
        rec.set(&utf, &format!("{value}{}", old(&utf).unwrap_or("")));
    }
    true
}

/// A Rules6 record of kind number `code` holding `r`'s properties.
pub(super) fn rule_record(code: u16, r: &Rule) -> RuleRecord {
    let mut raw = RuleRecord::from_pairs(r.props()).raw().to_vec();
    raw[..2].copy_from_slice(&code.to_le_bytes());
    RuleRecord::from_raw(raw)
}

// ---------------------------------------------------------------------------------------------
// Rules

/// Properties of ours on an imported rule: whether Altium's batch check covers its kind, and the
/// impedance profile by name (Altium's own keys point at it by id).
const OURS: [&str; 2] = ["DRCCHECK", "IMPEDANCEPROFILE"];

/// Whether `r` is still the disabled rule the import `added` for a kind the Altium design has none of.
fn filler(r: &Rule, added: &[Rule]) -> bool {
    let same = |a: &Rule| {
        let of = |r: &Rule| r.props().iter().filter(|p| !["UNIQUEID", "PRIORITY", "DRCCHECK"].contains(&p.0.as_str())).cloned().collect::<BTreeSet<_>>();
        of(a) == of(r)
    };
    r.name().ends_with("_NotInAltium") && !r.enabled() && added.iter().any(same)
}

/// Which of `file`'s rules each of `now` is: the same unique id and name, else the id, else the
/// name; always of the same kind.
fn pair_rules(now: &[Rule], file: &[Rule]) -> Vec<Option<usize>> {
    let mut out = vec![None; now.len()];
    let mut used = vec![false; file.len()];
    let same_id = |a: &Rule, b: &Rule| !a.unique_id().is_empty() && a.unique_id() == b.unique_id();
    let tests: [&dyn Fn(&Rule, &Rule) -> bool; 3] = [&|a, b| same_id(a, b) && a.name() == b.name(), &same_id, &|a, b| a.name() == b.name()];
    for same in tests {
        for (i, r) in now.iter().enumerate() {
            if out[i].is_none()
                && let Some(k) = (0..file.len()).find(|&k| !used[k] && file[k].kind() == r.kind() && same(r, &file[k]))
            {
                (out[i], used[k]) = (Some(k), true);
            }
        }
    }
    out
}

pub(super) fn write_rules(board: &Board, reference: &Board, doc: &mut PcbDoc, file: &str, report: &mut Report) {
    // The reference has the file's rules first, in order.
    let n = doc.rules().len();
    let (was, fillers) = reference.rules.split_at(n.min(reference.rules.len()));
    let profiles = doc.board().map(crate::impedance::read_profiles).unwrap_or_default();
    let checked = checked_kinds(doc);
    // Imports before revision 2 may lack a property of ours; that is not an edit.
    let first_import = board.imported < 2;
    let mut unwritten: Vec<(String, String)> = vec![];
    let pairs = pair_rules(&board.rules, was);
    // Altium's keys for the profile rule `r` follows.
    let follow = |r: &mut Rule, unwritten: &mut Vec<(String, String)>| match r.get("IMPEDANCEPROFILE").map(str::to_string) {
        Some(name) => match profiles.iter().find(|(_, p)| p.name.eq_ignore_ascii_case(&name)) {
            Some((id, p)) => {
                r.set("IMPEDANCEPROFILEDRIVEN", "TRUE");
                r.set("IMPEDANCEPROFILEID", id.clone());
                r.set("IMPEDANCEPROFILEVALUE", format!("{:.6}", p.target));
            }
            None => unwritten.push((r.name().into(), format!("follows impedance profile {name}, which the file does not have"))),
        },
        None if r.get("IMPEDANCEPROFILEDRIVEN").is_some() => r.set("IMPEDANCEPROFILEDRIVEN", "FALSE"),
        None => {}
    };
    let mut changed = 0;
    for (r, k) in board.rules.iter().zip(&pairs).filter_map(|(r, k)| Some((r, (*k)?))) {
        let old = &was[k];
        if r == old {
            continue;
        }
        let mut now = r.clone();
        let differs = |key: &str| r.get(key) != old.get(key) && !(first_import && r.get(key).is_none());
        if differs("DRCCHECK") {
            unwritten.push((r.name().into(), "whether the batch check covers it (Altium sets that per kind, under Tools > Design Rule Check)".into()));
        }
        if differs("IMPEDANCEPROFILE") {
            follow(&mut now, &mut unwritten);
        }
        let rec = &mut doc.rules_mut()[k];
        let before = rec.clone();
        let ours = |k: &str| OURS.iter().any(|o| o.eq_ignore_ascii_case(k));
        let value = |r: &Rule, key: &str| r.props().iter().find(|p| p.0 == key).map(|p| p.1.clone());
        let text = |r: &Rule, key: &str| value(r, &format!("%UTF8%{key}")).or_else(|| value(r, key));
        for (key, _) in old.props().iter().filter(|p| !ours(&p.0) && value(&now, &p.0).is_none()) {
            rec.remove(key);
        }
        for key in now.props().iter().map(|p| p.0.strip_prefix("%UTF8%").unwrap_or(&p.0)).filter(|k| !ours(k)) {
            let Some(v) = text(&now, key).filter(|v| text(old, key).as_ref() != Some(v)) else { continue };
            if !set_text(rec, key, &v) {
                unwritten.push((r.name().into(), format!("{key} holds a | or a line break, which Altium's file cannot")));
            }
        }
        changed += usize::from(*rec != before);
    }
    let kept: BTreeSet<usize> = pairs.iter().flatten().copied().collect();
    let gone = (0..was.len()).filter(|k| !kept.contains(k)).count();
    if gone > 0 {
        let mut k = 0;
        doc.rules_mut().retain(|_| {
            k += 1;
            k > was.len() || kept.contains(&(k - 1))
        });
    }
    let mut ids: BTreeSet<String> = doc.rules().iter().filter_map(|r| r.get("UNIQUEID")).collect();
    let mut added = 0;
    for (i, r) in board.rules.iter().enumerate().filter(|(i, r)| pairs[*i].is_none() && !filler(r, fillers)) {
        let Some(code) = r.kind().rules6_code() else {
            unwritten.push((r.name().into(), format!("the new rule: its kind {} has no Altium rule number", r.kind().name())));
            continue;
        };
        let mut r = r.clone();
        if r.props().iter().any(|(_, v)| v.contains('|') || v.chars().any(char::is_control)) {
            unwritten.push((r.name().into(), "the new rule: a value holds a | or a line break, which Altium's file cannot".into()));
            continue;
        }
        // Our batch check leaves the rule out, and Altium's its whole kind.
        let ours = r.get("DRCCHECK").is_some_and(|v| v.eq_ignore_ascii_case("FALSE"));
        if ours != checked.as_ref().is_some_and(|c| !c.contains(&code)) {
            let what = if ours { "that the batch check leaves it out" } else { "that the batch check covers it: the file leaves its kind out" };
            unwritten.push((r.name().into(), format!("{what} (Altium sets that per kind, under Tools > Design Rule Check)")));
        }
        if r.get("IMPEDANCEPROFILE").is_some() {
            follow(&mut r, &mut unwritten);
        }
        OURS.iter().for_each(|k| r.remove(k));
        if r.unique_id().is_empty() || ids.contains(r.unique_id()) {
            let id = (0..).map(|k| letters(&format!("{file}/rule/{i}/{}", r.name()), k)).find(|id| !ids.contains(id)).unwrap_or_default();
            r.set_unique_id(&id);
        }
        ids.insert(r.unique_id().to_string());
        let mut rec = rule_record(code, &r);
        for (k, v) in r.props().iter().filter(|(k, v)| !ascii(v) && !k.starts_with("%UTF8%")) {
            set_text(&mut rec, k, v);
        }
        doc.rules_mut().push(rec);
        added += 1;
    }
    for (map, n) in [(&mut report.changed, changed), (&mut report.added, added), (&mut report.deleted, gone)] {
        if n > 0 {
            *map.entry("Rules6".into()).or_default() += n;
        }
    }
    report.lost(file, "the design rules", unwritten);
}
