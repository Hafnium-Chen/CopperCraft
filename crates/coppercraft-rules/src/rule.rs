//! One rule: its ordered `KEY=VALUE` properties are the source of truth, so a rule read from a
//! file is written back exactly. Typed accessors read from and write into those properties.

use std::sync::OnceLock;

use crate::kind::RuleKind;
use crate::query::{ObjectInfo, ObjectKind, Query};
use crate::values::RuleValues;

/// A design rule.
#[derive(Debug, Clone)]
pub struct Rule {
    props: Vec<(String, String)>,
    compiled: OnceLock<Compiled>,
}

/// What rule lookups read on every object pair, parsed once and reset by any edit.
#[derive(Debug, Clone)]
struct Compiled {
    queries: (Query, Query),
    kind: RuleKind,
    enabled: bool,
    priority: i64,
}

impl PartialEq for Rule {
    fn eq(&self, other: &Rule) -> bool {
        self.props == other.props
    }
}

/// The object's type in Altium's advanced clearance table (its Hole column is about drills, which
/// clearance rules do not measure here).
fn object_type(o: &dyn ObjectInfo) -> Option<&'static str> {
    Some(match o.kind() {
        ObjectKind::Track => "Track",
        ObjectKind::Arc => "Arc",
        ObjectKind::Pad => if o.has_hole() { "THPad" } else { "SMDPad" },
        ObjectKind::Via => "Via",
        ObjectKind::Fill => "Fill",
        ObjectKind::Polygon => "Poly",
        ObjectKind::Region => "Region",
        ObjectKind::Text => "Text",
        ObjectKind::Component | ObjectKind::ComponentBody | ObjectKind::Other => return None,
    })
}

/// Keys every rule carries, in the order Altium writes them.
pub const COMMON_KEYS: &[&str] = &[
    "SELECTION",
    "LAYER",
    "LOCKED",
    "POLYGONOUTLINE",
    "USERROUTED",
    "UNIONINDEX",
    "RULEKIND",
    "NETSCOPE",
    "LAYERKIND",
    "SCOPE1EXPRESSION",
    "SCOPE2EXPRESSION",
    "NAME",
    "ENABLED",
    "PRIORITY",
    "COMMENT",
    "UNIQUEID",
    "DEFINEDBYLOGICALDOCUMENT",
];

/// Altium booleans are `TRUE` / `FALSE`.
pub fn parse_bool(s: &str) -> Option<bool> {
    match s.trim().to_ascii_uppercase().as_str() {
        "TRUE" | "T" | "1" => Some(true),
        "FALSE" | "F" | "0" => Some(false),
        _ => None,
    }
}

pub fn fmt_bool(b: bool) -> &'static str {
    if b { "TRUE" } else { "FALSE" }
}

impl Rule {
    /// A new rule with Altium's common keys and scopes `All`.
    pub fn new(kind: RuleKind, name: &str, priority: i64) -> Rule {
        let binary = kind.is_binary();
        let pairs: Vec<(String, String)> = COMMON_KEYS
            .iter()
            .map(|k| {
                let v = match *k {
                    "SELECTION" | "LOCKED" | "POLYGONOUTLINE" | "DEFINEDBYLOGICALDOCUMENT" => "FALSE".to_string(),
                    "USERROUTED" => "TRUE".to_string(),
                    "LAYER" => "UNKNOWN".to_string(),
                    "UNIONINDEX" => "0".to_string(),
                    "RULEKIND" => kind.name().to_string(),
                    "NETSCOPE" => "DifferentNets".to_string(),
                    "LAYERKIND" => "SameLayer".to_string(),
                    "SCOPE1EXPRESSION" => "All".to_string(),
                    "SCOPE2EXPRESSION" => if binary { "All" } else { "" }.to_string(),
                    "NAME" => name.to_string(),
                    "ENABLED" => "TRUE".to_string(),
                    "PRIORITY" => priority.to_string(),
                    "UNIQUEID" => new_unique_id(name, priority),
                    _ => String::new(),
                };
                ((*k).to_string(), v)
            })
            .collect();
        Rule::from_props(&pairs)
    }

    /// From the ordered pairs of a `.RUL` line or a PcbDoc Rules6 record.
    pub fn from_props(pairs: &[(String, String)]) -> Rule {
        Rule { props: pairs.to_vec(), compiled: OnceLock::new() }
    }

    /// The pairs, in order, exactly as read plus any edits.
    pub fn props(&self) -> &[(String, String)] {
        &self.props
    }

    pub fn to_props(&self) -> Vec<(String, String)> {
        self.props.clone()
    }

    /// Value of `key` (case-insensitive). Prefers the `%UTF8%KEY` variant when present.
    pub fn get(&self, key: &str) -> Option<&str> {
        let utf = |k: &str| k.len() == key.len() + 6 && k.as_bytes()[..6].eq_ignore_ascii_case(b"%UTF8%") && k.as_bytes()[6..].eq_ignore_ascii_case(key.as_bytes());
        self.props
            .iter()
            .find(|(k, _)| utf(k))
            .or_else(|| self.props.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)))
            .map(|(_, v)| v.as_str())
    }

    /// Set `key`, in place if it exists (and its `%UTF8%` twin), else appended.
    pub fn set(&mut self, key: &str, value: impl Into<String>) {
        let value = value.into();
        let utf = format!("%UTF8%{key}");
        let mut found = false;
        for (k, v) in &mut self.props {
            if k.eq_ignore_ascii_case(key) || k.eq_ignore_ascii_case(&utf) {
                *v = value.clone();
                found = true;
            }
        }
        if !found {
            self.props.push((key.to_string(), value));
        }
        self.compiled = OnceLock::new();
    }

    pub fn remove(&mut self, key: &str) {
        self.props.retain(|(k, _)| !k.eq_ignore_ascii_case(key));
        self.compiled = OnceLock::new();
    }

    /// A length property (`GAP`, `MINLIMIT`, ...), parsed.
    pub fn length(&self, key: &str) -> Option<crate::units::Length> {
        self.get(key).and_then(crate::units::parse_length).map(crate::units::Length)
    }

    /// Altium's advanced clearances, as pairs of object types with their gap in nanometres:
    /// `ClearanceObj_SMDPad-ClearanceObj_Via:72835;...`, in ten thousandths of a mil.
    fn object_clearances(&self) -> impl Iterator<Item = (&str, &str, i64)> {
        self.get("OBJECTCLEARANCES").unwrap_or("").split(';').filter_map(|e| {
            let (pair, gap) = e.split_once(':')?;
            let (a, b) = pair.split_once('-')?;
            Some((a.trim().strip_prefix("ClearanceObj_")?, b.trim().strip_prefix("ClearanceObj_")?, (gap.trim().parse::<i64>().ok()? * 254 + 50) / 100))
        })
    }

    /// The gap a Clearance rule asks between two objects it covers: the one for their two types in
    /// Altium's advanced table, else the minimum clearance. Two pads of one part need none when the
    /// rule says to ignore pad to pad clearances within a footprint.
    pub fn clearance_between(&self, a: &dyn ObjectInfo, b: &dyn ObjectInfo) -> Option<i64> {
        let pads = a.kind() == ObjectKind::Pad && b.kind() == ObjectKind::Pad;
        if pads && a.component().is_some() && a.component() == b.component() && self.get("IGNOREPADTOPADCLEARANCEINFOOTPRINT").and_then(parse_bool) == Some(true) {
            return Some(0);
        }
        let own = object_type(a).zip(object_type(b)).and_then(|(a, b)| self.object_clearances().find(|&(x, y, _)| (x, y) == (a, b) || (x, y) == (b, a)));
        own.map(|t| t.2).or_else(|| self.length("GAP").map(|l| l.0))
    }

    /// The most a Clearance rule asks between any two objects.
    pub fn widest_clearance(&self) -> Option<i64> {
        self.object_clearances().map(|t| t.2).chain(self.length("GAP").map(|l| l.0)).max()
    }

    pub fn kind(&self) -> RuleKind {
        self.compiled().kind.clone()
    }

    pub fn name(&self) -> &str {
        self.get("NAME").unwrap_or("")
    }

    pub fn set_name(&mut self, v: &str) {
        self.set("NAME", v);
    }

    /// Missing `ENABLED` counts as enabled.
    pub fn enabled(&self) -> bool {
        self.compiled().enabled
    }

    pub fn set_enabled(&mut self, v: bool) {
        self.set("ENABLED", fmt_bool(v));
    }

    /// 1 is the highest priority. Missing or bad values sort last.
    pub fn priority(&self) -> i64 {
        self.compiled().priority
    }

    pub fn set_priority(&mut self, v: i64) {
        self.set("PRIORITY", v.to_string());
    }

    pub fn comment(&self) -> &str {
        self.get("COMMENT").unwrap_or("")
    }

    pub fn set_comment(&mut self, v: &str) {
        self.set("COMMENT", v);
    }

    pub fn unique_id(&self) -> &str {
        self.get("UNIQUEID").unwrap_or("")
    }

    pub fn set_unique_id(&mut self, v: &str) {
        self.set("UNIQUEID", v);
    }

    pub fn scope1(&self) -> &str {
        self.get("SCOPE1EXPRESSION").unwrap_or("")
    }

    pub fn set_scope1(&mut self, v: &str) {
        self.set("SCOPE1EXPRESSION", v);
    }

    /// Second object scope; only meaningful for binary rules.
    pub fn scope2(&self) -> &str {
        self.get("SCOPE2EXPRESSION").unwrap_or("")
    }

    pub fn set_scope2(&mut self, v: &str) {
        self.set("SCOPE2EXPRESSION", v);
    }

    /// Typed values for this rule's kind.
    pub fn values(&self) -> RuleValues {
        RuleValues::read(self)
    }

    /// Write typed values. Keys whose current text already means the same value are untouched.
    pub fn set_values(&mut self, v: &RuleValues) {
        v.write(self);
    }

    /// Compiled scopes (parsed once, reset by any edit).
    pub fn queries(&self) -> &(Query, Query) {
        &self.compiled().queries
    }

    /// [`Rule::kind`] without a copy, for lookups.
    pub(crate) fn is_kind(&self, kind: &RuleKind) -> bool {
        &self.compiled().kind == kind
    }

    fn compiled(&self) -> &Compiled {
        self.compiled.get_or_init(|| Compiled {
            queries: (Query::parse_lenient(self.scope1()), Query::parse_lenient(self.scope2())),
            kind: RuleKind::parse(self.get("RULEKIND").unwrap_or("")),
            enabled: self.get("ENABLED").and_then(parse_bool).unwrap_or(true),
            priority: self.get("PRIORITY").and_then(|s| s.trim().parse().ok()).unwrap_or(i64::MAX),
        })
    }

    /// Warnings from parsing the scopes (unsupported functions, syntax errors).
    pub fn warnings(&self) -> Vec<String> {
        let (a, b) = self.queries();
        a.warnings.iter().chain(&b.warnings).map(|w| format!("rule {:?}: {w}", self.name())).collect()
    }

    /// Does the rule apply? Unary rules test `a` against scope 1. Binary rules test both
    /// orders; with no `b`, either scope matching `a` counts.
    pub fn applies(&self, a: &dyn ObjectInfo, b: Option<&dyn ObjectInfo>) -> bool {
        let (s1, s2) = self.queries();
        if !self.kind().is_binary() {
            return s1.matches(a);
        }
        match b {
            Some(b) => (s1.matches(a) && s2.matches(b)) || (s1.matches(b) && s2.matches(a)),
            None => s1.matches(a) || s2.matches(a),
        }
    }
}

/// An 8 letter id in Altium's style, derived from name and priority (deterministic).
fn new_unique_id(name: &str, priority: i64) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in name.bytes().chain(priority.to_le_bytes()) {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    (0..8)
        .map(|i| {
            let c = ((h >> (i * 5)) & 31) as u8 % 26;
            (b'A' + c) as char
        })
        .collect()
}
