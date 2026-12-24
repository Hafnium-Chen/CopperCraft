//! One record of either side, and the comparison of two of them attribute by attribute.

use super::summary::Change;
use crate::pcb::units::parse_length;
use std::borrow::Cow;
use std::collections::HashMap;

pub(super) type Name = Cow<'static, str>;

/// The value of one attribute.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Value {
    Text(String),
    /// A whole number in the file's own length unit, so a step of one is a rounding.
    Length(i64),
    /// Any other whole number: a code, a count or a flag.
    Int(i64),
    Real(f64),
    /// A record of another table, by its place there.
    Ref(&'static str, Option<usize>),
    /// Something known by a number, with what that number stands for.
    Named(i64, String),
    Points(Vec<(f64, f64)>),
    /// The same field for every layer.
    List(Vec<i64>),
    /// Flags: every bit is an attribute of its own.
    Bits(u16),
    /// Bytes we have no name for, from this offset of the record.
    Bytes(usize, Vec<u8>),
}

impl Value {
    /// The value in a few characters, for an example.
    pub fn short(&self) -> String {
        let s = match self {
            Value::Text(s) => s.clone(),
            Value::Length(v) | Value::Int(v) => v.to_string(),
            Value::Real(v) => v.to_string(),
            Value::Ref(t, i) => i.map_or("none".into(), |i| format!("{t} {i}")),
            Value::Named(i, s) => format!("{i} ({s})"),
            Value::Points(p) => format!("{} points", p.len()),
            Value::List(v) => format!("{v:?}"),
            Value::Bits(v) => format!("{v:#06x}"),
            Value::Bytes(_, b) => format!("{} bytes", b.len()),
        };
        if s.chars().count() > 80 { s.chars().take(77).chain("...".chars()).collect() } else { s }
    }

    fn is_zero(&self) -> bool {
        match self {
            Value::Text(s) => matches!(s.trim(), "" | "F" | "FALSE" | "0" | "0.000"),
            Value::Length(v) | Value::Int(v) => *v == 0,
            // An owner number left out is 0, the first record of the sheet.
            Value::Ref(_, v) => v.is_none_or(|i| i == 0),
            _ => false,
        }
    }
}

/// One record: what it is called in the report, what it is paired by, and its attributes.
#[derive(Debug, Clone, Default)]
pub(super) struct Rec {
    /// Kind as the report shows it.
    pub kind: String,
    /// Only records of one class are ever paired.
    pub class: i64,
    pub owner: Option<(&'static str, usize)>,
    pub uid: Option<String>,
    pub name: String,
    /// Coordinates it is known by, in the file's own units.
    pub at: Vec<i64>,
    pub attrs: Vec<(Name, Value)>,
}

impl Rec {
    pub fn put(&mut self, name: impl Into<Name>, v: Value) {
        self.attrs.push((name.into(), v));
    }

    pub fn text(&self, key: &str) -> Option<&str> {
        self.attrs.iter().find_map(|(k, v)| match v {
            Value::Text(s) if k == key => Some(s.as_str()),
            _ => None,
        })
    }

    /// What an example calls it.
    pub fn label(&self) -> String {
        let at = self.at.iter().take(2).map(i64::to_string).collect::<Vec<_>>().join(",");
        let name: String = self.name.replace('\u{1}', " ").trim().chars().take(60).collect();
        match (name.is_empty(), at.is_empty()) {
            (false, _) => name,
            (true, false) => format!("at {at}"),
            (true, true) => String::new(),
        }
    }
}

/// Which file kind the records come from: a few rules hold for sheets only.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Format {
    Sheet,
    Board,
    Project,
}

/// Place on the left to place on the right, for every table paired so far.
pub(super) type Maps = HashMap<String, Vec<Option<usize>>>;

/// One attribute that differs.
pub(super) struct Diff<'a> {
    pub attr: Name,
    pub change: Change,
    pub harmless: Option<&'static str>,
    pub a: Option<&'a Value>,
    pub b: Option<&'a Value>,
}

/// Every attribute that differs between two paired records.
pub(super) fn differences<'a>(a: &'a Rec, b: &'a Rec, maps: &Maps, format: Format) -> Vec<Diff<'a>> {
    let mut out = vec![];
    if a.attrs.len() == b.attrs.len() && a.attrs.iter().zip(&b.attrs).all(|(x, y)| x.0 == y.0) {
        for ((k, x), (_, y)) in a.attrs.iter().zip(&b.attrs) {
            values(k, x, y, maps, &mut out);
        }
        excuse_plain_copies(&mut out, a, b);
        return out;
    }
    let right: HashMap<&str, &Value> = b.attrs.iter().map(|(k, v)| (k.as_ref(), v)).collect();
    let left: HashMap<&str, &Value> = a.attrs.iter().map(|(k, v)| (k.as_ref(), v)).collect();
    for (k, x) in &a.attrs {
        match right.get(k.as_ref()) {
            Some(y) => values(k, x, y, maps, &mut out),
            None => out.push(Diff { attr: unnamed(k, x), change: Change::Missing, harmless: one_sided(k, x, format), a: Some(x), b: None }),
        }
    }
    for (k, y) in b.attrs.iter().filter(|(k, _)| !left.contains_key(k.as_ref())) {
        out.push(Diff { attr: unnamed(k, y), change: Change::Extra, harmless: one_sided(k, y, format), a: None, b: Some(y) });
    }
    excuse_plain_copies(&mut out, a, b);
    out
}

/// What a stored count stands for when it is right.
pub(super) const COUNTED: &str = "the records of its own file";
/// The attribute that numbers a project section.
pub(super) const SECTION: &str = "section";

/// The flag bits of a board primitive that we know.
const FLAGS: &[(u16, &str)] = &[(0x04, "not locked"), (0x20, "tented on top"), (0x40, "tented at the bottom"), (0x200, "keepout")];

/// The report's name for a run of bytes only one side has.
fn unnamed(key: &Name, v: &Value) -> Name {
    match (v, key.split_once('@')) {
        (Value::Bytes(..), Some((part, at))) => format!("{part} bytes from {at}").trim_start().to_string().into(),
        _ => key.clone(),
    }
}

/// A plain copy that differs means nothing while the text it copies is the same.
fn excuse_plain_copies(found: &mut [Diff], a: &Rec, b: &Rec) {
    for d in found {
        if let Some(k) = d.attr.strip_suffix(PLAIN)
            && a.text(k).is_some_and(|t| b.text(k) == Some(t))
        {
            d.harmless = Some("plain copy");
        }
    }
}

/// Suffix of the attribute holding the plain copy of a `%UTF8%` text.
pub(super) const PLAIN: &str = " (plain copy)";
/// Suffix of the attribute holding data as compressed.
pub(super) const PACKED: &str = " (as compressed)";
/// Suffix of the attribute holding what a fixed-length name has after its end.
pub(super) const STALE: &str = " (after its end)";

/// Sheet attributes Altium does write when they are zero or false (counted over 47 public sheets),
/// or whose zero is text.
const WRITES_ZERO: &[&str] = &["PARTIDLOCKED", "DISPLAY_UNIT", "TEXT", "DESIGNATOR", "NAME", "SWAPIDPIN", "SWAPIDPART"];

/// Why an attribute that only one side has may mean nothing.
fn one_sided(key: &str, v: &Value, format: Format) -> Option<&'static str> {
    if key.ends_with(PACKED) {
        return Some("compression");
    }
    (format == Format::Sheet && v.is_zero() && !WRITES_ZERO.contains(&key)).then_some("zero left out")
}

/// Compare the two values of attribute `key`.
fn values<'a>(key: &Name, x: &'a Value, y: &'a Value, maps: &Maps, out: &mut Vec<Diff<'a>>) {
    let mut add = |attr: Name, change, harmless| out.push(Diff { attr, change, harmless, a: Some(x), b: Some(y) });
    let changed = (Change::Changed, None);
    let (change, harmless) = match (x, y) {
        (Value::Ref(t, i), Value::Ref(_, j)) => match (i, j) {
            (None, None) => return,
            (Some(i), Some(j)) if maps.get(*t).and_then(|m| m.get(*i)) == Some(&Some(*j)) => {
                if i == j {
                    return;
                }
                (Change::Changed, Some("record number"))
            }
            // A number past the end of the table names nothing, but it is the same number.
            (Some(i), Some(j)) if i == j && maps.get(*t).is_none_or(|m| *i >= m.len()) => return,
            _ => changed,
        },
        (Value::Named(i, s), Value::Named(j, t)) if s == t => {
            if i == j {
                return;
            }
            let why = if s == COUNTED {
                "record count"
            } else if key == SECTION {
                "section number"
            } else {
                "record number"
            };
            (Change::Changed, Some(why))
        }
        (Value::Bits(p), Value::Bits(q)) => {
            for bit in (0..16).map(|n| 1 << n).filter(|bit| (p ^ q) & bit != 0) {
                let name = FLAGS.iter().find(|f| f.0 == bit).map_or(String::new(), |f| format!(" ({})", f.1));
                add(format!("flag {bit:#x}{name}").into(), Change::Changed, None);
            }
            return;
        }
        (Value::List(p), Value::List(q)) if p != q && p.len() == q.len() && p.iter().zip(q).all(|(m, n)| m.abs_diff(*n) <= 1) => (Change::Rounded, None),
        (Value::Bytes(at, p), Value::Bytes(_, q)) => {
            // The key is `part@offset`, with nothing for the main part.
            let part = key.split('@').next().filter(|p| !p.is_empty()).map(|p| format!("{p} ")).unwrap_or_default();
            for (k, (m, n)) in p.iter().zip(q).enumerate() {
                if m != n {
                    add(format!("{part}byte {}", at + k).into(), Change::Changed, None);
                }
            }
            if p.len() != q.len() {
                let change = if q.len() < p.len() { Change::Missing } else { Change::Extra };
                add(format!("{part}bytes from {}", at + p.len().min(q.len())).into(), change, None);
            }
            return;
        }
        (Value::Length(p), Value::Length(q)) if p.abs_diff(*q) == 1 => (Change::Rounded, None),
        (Value::Points(p), Value::Points(q)) if p != q && p.len() == q.len() && p.iter().zip(q).all(|(m, n)| (m.0 - n.0).abs() <= 1.0 && (m.1 - n.1).abs() <= 1.0) => (Change::Rounded, None),
        (Value::Text(p), Value::Text(q)) if p != q && key.ends_with("_FRAC") && one_apart(p, q) => (Change::Rounded, None),
        (Value::Text(p), Value::Text(q)) if p != q => texts(p, q),
        _ if x == y => return,
        _ => changed,
    };
    let harmless = if key.ends_with(PACKED) {
        Some("compression")
    } else if key.ends_with(STALE) {
        Some("after the end")
    } else {
        harmless
    };
    add(key.clone(), change, harmless);
}

fn one_apart(p: &str, q: &str) -> bool {
    matches!((p.trim().parse::<i64>(), q.trim().parse::<i64>()), (Ok(p), Ok(q)) if p.abs_diff(q) == 1)
}

/// Two texts that differ: the same number, one unit apart, or simply changed.
fn texts(p: &str, q: &str) -> (Change, Option<&'static str>) {
    let mil = |s: &str| s.trim().strip_suffix("mil").and_then(|n| n.trim().parse::<f64>().ok());
    let plain = |s: &str| s.trim().parse::<f64>().ok();
    // A code such as 007 is not a number: only values with a point or an exponent, or a unit, are.
    let numeric = |s: &str| s.contains(['.', ' ']) || s.contains("E+") || s.contains("mil");
    if let Some((a, b)) = mil(p).zip(mil(q)).or_else(|| plain(p).zip(plain(q)))
        && (numeric(p) || numeric(q))
    {
        if a == b {
            return (Change::Changed, Some("number form"));
        }
        if let (true, Some(a), Some(b)) = (mil(p).is_some(), parse_length(p), parse_length(q))
            && a.abs_diff(b) <= 1
        {
            return (Change::Rounded, None);
        }
    }
    (Change::Changed, None)
}
