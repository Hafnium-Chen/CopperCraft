//! Tools > Annotate Schematics: number designators in a chosen order, with a start index, a
//! suffix, a sheet scope and a proposed change list. Doc: https://www.altium.com/documentation/altium-designer/annotating-schematic-designators

use crate::{Error, Session};
use coppercraft_model::sch;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

/// The four Altium orders of processing (Y is up, so "up" is a larger y).
#[derive(Clone, Copy, Deserialize, Default, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Order {
    UpThenAcross,
    DownThenAcross,
    AcrossThenUp,
    #[default]
    AcrossThenDown,
}

impl Order {
    fn key(self, x: i64, y: i64) -> (i64, i64) {
        match self {
            Self::UpThenAcross => (x, y),
            Self::DownThenAcross => (x, -y),
            Self::AcrossThenUp => (y, x),
            Self::AcrossThenDown => (-y, x),
        }
    }
}

#[derive(Clone, Copy, Deserialize, Default, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Only {
    /// Parts whose designator still ends in `?`.
    #[default]
    Unannotated,
    /// Every part that is not locked, numbered again.
    All,
}

#[derive(Deserialize)]
#[serde(default)]
pub struct Opts {
    pub order: Order,
    pub start_index: u32,
    pub suffix: String,
    /// Sheet indices to annotate; empty means every sheet.
    pub sheets: Vec<usize>,
    pub only: Only,
    /// Plan the change list without applying it.
    pub preview: bool,
}

impl Default for Opts {
    fn default() -> Self {
        Self { order: Order::default(), start_index: 1, suffix: String::new(), sheets: vec![], only: Only::default(), preview: false }
    }
}

/// A part whose designator is locked keeps it (Altium: Lock Designators).
pub fn locked(c: &sch::Component) -> bool {
    coppercraft_model::param(&c.params, "DesignatorLocked").is_some_and(|v| v.eq_ignore_ascii_case("true") || v == "T")
}

/// Prefix of a designator: drop `?`, a numbered tail and any letter suffix after the number.
pub fn prefix(d: &str) -> String {
    let d = d.trim_end_matches('?');
    let lettered = d.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let d = if lettered.ends_with(|c: char| c.is_ascii_digit()) { lettered } else { d };
    d.trim_end_matches(|c: char| c.is_ascii_digit()).to_string()
}

/// (sheet, item index, new designator) for each part the options would change.
pub fn plan(project: &coppercraft_model::Project, o: &Opts) -> Vec<(usize, usize, String)> {
    let in_scope = |si: usize| o.sheets.is_empty() || o.sheets.contains(&si);
    let strip = prefix;
    let wanted = |c: &sch::Component| !locked(c) && (o.only == Only::All || c.designator.ends_with('?'));
    // Names that stay are taken; the rest are numbered in reading order, sheet by sheet.
    let mut used: HashSet<String> = HashSet::new();
    let mut todo: Vec<(usize, usize, (i64, i64))> = vec![];
    for (si, sheet) in project.sheets.iter().enumerate() {
        for (i, item) in sheet.items.iter().enumerate() {
            let sch::Kind::Component(c) = &item.kind else { continue };
            if in_scope(si) && wanted(c) {
                todo.push((si, i, o.order.key(c.placement.at.x, c.placement.at.y)));
            } else {
                used.insert(c.designator.clone());
            }
        }
    }
    todo.sort_by_key(|t| (t.0, t.2));
    // Units of one multi-unit part (U?A, U?B, or units already sharing U3) share a number.
    let mut groups: Vec<(String, String, Vec<u32>, String)> = vec![];
    let mut kept: HashMap<String, String> = HashMap::new();
    let mut out = vec![];
    for (si, i, _) in todo {
        let sch::Kind::Component(c) = &project.sheets[si].items[i].kind else { continue };
        let numbered = !c.designator.ends_with('?');
        if numbered && c.part_count > 1 && let Some(n) = kept.get(&c.designator) {
            out.push((si, i, n.clone()));
            continue;
        }
        let prefix = strip(&c.designator);
        let open = (!numbered && c.part_count > 1).then(|| groups.iter().position(|g| g.0 == prefix && g.1 == c.lib_ref && !g.2.contains(&c.part) && g.2.len() < c.part_count as usize)).flatten();
        let name = match open {
            Some(g) => {
                groups[g].2.push(c.part);
                groups[g].3.clone()
            }
            None => {
                let k = (o.start_index..).find(|k| !used.contains(&format!("{prefix}{k}{}", o.suffix))).unwrap_or(o.start_index);
                let name = format!("{prefix}{k}{}", o.suffix);
                used.insert(name.clone());
                if c.part_count > 1 {
                    groups.push((prefix, c.lib_ref.clone(), vec![c.part], name.clone()));
                }
                if numbered && c.part_count > 1 {
                    kept.insert(c.designator.clone(), name.clone());
                }
                name
            }
        };
        out.push((si, i, name));
    }
    out.retain(|(si, i, n)| matches!(&project.sheets[*si].items[*i].kind, sch::Kind::Component(c) if &c.designator != n));
    out
}

pub fn run(s: &mut Session, v: Value) -> Result<Value, Error> {
    let o: Opts = serde_json::from_value(v).map_err(|e| Error::Refused(format!("sch.tools.annotate: {e} (order: up_then_across, down_then_across, across_then_up, across_then_down; only: unannotated, reset, all)")))?;
    if let Some(&bad) = o.sheets.iter().find(|&&i| i >= s.project.sheets.len()) {
        return Err(Error::Refused(format!("no sheet {bad} (the project has {} sheets)", s.project.sheets.len())));
    }
    let plan = plan(&s.project, &o);
    let mut changes = vec![];
    for (si, i, new) in &plan {
        let item = &mut s.project.sheets[*si].items[*i];
        let id = item.id.0;
        let sch::Kind::Component(c) = &mut item.kind else { continue };
        let from = sch::part_designator(c);
        let old = std::mem::replace(&mut c.designator, new.clone());
        changes.push(json!({"sheet": si, "id": id, "from": from, "to": sch::part_designator(c)}));
        if o.preview {
            c.designator = old;
        }
    }
    Ok(json!({"annotated": plan.len(), "changes": changes, "preview": o.preview}))
}

#[cfg(test)]
mod tests {
    use crate::Session;
    use serde_json::json;

    /// Parts A (0,1000) B (1000,1000) C (0,0) D (1000,0) mil, all `R?`, in that order on the sheet.
    fn grid() -> Session {
        let mut s = Session::default();
        s.run("sch.sheet.add", json!({"name": "A"})).unwrap();
        for (x, y) in [(0, 1000), (1000, 1000), (0, 0), (1000, 0)] {
            s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": [format!("{x}mil"), format!("{y}mil")], "designator": "R?"})).unwrap();
        }
        s
    }

    fn names(s: &Session) -> Vec<String> {
        s.project.sch_components().map(|(_, c)| c.designator.clone()).collect()
    }

    #[test]
    fn each_order_numbers_the_same_grid_differently() {
        // Documented: [A top-left, B top-right, C bottom-left, D bottom-right].
        for (order, want) in [
            ("across_then_down", ["R1", "R2", "R3", "R4"]),
            ("across_then_up", ["R3", "R4", "R1", "R2"]),
            ("down_then_across", ["R1", "R3", "R2", "R4"]),
            ("up_then_across", ["R2", "R4", "R1", "R3"]),
        ] {
            let mut s = grid();
            s.run("sch.tools.annotate", json!({"order": order})).unwrap();
            assert_eq!(names(&s), want, "{order}");
        }
    }

    #[test]
    fn start_index_suffix_lock_and_scope() {
        let mut s = grid();
        let r = s.run("sch.tools.annotate", json!({"start_index": 10, "suffix": "x", "preview": true})).unwrap();
        assert_eq!(r["annotated"], 4);
        assert_eq!(r["changes"][0]["to"], "R10x");
        assert_eq!(names(&s), ["R?"; 4], "a preview changes nothing");
        s.run("sch.tools.annotate", json!({"start_index": 10, "suffix": "x"})).unwrap();
        assert_eq!(names(&s), ["R10x", "R11x", "R12x", "R13x"]);
        // Lock the first part and renumber everything: it keeps its name, the others avoid it.
        for item in &mut s.project.sheets[0].items {
            if let coppercraft_model::sch::Kind::Component(c) = &mut item.kind
                && c.designator == "R10x"
            {
                c.params.push(coppercraft_model::Param { name: "DesignatorLocked".into(), value: "true".into() });
            }
        }
        s.run("sch.tools.annotate", json!({"only": "all", "start_index": 10, "suffix": "x"})).unwrap();
        assert_eq!(names(&s), ["R10x", "R11x", "R12x", "R13x"]);
        s.run("sch.tools.annotate", json!({"only": "all"})).unwrap();
        assert_eq!(names(&s), ["R10x", "R1", "R2", "R3"]);
        // A scope of a sheet that does not exist is refused with the fix.
        assert!(s.run("sch.tools.annotate", json!({"sheets": [5]})).unwrap_err().to_string().contains("no sheet 5"));
    }

    #[test]
    fn the_units_of_one_part_share_a_number_and_separate_parts_do_not() {
        use coppercraft_model::{geom::{Placement, pt}, sch};
        let comp = |d: &str, lib: &str, part: u32, count: u32, y: i64| sch::Kind::Component(sch::Component {
            designator: d.into(), part, part_count: count, placement: Placement { at: pt(0, y), ..Default::default() }, symbol: Default::default(),
            lib_ref: lib.into(), description: String::new(), params: vec![], footprints: vec![], unique_id: String::new(), shown: None,
        });
        let mut s = Session::default();
        s.run("sch.sheet.add", json!({"name": "A"})).unwrap();
        // An op-amp's units A and B (still U?), a second op-amp (U?), and two parts that both say U1 and are not units of one part.
        for (d, lib, part, count, y) in [("U?", "OPA", 1, 2, 0), ("U?", "OPA", 2, 2, 10), ("U?", "OPA", 1, 2, 20), ("U?", "OPA", 2, 2, 30)] {
            crate::commands::push_sch(&mut s, 0, comp(d, lib, part, count, y)).unwrap();
        }
        s.run("sch.tools.annotate", json!({"order": "across_then_down"})).unwrap();
        let n = names(&s);
        assert_eq!(n[0], n[1], "units A and B of the first op-amp share a number: {n:?}");
        assert_eq!(n[2], n[3], "so do the second's: {n:?}");
        assert_ne!(n[0], n[2], "{n:?}");
        assert!(n.iter().all(|d| d.starts_with('U') && !d.contains('?')), "{n:?}");
    }
}
