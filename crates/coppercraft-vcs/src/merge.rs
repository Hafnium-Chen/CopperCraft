//! A three-way merge of Coppercraft text files that works on objects, not lines: every line is
//! one object with a stable key (its Id, its name, or its place among objects of its kind), so
//! two people editing neighbouring objects merge cleanly. It conflicts only when one object was
//! changed differently on both sides, or changed on one and deleted on the other.
//!
//! Git runs it as a merge driver (`coppercraft-cli merge-driver %O %A %B`, set up by [`init`]).
//!
//! [`init`]: crate::init

use std::collections::{BTreeMap, BTreeSet};

/// The result of a merge: the text, and what conflicted (empty when clean). A conflicted text
/// carries git-style markers around each disputed line.
pub struct Merged {
    pub text: String,
    pub conflicts: Vec<String>,
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
enum Key {
    Header,
    Id(String, u64),
    Name(String, String),
    Nth(String, usize),
}

impl std::fmt::Display for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Key::Header => write!(f, "the header"),
            Key::Id(k, id) => write!(f, "{k} {id}"),
            Key::Name(k, n) => write!(f, "{k} {n}"),
            Key::Nth(k, i) => write!(f, "{k} #{}", i + 1),
        }
    }
}

/// The lines of a file by key, in file order.
fn keyed(text: &str) -> Vec<(Key, String)> {
    let mut nth: BTreeMap<String, usize> = BTreeMap::new();
    let mut out = vec![];
    for (i, line) in text.lines().filter(|l| !l.trim().is_empty()).enumerate() {
        if i == 0 {
            out.push((Key::Header, line.to_string()));
            continue;
        }
        let key = match serde_json::from_str::<serde_json::Value>(line) {
            Ok(serde_json::Value::Object(m)) if m.len() == 1 => {
                let (kind, v) = m.into_iter().next().unwrap_or_default();
                let named = |v: &serde_json::Value| match v {
                    serde_json::Value::Object(o) => o.get("name").and_then(|n| n.as_str()).map(str::to_string),
                    serde_json::Value::Array(a) => a.iter().filter_map(|s| s.as_str()).find_map(|s| s.strip_prefix("NAME=")).map(str::to_string),
                    _ => None,
                };
                match (v.get("id").and_then(|i| i.as_u64()), named(&v)) {
                    // Nets are numbered by their place: keep them positional.
                    (Some(id), _) => Key::Id(kind, id),
                    (None, Some(n)) if kind != "net" => Key::Name(kind, n),
                    _ => {
                        let n = nth.entry(kind.clone()).or_default();
                        *n += 1;
                        Key::Nth(kind, *n - 1)
                    }
                }
            }
            _ => {
                let n = nth.entry(String::new()).or_default();
                *n += 1;
                Key::Nth(String::new(), *n - 1)
            }
        };
        out.push((key, line.to_string()));
    }
    out
}

/// Merge order: the base's order, with each side's new lines placed after the line they
/// follow in that side. The caller re-sorts canonically when the file allows it.
fn order(o: &[(Key, String)], a: &[(Key, String)], b: &[(Key, String)]) -> Vec<Key> {
    let mut out: Vec<Key> = o.iter().map(|(k, _)| k.clone()).collect();
    for side in [a, b] {
        let mut prev: Option<Key> = None;
        for (k, _) in side {
            if !out.contains(k) {
                let at = prev.as_ref().and_then(|p| out.iter().position(|x| x == p)).map(|i| i + 1).unwrap_or(0);
                out.insert(at, k.clone());
            }
            prev = Some(k.clone());
        }
    }
    out
}

/// The `next_id` of a project header, and the header without it, for comparing.
fn split_next_id(line: &str) -> (Option<u64>, Option<serde_json::Value>) {
    let mut v: serde_json::Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(_) => return (None, None),
    };
    let n = v.as_object_mut().and_then(|o| o.remove("next_id")).and_then(|n| n.as_u64());
    (n, Some(v))
}

/// Headers merge like lines, except a project's `next_id` takes the larger of the two.
fn merge_header(o: Option<&String>, a: &str, b: &str) -> Option<String> {
    let (na, va) = split_next_id(a);
    let (nb, vb) = split_next_id(b);
    let vo = o.map(|o| split_next_id(o).1);
    let (Some(na), Some(nb)) = (na, nb) else { return None };
    let winner = if va == vb || vo.as_ref() == Some(&vb) {
        a
    } else if vo.as_ref() == Some(&va) {
        b
    } else {
        return None;
    };
    let wn = if winner == a { na } else { nb };
    Some(winner.replacen(&format!("\"next_id\":{wn}"), &format!("\"next_id\":{}", na.max(nb)), 1))
}

/// Merge `ours` and `theirs`, both changed from `base`.
pub fn merge(base: &str, ours: &str, theirs: &str) -> Merged {
    merge_prefer(base, ours, theirs, None)
}

/// [`merge`], settling every conflict with one side when `prefer` is "ours" or "theirs".
pub fn merge_prefer(base: &str, ours: &str, theirs: &str, prefer: Option<&str>) -> Merged {
    let (o, a, b) = (keyed(base), keyed(ours), keyed(theirs));
    let map = |v: &[(Key, String)]| v.iter().cloned().collect::<BTreeMap<Key, String>>();
    let (mo, ma) = (map(&o), map(&a));
    // Objects both sides added under one Id: theirs gets a fresh Id so both are kept.
    let mut taken: BTreeSet<u64> = [&o, &a, &b].iter().flat_map(|v| v.iter()).filter_map(|(k, _)| if let Key::Id(_, i) = k { Some(*i) } else { None }).collect();
    let mut renumbered: BTreeMap<Key, (Key, String)> = BTreeMap::new();
    for (k, lb) in &b {
        if let (Key::Id(kind, id), None, Some(la)) = (k, mo.get(k), ma.get(k)) {
            let prefix = format!("{{\"{kind}\":{{\"id\":{id},");
            if la != lb && (kind == "item" || kind == "component") && lb.starts_with(&prefix) {
                let fresh = taken.iter().next_back().copied().unwrap_or(0) + 1;
                taken.insert(fresh);
                let line = format!("{{\"{kind}\":{{\"id\":{fresh},{}", &lb[prefix.len()..]);
                renumbered.insert(k.clone(), (Key::Id(kind.clone(), fresh), line));
            }
        }
    }
    let b: Vec<(Key, String)> = b.into_iter().flat_map(|(k, l)| match renumbered.get(&k) {
        Some(r) => vec![r.clone()],
        None => vec![(k, l)],
    }).collect();
    let mb = map(&b);

    let mut text = String::new();
    let mut conflicts = vec![];
    for k in order(&o, &a, &b) {
        let (lo, la, lb) = (mo.get(&k), ma.get(&k), mb.get(&k));
        let pick = if la == lb {
            la
        } else if la == lo {
            lb
        } else if lb == lo {
            la
        } else if let (Key::Header, Some(x), Some(y)) = (&k, la, lb) {
            if let Some(h) = merge_header(lo, x, y) {
                text.push_str(&h);
                text.push('\n');
                continue;
            }
            if let Some(p) = prefer {
                text.push_str(if p == "theirs" { y } else { x });
                text.push('\n');
                continue;
            }
            conflict(&k, la, lb, &mut text, &mut conflicts);
            continue;
        } else if let Some(p) = prefer {
            if p == "theirs" { lb } else { la }
        } else {
            conflict(&k, la, lb, &mut text, &mut conflicts);
            continue;
        };
        if let Some(line) = pick {
            text.push_str(line);
            text.push('\n');
        }
    }
    Merged { text, conflicts }
}

fn conflict(k: &Key, a: Option<&String>, b: Option<&String>, text: &mut String, conflicts: &mut Vec<String>) {
    let what = match (a, b) {
        (None, _) => "deleted on our side and changed on theirs",
        (_, None) => "changed on our side and deleted on theirs",
        _ => "changed differently on both sides",
    };
    // Name the part when the line has a designator: "component 12 (R1)".
    let des = [a, b].into_iter().flatten().find_map(|l| l.split("\"designator\":\"").nth(1).and_then(|r| r.split('"').next()).map(str::to_string));
    conflicts.push(match des {
        Some(d) => format!("{k} ({d}) was {what}"),
        None => format!("{k} was {what}"),
    });
    text.push_str("<<<<<<< ours\n");
    if let Some(a) = a {
        text.push_str(a);
        text.push('\n');
    }
    text.push_str("=======\n");
    if let Some(b) = b {
        text.push_str(b);
        text.push('\n');
    }
    text.push_str(">>>>>>> theirs\n");
}

/// Run as git's merge driver: merge `ours` in place. A clean merge of a sheet or board is
/// written in canonical order. Returns the conflicts, empty when clean.
pub fn merge_files(base: &std::path::Path, ours: &std::path::Path, theirs: &std::path::Path) -> std::io::Result<Vec<String>> {
    let read = |p: &std::path::Path| std::fs::read_to_string(p);
    // vcs.pull {"prefer": ...} passes its choice through git to this driver.
    let prefer = std::env::var("COPPERCRAFT_MERGE_PREFER").ok().filter(|p| p == "ours" || p == "theirs");
    let m = merge_prefer(&read(base)?, &read(ours)?, &read(theirs)?, prefer.as_deref());
    let text = if m.conflicts.is_empty() { coppercraft_model::file::canonical(&m.text).unwrap_or(m.text) } else { m.text };
    std::fs::write(ours, text)?;
    Ok(m.conflicts)
}
