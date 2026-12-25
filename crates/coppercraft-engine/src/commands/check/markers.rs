//! What No ERC markers cover.
//!
//! A marker with no `violation` covers every kind; `violation` is one kind, or several separated by
//! commas, and `connections` stands for all of the pin and wiring kinds.

use super::more::{CONNECTION_KINDS, NO_ERC_RULES};
use super::{ErcViolation, PinInfo, more};
use crate::Error;
use coppercraft_connect::Netlist;
use coppercraft_model::geom::Point;
use coppercraft_model::{Project, sch};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};

/// Whether a marker for `rule` covers violations of `kind`. One for `connection_problem` also covers
/// `similar_objects`, which was part of it.
fn fits(rule: Option<&str>, kind: &str) -> bool {
    rule.is_none_or(|r| r.split(',').map(str::trim).any(|r| r == kind || r == "connections" && CONNECTION_KINDS.contains(&kind) || r == "connection_problem" && kind == "similar_objects"))
}

struct Marker<'a> {
    at: Point,
    rule: Option<&'a str>,
    /// The blankets whose edge it is on.
    blankets: Vec<&'a sch::Blanket>,
    /// The wires and buses it is on, away from any pin end: it covers the whole of them.
    lines: Vec<&'a [Point]>,
    /// The nets of those wires: it covers what is reported about the whole net.
    nets: Vec<&'a str>,
}

/// Every marker of a project, by sheet.
#[derive(Default)]
pub(super) struct Markers<'a>(Vec<Vec<Marker<'a>>>);

impl<'a> Markers<'a> {
    pub(super) fn new(p: &'a Project, netlist: &'a Netlist, pins: &BTreeMap<(String, String), PinInfo>) -> Markers<'a> {
        let ends: HashSet<(usize, Point)> = pins.values().map(|pi| (pi.sheet, pi.at)).collect();
        Markers(p.sheets.iter().enumerate().map(|(si, sheet)| {
            sheet.items.iter().filter_map(|item| {
                let sch::Kind::NoErc { at, violation } = &item.kind else { return None };
                let mut m = Marker { at: *at, rule: violation.as_deref(), blankets: vec![], lines: vec![], nets: vec![] };
                for other in &sheet.items {
                    match &other.kind {
                        sch::Kind::Blanket(b) if crate::commands::blanket::on_edge(b, *at) => m.blankets.push(b),
                        sch::Kind::Wire { points, .. } | sch::Kind::Bus { points, .. } if more::on(points, *at) && !ends.contains(&(si, *at)) => {
                            m.lines.push(points);
                            m.nets.extend(netlist.items.get(&(si, other.id)).map(String::as_str));
                        }
                        _ => {}
                    }
                }
                Some(m)
            }).collect()
        }).collect())
    }

    /// Whether a marker covers a violation of `kind` at `at`.
    pub(super) fn waives(&self, sheet: usize, at: Point, kind: &str) -> bool {
        self.0.get(sheet).is_some_and(|list| list.iter().any(|m| {
            fits(m.rule, kind) && (m.at == at || m.blankets.iter().any(|b| b.contains(at)) || m.lines.iter().any(|l| more::on(l, at)))
        }))
    }

    /// Whether a marker covers this violation: at its spot, or on a wire of the net it is about.
    pub(super) fn waive(&self, v: &ErcViolation) -> bool {
        v.at.zip(v.items.first()).is_some_and(|(at, r)| self.waives(r.sheet, at, v.kind))
            || v.net.as_deref().is_some_and(|net| self.0.iter().flatten().any(|m| fits(m.rule, v.kind) && m.nets.contains(&net)))
    }
}

/// Whether a marker is at `at`, or on the edge of a blanket around it, for `kind`.
pub(super) fn marked(sheet: &sch::Sheet, at: Point, kind: &str) -> bool {
    sheet.items.iter().any(|i| {
        let sch::Kind::NoErc { at: m, violation } = &i.kind else { return false };
        fits(violation.as_deref(), kind)
            && (*m == at || sheet.items.iter().any(|b| matches!(&b.kind, sch::Kind::Blanket(b) if b.contains(at) && crate::commands::blanket::on_edge(b, *m))))
    })
}

/// The `violation` a marker is stored with, from one kind, a comma-separated list or an array of
/// them. A kind can be given by its id or by its name.
pub(in crate::commands) fn rules(v: &Value) -> Result<Option<String>, Error> {
    let texts: Vec<&str> = match v {
        Value::Null => vec![],
        Value::String(s) => vec![s],
        Value::Array(a) if a.iter().all(Value::is_string) => a.iter().filter_map(Value::as_str).collect(),
        _ => return Err(Error::Refused("`violation` is a kind such as \"pin_conflict\", or a list such as [\"pin_conflict\", \"no_load\"]".into())),
    };
    let mut out: Vec<&str> = vec![];
    for name in texts.iter().flat_map(|t| t.split(',')).map(str::trim).filter(|t| !t.is_empty()) {
        let Some((id, _)) = NO_ERC_RULES.iter().find(|(id, title)| *id == name || title.eq_ignore_ascii_case(name)) else {
            return Err(Error::Refused(format!("`{name}` cannot be waived by a marker; choose a kind that is found at a spot on the sheet, such as `unconnected_pin` or `pin_conflict` (sch.erc.options lists every kind), or turn a kind off for the whole project with sch.erc.set_level")));
        };
        if !out.contains(id) {
            out.push(id);
        }
    }
    Ok((!out.is_empty()).then(|| out.join(",")))
}
