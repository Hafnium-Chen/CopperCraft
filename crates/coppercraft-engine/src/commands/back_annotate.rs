//! Back Annotate Schematics and Import Component Designators: carry new designators into every
//! sheet in one undo step. The mapping comes from the board (parts linked by unique id, plus the
//! renames `sch.update_from_pcb` finds), from an explicit list, or from a text file.

use crate::{Command, Error, Session, params};
use coppercraft_model::sch;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub fn all() -> Vec<&'static Command> {
    vec![&SCH_BACK_ANNOTATE]
}

/// `Current New` pairs, one per line; `=`, `->`, commas and tabs also separate. `;` and `#` start
/// a comment, and `[Section]` header lines are skipped.
pub(crate) fn parse_mapping(text: &str) -> Result<Vec<(String, String)>, Error> {
    let mut out = vec![];
    for (n, line) in text.lines().enumerate() {
        let line = line.split([';', '#']).next().unwrap_or("").trim();
        if line.is_empty() || line.starts_with('[') {
            continue;
        }
        let spaced = line.replace("->", " ").replace(['=', ',', '\t'], " ");
        let mut t = spaced.split_whitespace();
        match (t.next(), t.next(), t.next()) {
            (Some(a), Some(b), None) => out.push((a.to_string(), b.to_string())),
            _ => return Err(Error::Refused(format!("line {} is not a pair of designators ('{line}'); write each as `Current New`", n + 1))),
        }
    }
    Ok(out)
}

/// Designator changes the board implies: parts linked by unique id, then renames found by
/// `sch.update_from_pcb` (a board part the schematic lacks matched by footprint and nets).
fn from_board(s: &Session, board: usize) -> Result<(Vec<(String, String)>, Vec<String>), Error> {
    let b = s.project.boards.get(board).ok_or_else(|| Error::Refused(format!("no board {board}; add one with pcb.board.add")))?;
    let mut out: Vec<(String, String)> = vec![];
    let design = coppercraft_connect::channels::parts(&s.project);
    for c in b.components.iter().filter(|c| !c.unique_id.is_empty()) {
        if let Some((_, p)) = design.project.sch_components().find(|(_, p)| p.unique_id == c.unique_id)
            && p.designator != c.designator
            && !out.iter().any(|(f, _)| *f == p.designator)
        {
            out.push((p.designator.clone(), c.designator.clone()));
        }
    }
    for (from, to) in super::backanno::board_renames(s, b) {
        if !out.iter().any(|(f, _)| *f == from) {
            out.push((from, to));
        }
    }
    out.retain(|(f, t)| f != t);
    Ok(super::channels::drawn_renames(s, out))
}

cmd!(SCH_BACK_ANNOTATE, "sch.back_annotate", "Back Annotate Schematics", "Give schematic parts the designators they have somewhere else, on every sheet at once and as one undo step. Source: `file` (text, one `Current New` pair per line, which is also Import Component Designators), `mapping` (a list of {from, to}), or by default the board `board` (parts linked by unique id, plus renames Update Schematics in Project finds). Swaps such as R1 to R2 and R2 to R1 are fine. It refuses when a new designator is already used by a part that is not itself being renamed, or when a Current designator does not exist. `preview: true` only returns the change list.", edits: true,
    example: json!({"mapping": [{"from": "R1", "to": "R2"}, {"from": "R2", "to": "R1"}], "preview": true}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct Pair { from: String, to: String }
        #[derive(Deserialize)]
        struct A { #[serde(default)] board: usize, mapping: Option<Vec<Pair>>, file: Option<String>, #[serde(default)] preview: bool }
        let a: A = params("sch.back_annotate", v)?;
        let mut warnings = vec![];
        let pairs: Vec<(String, String)> = match (&a.mapping, &a.file) {
            (Some(m), _) => m.iter().map(|p| (p.from.clone(), p.to.clone())).collect(),
            (None, Some(f)) => parse_mapping(&std::fs::read_to_string(f).map_err(|e| Error::Refused(format!("cannot read {f}: {e}")))?)?,
            _ => {
                let (pairs, why) = from_board(s, a.board)?;
                warnings = why;
                pairs
            }
        };
        let pairs: Vec<(String, String)> = pairs.into_iter().filter(|(f, t)| f != t).collect();
        let existing: BTreeSet<String> = s.project.sch_components().map(|(_, c)| c.designator.clone()).collect();
        let mut map: BTreeMap<&str, &str> = BTreeMap::new();
        for (f, t) in &pairs {
            if !existing.contains(f) {
                return Err(super::channels::no_component(&s.project, f, &format!("no part {f} in the schematic (Current column); check the designator or run Annotate first")));
            }
            if map.insert(f, t).is_some() {
                return Err(Error::Refused(format!("{f} is renamed twice in the mapping; keep one line per Current designator")));
            }
        }
        let mut seen: BTreeMap<&str, &str> = BTreeMap::new();
        for (f, t) in &map {
            if let Some(other) = seen.insert(t, f) {
                return Err(Error::Refused(format!("{other} and {f} would both become {t}; give them different designators")));
            }
            if existing.contains(*t) && !map.contains_key(t) {
                return Err(Error::Refused(format!("{f} cannot become {t}: a part {t} already exists and is not being renamed; rename that one too or pick another designator")));
            }
        }
        let mut changes = vec![];
        for (sheet, doc) in s.project.sheets.iter().enumerate() {
            for item in &doc.items {
                if let sch::Kind::Component(c) = &item.kind && let Some(t) = map.get(c.designator.as_str()) {
                    changes.push(json!({"sheet": sheet, "id": item.id.0, "from": c.designator, "to": t}));
                }
            }
        }
        if !a.preview {
            let owned: BTreeMap<String, String> = map.iter().map(|(f, t)| (f.to_string(), t.to_string())).collect();
            for item in s.project.sheets.iter_mut().flat_map(|d| d.items.iter_mut()) {
                if let sch::Kind::Component(c) = &mut item.kind && let Some(t) = owned.get(&c.designator) {
                    c.designator = t.clone();
                }
            }
        }
        let mut out: Value = json!({"renamed": map.len(), "changes": changes, "preview": a.preview});
        if !warnings.is_empty() {
            out["warnings"] = json!(warnings);
        }
        Ok(out)
    });

#[cfg(test)]
mod tests {
    use crate::Session;
    use coppercraft_model::Project;
    use serde_json::json;

    fn session() -> Session {
        let mut s = Session::new(Project::new("t"));
        s.run("sch.sheet.add", json!({"name": "Main"})).unwrap();
        for (d, x) in [("R1", 1000), ("R2", 2000)] {
            s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": [format!("{x}mil"), "1000mil"], "designator": d})).unwrap();
        }
        s.run("sch.connect", json!({"from": "R1.2", "to": "R2.1"})).unwrap();
        for (t, x) in [("A", 800), ("M", 1800), ("B", 2200)] {
            s.run("sch.place.net_label", json!({"sheet": 0, "at": [format!("{x}mil"), "1000mil"], "text": t})).unwrap();
        }
        s.run("pcb.board.add", json!({"name": "Main"})).unwrap();
        s.run("pcb.update_from_schematic", json!({})).unwrap();
        s
    }

    fn nets(s: &Session) -> Vec<Option<String>> {
        let n = coppercraft_connect::netlist(&s.project);
        ["R1", "R2"].iter().flat_map(|d| ["1", "2"].map(|p| n.net_of(d, p).map(str::to_string))).collect()
    }

    #[test]
    fn swapping_two_designators_on_the_board_back_annotates_and_the_netlist_follows_the_parts() {
        let mut s = session();
        s.run("sch.tools.reset_unique_identifiers", json!({})).unwrap();
        let before = nets(&s);
        // Swap the names on the board (an Altium Reannotate does this).
        for c in &mut s.project.boards[0].components {
            c.designator = if c.designator == "R1" { "R2".into() } else { "R1".into() };
        }
        let r = s.run("sch.back_annotate", json!({"preview": true})).unwrap();
        assert_eq!(r["changes"].as_array().unwrap().len(), 2, "{r}");
        let undo = s.undo.len();
        let r = s.run("sch.back_annotate", json!({})).unwrap();
        assert_eq!(r["renamed"], 2, "{r}");
        assert_eq!(s.undo.len(), undo + 1);
        // The former R1 is R2 now, so each part keeps its nets under its new name.
        let after = nets(&s);
        assert_eq!(after[0..2], before[2..4]);
        assert_eq!(after[2..4], before[0..2]);
        assert_eq!(s.run("sch.back_annotate", json!({})).unwrap()["renamed"], 0);
    }

    #[test]
    fn clashes_and_missing_parts_are_refused_and_a_file_is_a_mapping() {
        let mut s = session();
        let e = s.run("sch.back_annotate", json!({"mapping": [{"from": "R1", "to": "R2"}]})).unwrap_err().to_string();
        assert!(e.contains("R2 already exists"), "{e}");
        let e = s.run("sch.back_annotate", json!({"mapping": [{"from": "R9", "to": "R3"}]})).unwrap_err().to_string();
        assert!(e.contains("no part R9"), "{e}");
        let dir = std::env::temp_dir().join("cc_back_annotate_test.was");
        std::fs::write(&dir, "[Designators]\n; current new\nR1 R5\nR2 -> R6\n").unwrap();
        s.run("sch.back_annotate", json!({"file": dir.to_str().unwrap()})).unwrap();
        let _ = std::fs::remove_file(&dir);
        let names: Vec<String> = s.project.sch_components().map(|(_, c)| c.designator.clone()).collect();
        assert_eq!(names, ["R5", "R6"]);
    }
}
