//! What a comparison found, grouped by record kind and attribute, as text and JSON.

use super::pair::pair;
use super::pcb::COUNTS;
use super::record::{Format, Maps, differences};
use super::{files::Side, reason};
use serde_json::{Value as Json, json};
use std::collections::BTreeMap;
use std::fmt::Write;

/// How a record or an attribute differs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Change {
    /// The whole record is only in the first file.
    MissingRecord,
    /// The whole record is only in the second file.
    ExtraRecord,
    /// The record is in both, the attribute only in the first.
    Missing,
    /// The record is in both, the attribute only in the second.
    Extra,
    Changed,
    /// Off by one of the file's own units.
    Rounded,
}

impl Change {
    pub fn name(self) -> &'static str {
        match self {
            Change::MissingRecord => "missing record",
            Change::ExtraRecord => "extra record",
            Change::Missing => "missing",
            Change::Extra => "extra",
            Change::Changed => "changed",
            Change::Rounded => "rounded",
        }
    }
}

/// One case of a [`Group`].
#[derive(Debug, Clone, PartialEq)]
pub struct Example {
    pub file: String,
    pub object: String,
    pub before: String,
    pub after: String,
}

/// Every case of one attribute of one kind of record differing in one way.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub kind: String,
    /// Attribute name with its numbers as `#`; empty for a whole record.
    pub attr: String,
    pub change: Change,
    /// The rule of [`super::HARMLESS`] that explains it, if any.
    pub harmless: Option<&'static str>,
    pub count: usize,
    /// The first few cases. They hold text from the design.
    pub examples: Vec<Example>,
}

/// How many records of one kind there were and what became of them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tally {
    pub before: usize,
    pub after: usize,
    /// Pairs with no difference but harmless ones.
    pub same: usize,
    /// Pairs with at least one other difference.
    pub differ: usize,
}

type GroupKey = (String, String, Change, Option<&'static str>);

/// Everything found in one file or in a whole project.
#[derive(Debug, Clone, Default)]
pub struct Comparison {
    groups: BTreeMap<GroupKey, (usize, Vec<Example>)>,
    pub kinds: BTreeMap<String, Tally>,
    /// Streams compared as bytes only, because nothing here can parse them.
    pub unparsed: Vec<String>,
    /// Files the project names that are not there on the first side.
    pub absent: Vec<String>,
}

const EXAMPLES: usize = 5;

impl Comparison {
    pub(super) fn add(&mut self, kind: &str, attr: &str, change: Change, harmless: Option<&'static str>, count: usize, example: impl FnOnce() -> Example) {
        let slot = self.groups.entry((kind.into(), general(attr), change, harmless)).or_default();
        slot.0 += count;
        if slot.1.len() < EXAMPLES {
            slot.1.push(example());
        }
    }

    pub(super) fn sides(&mut self, file: &str, a: &Side, b: &Side, format: Format) {
        let mut maps = Maps::new();
        let tables: Vec<&'static str> = a.tables.iter().chain(&b.tables).map(|t| t.0).fold(vec![], |mut v, t| {
            if !v.contains(&t) {
                v.push(t);
            }
            v
        });
        for t in &tables {
            pair(t, a.table(t), b.table(t), &mut maps, format);
        }
        for t in &tables {
            self.table(file, t, a, b, &maps, format);
        }
        self.raw(file, a, b);
    }

    fn table(&mut self, file: &str, t: &str, a: &Side, b: &Side, maps: &Maps, format: Format) {
        let (left, right, map) = (a.table(t), b.table(t), &maps[t]);
        let example = |object: String, before, after| Example { file: file.into(), object, before, after };
        let mut used = vec![false; right.len()];
        let (mut last, mut moved) = (0, 0);
        for (x, j) in left.iter().zip(map) {
            let tally = self.kinds.entry(x.kind.clone()).or_default();
            tally.before += 1;
            let Some(j) = *j else {
                if t == COUNTS {
                    continue; // The stream it counts is reported as missing.
                }
                self.add(&x.kind, "", Change::MissingRecord, None, 1, || example(x.label(), String::new(), String::new()));
                continue;
            };
            used[j] = true;
            moved += usize::from(j < last);
            last = last.max(j);
            let found = differences(x, &right[j], maps, format);
            tally.after += 1;
            if found.iter().all(|d| d.harmless.is_some()) {
                tally.same += 1;
            } else {
                tally.differ += 1;
            }
            for d in found {
                let show = |v: Option<&super::record::Value>| v.map(super::record::Value::short).unwrap_or_default();
                self.add(&x.kind, &d.attr, d.change, d.harmless, 1, || example(x.label(), show(d.a), show(d.b)));
            }
        }
        for y in right.iter().zip(used).filter(|(_, u)| !u).map(|(y, _)| y) {
            self.kinds.entry(y.kind.clone()).or_default().after += 1;
            if t == COUNTS {
                continue;
            }
            self.add(&y.kind, "", Change::ExtraRecord, None, 1, || example(y.label(), String::new(), String::new()));
        }
        if moved > 0 {
            // On a sheet the order is what is drawn on top.
            let harmless = (format == Format::Board || matches!(t, "fonts" | "pictures")).then_some("record order");
            self.add(&format!("{t} (all)"), "order of the records", Change::Changed, harmless, moved, || example(String::new(), String::new(), String::new()));
        }
    }

    /// Streams with no records we can read, and streams only one side has.
    fn raw(&mut self, file: &str, a: &Side, b: &Side) {
        let example = |before: String, after: String| Example { file: file.into(), object: String::new(), before, after };
        for (path, x) in &a.raw {
            let kind = format!("Stream {}", general(path));
            if !self.unparsed.contains(&kind) {
                self.unparsed.push(kind.clone());
            }
            let tally = self.kinds.entry(kind.clone()).or_default();
            tally.before += 1;
            if let Some((_, y)) = b.raw.iter().find(|r| r.0 == *path) {
                tally.after += 1;
                if x == y {
                    tally.same += 1;
                    continue;
                }
                tally.differ += 1;
                let n = x.iter().zip(y).filter(|(p, q)| p != q).count() + x.len().abs_diff(y.len());
                self.add(&kind, "bytes (not parsed)", Change::Changed, None, 1, || example(format!("{} bytes", x.len()), format!("{} bytes, {n} differ", y.len())));
            }
        }
        for (have, lack, change) in [(a, b, Change::MissingRecord), (b, a, Change::ExtraRecord)] {
            for (path, holds) in have.streams.iter().filter(|s| !lack.streams.contains_key(s.0)) {
                // A storage is lost once, not once for its count and once for its records.
                if path.strip_suffix("/Header").is_some_and(|s| have.streams.contains_key(&format!("{s}/Data")) && !lack.streams.contains_key(&format!("{s}/Data"))) {
                    continue;
                }
                let harmless = (*holds == 0).then_some("empty stream");
                self.add(&format!("Stream {}", general(path)), "", change, harmless, 1, || example(format!("{holds} bytes"), String::new()));
            }
        }
    }

    /// All groups, the largest first.
    pub fn groups(&self) -> Vec<Group> {
        let mut out: Vec<Group> = self
            .groups
            .iter()
            .map(|((kind, attr, change, harmless), (count, examples))| Group { kind: kind.clone(), attr: attr.clone(), change: *change, harmless: *harmless, count: *count, examples: examples.clone() })
            .collect();
        out.sort_by_key(|g| std::cmp::Reverse(g.count));
        out
    }

    /// The groups no harmless rule explains.
    pub fn losses(&self) -> Vec<Group> {
        self.groups().into_iter().filter(|g| g.harmless.is_none()).collect()
    }

    /// The report as text. Without `examples` it holds no text from the design's own values.
    pub fn text(&self, examples: bool) -> String {
        let losses = self.losses();
        let mut out = String::new();
        let sum = |f: fn(&Tally) -> usize| self.kinds.values().map(f).sum::<usize>();
        let _ = writeln!(out, "{} records before, {} after: {} pairs the same, {} pairs differ", sum(|t| t.before), sum(|t| t.after), sum(|t| t.same), sum(|t| t.differ));
        let _ = writeln!(out, "{} unexplained differences in {} groups", losses.iter().map(|g| g.count).sum::<usize>(), losses.len());
        for (kind, t) in &self.kinds {
            let of_kind: Vec<&Group> = losses.iter().filter(|g| g.kind == *kind).collect();
            if of_kind.is_empty() {
                continue;
            }
            let _ = writeln!(out, "\n{kind}: {} before, {} after, {} the same", t.before, t.after, t.same);
            of_kind.into_iter().for_each(|g| line(&mut out, g, examples));
        }
        let rest: Vec<&Group> = losses.iter().filter(|g| !self.kinds.contains_key(&g.kind)).collect();
        if !rest.is_empty() {
            let _ = writeln!(out, "\nWhole streams and files:");
            for g in rest {
                let _ = write!(out, "  {}:", g.kind);
                line(&mut out, g, examples);
            }
        }
        let _ = writeln!(out, "\nExplained differences:");
        let mut why: BTreeMap<&str, usize> = BTreeMap::new();
        for g in self.groups() {
            if let Some(h) = g.harmless {
                *why.entry(h).or_default() += g.count;
            }
        }
        for (h, n) in why {
            let _ = writeln!(out, "  {n:>8}  {h}: {}", reason(h).unwrap_or_default());
        }
        if !self.unparsed.is_empty() {
            let _ = writeln!(out, "\nCompared as bytes only: {}", self.unparsed.join(", "));
        }
        if !self.absent.is_empty() {
            let _ = writeln!(out, "\nNamed by the project but not there to compare: {}", self.absent.len());
        }
        out
    }

    pub fn json(&self) -> Json {
        let group = |g: Group| {
            let examples: Vec<Json> = g.examples.iter().map(|e| json!({"file": e.file, "object": e.object, "before": e.before, "after": e.after})).collect();
            json!({"kind": g.kind, "attribute": g.attr, "change": g.change.name(), "harmless": g.harmless, "count": g.count, "examples": examples})
        };
        let kinds: serde_json::Map<String, Json> = self.kinds.iter().map(|(k, t)| (k.clone(), json!({"before": t.before, "after": t.after, "same": t.same, "differ": t.differ}))).collect();
        json!({"groups": self.groups().into_iter().map(group).collect::<Vec<_>>(), "kinds": kinds, "unparsed": self.unparsed, "absent": self.absent})
    }
}

fn line(out: &mut String, g: &Group, examples: bool) {
    let what = if g.attr.is_empty() { String::new() } else { format!("  {}", g.attr) };
    let _ = writeln!(out, "  {:>8}  {}{what}", g.count, g.change.name());
    for e in g.examples.iter().filter(|_| examples) {
        let _ = writeln!(out, "              {} {}: {:?} -> {:?}", e.file, e.object, e.before, e.after);
    }
}

/// An attribute name with its running numbers as `#`, so `X1` and `X2` count together. Byte
/// offsets, flag bits and the version in a name (`V7_`, `2D`) stay.
fn general(attr: &str) -> String {
    if attr.contains("byte") || attr.starts_with("flag ") || attr.starts_with("Stream ") {
        return attr.into();
    }
    let c: Vec<char> = attr.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < c.len() {
        if c[i] == '{' {
            i = c[i..].iter().position(|&c| c == '}').map_or(c.len(), |n| i + n + 1);
            out.push_str("{#}");
        } else if c[i].is_ascii_digit() {
            let end = c[i..].iter().position(|c| !c.is_ascii_digit()).map_or(c.len(), |n| i + n);
            let version = i > 0 && matches!(c[i - 1], 'V' | 'v') && c.get(end) == Some(&'_') || c.get(end) == Some(&'D') && c.get(end + 1) != Some(&'I') && matches!(c[i], '2' | '3') && end == i + 1;
            let storage = attr.starts_with('/') && end < c.len();
            if version || storage {
                out.extend(&c[i..end]);
            } else {
                out.push('#');
            }
            i = end;
        } else {
            out.push(c[i]);
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn running_numbers_count_together() {
        for (name, group) in [("X12", "X#"), ("V7_LAYER3NAME", "V7_LAYER#NAME"), ("byte 44", "byte 44"), ("2DCONFIG1", "2DCONFIG#"), ("LAYER2DIELCONST", "LAYER#DIELCONST"), ("MODEL.2D.X", "MODEL.2D.X"), ("A{1-2}B", "A{#}B"), ("/Tracks6/Data", "/Tracks6/Data")] {
            assert_eq!(super::general(name), group);
        }
    }
}
