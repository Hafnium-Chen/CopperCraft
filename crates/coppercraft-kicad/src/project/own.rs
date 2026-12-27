//! What pads say for themselves: a clearance, and how zones join them. Each becomes a pad class
//! with a rule for it.

use super::board::Cx;
use super::pad::number;
use crate::import::child_text;
use crate::sexpr::Node;
use coppercraft_model::pcb::{PadClass, Rule, RuleKind};
use std::collections::BTreeMap;

/// How zones join a pad, where it does not leave that to them. Lengths are nanometres.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Joins {
    style: Option<&'static str>,
    width: Option<i64>,
    gap: Option<i64>,
    diagonal: bool,
}

type Said = (Option<i64>, Option<Joins>);

#[derive(Default)]
pub(super) struct Own {
    /// The designator, clearance and way of joining of the part being read.
    part: (String, Option<f64>, Option<String>),
    /// What the pads of each full name (`U1-3`) say, once for every pad of that name.
    pads: BTreeMap<String, Vec<Said>>,
}

fn nm(mm: f64) -> i64 {
    coppercraft_model::geom::mm(mm)
}

/// The rules made of what pads say, and the classes they are for.
#[derive(Default)]
pub(super) struct Made {
    pub classes: Vec<PadClass>,
    pub clearances: Vec<Rule>,
    pub joins: Vec<Rule>,
}

impl Cx<'_> {
    pub fn part_says(&mut self, n: &Node, designator: &str) {
        self.own.part = (designator.into(), number(n, "clearance").filter(|c| *c > 0.0), child_text(n, "zone_connect").map(String::from));
    }

    /// Keeps what the copper pad `n` says; `drilled` ones and those of an odd form differ.
    pub fn pad_says(&mut self, n: &Node, who: &str, drilled: bool, drawn: bool) {
        let name = n.arg(0).unwrap_or("");
        let (part, gap, way) = &self.own.part;
        let gap = number(n, "clearance").filter(|c| *c > 0.0).or(*gap).map(nm);
        let style = match child_text(n, "zone_connect").or(way.as_deref()) {
            Some("0") => Some("NoConnect"),
            Some("1") => Some("Relief"),
            Some("2") => Some("Direct"),
            Some("3") => Some(if drilled { "Relief" } else { "Direct" }),
            _ => None,
        };
        let length = |name: &str| number(n, name).filter(|v| *v > 0.0).map(nm);
        let joins = Joins {
            style, width: length("thermal_bridge_width"), gap: length("thermal_gap"),
            diagonal: number(n, "thermal_bridge_angle").is_some_and(|a| (a.rem_euclid(90.0) - 45.0).abs() < 0.5),
        };
        let joins = (joins.style.is_some() || joins.width.is_some() || joins.gap.is_some() || joins.diagonal).then_some(joins);
        if part.is_empty() || name.is_empty() {
            if gap.is_some() || joins.as_ref().is_some_and(|j| j.style.is_some()) {
                self.notes.note("a pad with no name, or of a part with none, has its own clearance or way of joining zones, which is not kept", who);
            }
            return;
        }
        if drawn && gap.is_some() {
            self.notes.note("a pad's own clearance is kept for its main shape only, not for the copper drawn onto it", who);
        }
        let member = format!("{part}-{name}");
        self.own.pads.entry(member).or_default().push((gap, joins));
    }

    /// The classes and rules of what the pads read say. No gap is below `least` millimetres.
    pub fn own_rules(&mut self, least: f64) -> Made {
        let (mut gaps, mut ways): (BTreeMap<i64, Vec<String>>, BTreeMap<Joins, Vec<String>>) = Default::default();
        for (pad, said) in std::mem::take(&mut self.own.pads) {
            let who = pad.replacen('-', ".", 1);
            // Pads of one name are one here.
            if let Some(gap) = said.iter().filter_map(|s| s.0).max() {
                if said.iter().any(|s| s.0.is_none()) {
                    self.notes.note("pads of one name do not all have their own clearance, so it is not kept; add a clearance rule for it", &who);
                } else {
                    if said.iter().any(|s| s.0 != Some(gap)) {
                        self.notes.note("pads of one name have different clearances of their own, and all keep the largest", &who);
                    }
                    gaps.entry(gap.max(nm(least))).or_default().push(pad.clone());
                }
            }
            let first = &said[0].1;
            if said.iter().any(|s| s.1 != *first) {
                self.notes.note("pads of one name join zones in different ways, so they join as the polygon says when that is poured again", &who);
            } else if let Some(way) = first {
                ways.entry(way.clone()).or_default().push(pad);
            }
        }
        let mut out = Made::default();
        let mut class = |name: String, pads: Vec<String>| {
            let scope = format!("InPadClass('{name}')");
            out.classes.push(PadClass { name, pads });
            scope
        };
        let text = |nm: i64| format!("{}mm", nm as f64 / 1e6);
        // Of two pads the larger gap decides, so it goes first.
        for (gap, pads) in gaps.into_iter().rev() {
            let name = format!("PadClearance_{}", text(gap));
            let mut r = Rule::new(RuleKind::Clearance, &name, 1);
            r.set_scope1(&class(name, pads));
            r.set_scope2("All");
            ["GAP", "GENERICCLEARANCE"].iter().for_each(|k| r.set(k, text(gap)));
            out.clearances.push(r);
        }
        for (i, (way, pads)) in ways.into_iter().enumerate() {
            let name = format!("PadConnect_{}", i + 1);
            let mut r = Rule::new(RuleKind::PolygonConnect, &name, 1);
            r.set_scope1(&class(name, pads));
            r.set("OVERPOUR", "TRUE");
            if let Some(style) = way.style {
                r.set("CONNECTSTYLE", style);
            }
            for (key, v) in [("RELIEFCONDUCTORWIDTH", way.width), ("AIRGAPWIDTH", way.gap)] {
                if let Some(v) = v {
                    r.set(key, text(v));
                }
            }
            if way.diagonal {
                r.set("POLYGONRELIEFANGLE", "45 Angle");
            }
            out.joins.push(r);
        }
        out
    }
}
