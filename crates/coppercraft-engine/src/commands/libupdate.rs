//! Tools > Update Footprint From Library, Update From PCB Libraries, and Re-Annotate: bring
//! board parts back in line with the library, and renumber designators by position.

use super::Len;
use crate::{Command, Error, Result, Sel, Session, params};
use coppercraft_model::pcb;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;

pub fn all() -> Vec<&'static Command> {
    vec![&UPDATE_FOOTPRINT, &UPDATE_ALL, &UPDATE_PREVIEW, &REANNOTATE]
}

#[derive(Deserialize)]
struct A {
    #[serde(default)]
    board: usize,
    designators: Option<Vec<String>>,
}

fn board(s: &Session, i: usize) -> Result<&pcb::Board> {
    s.project.boards.get(i).map(|x| &**x).ok_or_else(|| Error::Refused(format!("no board {i} (the project has {})", s.project.boards.len())))
}

/// Reload the footprint of each named part from the library by its footprint name. Parts whose
/// footprint is in no library are listed in `missing`.
fn update(s: &mut Session, board_i: usize, names: Vec<String>) -> Result<Value> {
    let b = board(s, board_i)?;
    let mut todo = vec![];
    let mut missing = vec![];
    for d in &names {
        let c = b.components.iter().find(|c| c.designator == *d).ok_or_else(|| Error::Refused(format!("no component {d} on the board")))?;
        let name = c.footprint.name.clone();
        if s.library.parts.iter().any(|p| p.footprint.name.eq_ignore_ascii_case(&name)) {
            todo.push((d.clone(), name, c.footprint.clone()));
        } else {
            missing.push(json!({"designator": d, "footprint": name}));
        }
    }
    let (mut updated, mut warnings) = (vec![], vec![]);
    for (d, name, before) in todo {
        let r = s.run("pcb.component.set", json!({"board": board_i, "designator": &d, "footprint": name}))?;
        for w in r["component"]["warnings"].as_array().into_iter().flatten() {
            if !warnings.contains(w) {
                warnings.push(w.clone());
            }
        }
        let after = board(s, board_i)?.components.iter().find(|c| c.designator == d).map(|c| &c.footprint);
        let pads = |f: &pcb::Footprint| f.items.iter().filter(|i| !matches!(i.kind, pcb::Kind::Text(_))).map(|i| (i.kind.clone(), i.net)).collect::<Vec<_>>();
        if after.is_some_and(|a| pads(a) != pads(&before) || a.bodies != before.bodies) {
            updated.push(d);
        }
    }
    Ok(json!({"updated": updated, "unchanged": names.len() - updated.len() - missing.len(), "missing": missing, "warnings": warnings}))
}

cmd!(UPDATE_FOOTPRINT, "pcb.tools.update_footprint_from_library", "Update Footprint From Library", "Reload the footprint of the selected board parts (or `designators`) from the library, by footprint name, after the library part was edited. Pad nets carry over by pad number; placement, designator and parameters stay. Returns the `updated` designators, how many were `unchanged`, and any whose footprint is in no library (`missing`).", edits: true,
    example: json!({"board": 0, "designators": ["R1"]}),
    run: |s, v| {
        let a: A = params("pcb.tools.update_footprint_from_library", v)?;
        let b = board(s, a.board)?;
        let names = a.designators.unwrap_or_else(|| s.selection.iter().filter_map(|x| match x {
            Sel::Board { board, id } if *board == a.board => b.components.iter().find(|c| c.id.0 == *id).map(|c| c.designator.clone()),
            _ => None,
        }).collect());
        if names.is_empty() {
            return Err(Error::Refused("select the parts to update first, or give `designators`".into()));
        }
        update(s, a.board, names)
    });

cmd!(UPDATE_ALL, "pcb.tools.update_from_pcb_libraries", "Update From PCB Libraries", "Reload every board part's footprint from the library, by footprint name, as Update Footprint From Library does for the selection. Returns the `updated` designators, how many were `unchanged`, and any whose footprint is in no library (`missing`).", edits: true,
    example: json!({"board": 0}),
    run: |s, v| {
        let a: A = params("pcb.tools.update_from_pcb_libraries", v)?;
        let names = board(s, a.board)?.components.iter().map(|c| c.designator.clone()).collect();
        update(s, a.board, names)
    });

cmd!(UPDATE_PREVIEW, "pcb.tools.update_from_library", "Update From Library (Preview)", "Show what reloading board parts from the library would change, then apply it. Without `apply` it only lists, per part, the pads added, removed or changed, a silkscreen or other graphics change, the body or 3D model change, and counts the unchanged; with `apply: true` the listed parts are reloaded as pcb.tools.update_footprint_from_library does (pad nets carry over by pad number). `designators` limits it; the default is every part on the board. Parts whose footprint is in no library are listed in `missing`.", edits: true,
    example: json!({"board": 0, "apply": false}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct P { #[serde(default)] board: usize, designators: Option<Vec<String>>, #[serde(default)] apply: bool }
        let a: P = params("pcb.tools.update_from_library", v)?;
        let b = board(s, a.board)?;
        if let Some(d) = a.designators.as_ref().and_then(|d| d.iter().find(|d| !b.components.iter().any(|c| c.designator == **d))) {
            return Err(Error::Refused(format!("no component {d} on the board")));
        }
        let (mut changes, mut missing, mut same) = (vec![], vec![], 0);
        for c in b.components.iter().filter(|c| a.designators.as_ref().is_none_or(|d| d.contains(&c.designator))) {
            let Some(p) = s.library.parts.iter().rev().find(|p| p.footprint.name.eq_ignore_ascii_case(&c.footprint.name)) else {
                missing.push(json!({"designator": c.designator, "footprint": c.footprint.name}));
                continue;
            };
            match super::libsync::footprint_changes(c, p) {
                Some(mut e) => {
                    e["designator"] = json!(c.designator);
                    e["footprint"] = json!(c.footprint.name);
                    changes.push(e);
                }
                None => same += 1,
            }
        }
        let names: Vec<String> = changes.iter().filter_map(|e| e["designator"].as_str().map(String::from)).collect();
        let applied = a.apply && !names.is_empty();
        let mut warnings = json!([]);
        if applied {
            warnings = update(s, a.board, names)?["warnings"].take();
        }
        Ok(json!({"applied": applied, "warnings": warnings, "changes": changes, "count": changes.len(), "up_to_date": same, "missing": missing,
            "next": if applied { "run pcb.drc: pads that moved or grew can break clearances" } else if changes.is_empty() { "nothing to update" } else { "pcb.tools.update_from_library {\"apply\": true} applies these" }}))
    });

/// The letters a designator starts with (R for R12, LED for LED3).
fn prefix(d: &str) -> &str {
    d.trim_end_matches(|c: char| c.is_ascii_digit() || c == '?')
}

cmd!(REANNOTATE, "pcb.tools.reannotate.re_annotate", "Re-Annotate", "Number the board's parts again by where they sit, so designators read in order across the board: `order` \"rows\" (the default: top row first, left to right, rows `band` apart, default 2.54 mm) or \"columns\" (left column first, top to bottom). Each prefix counts from 1, top side and bottom side together. Parts of a sheet used more than once (R1.1, R1.2) keep the names the schematic gives them, and their numbers are skipped. The schematic parts are renamed too, so the two stay linked. Returns the `renamed` pairs.", edits: true,
    example: json!({"board": 0, "order": "rows"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct R { #[serde(default)] board: usize, order: Option<String>, band: Option<Len> }
        let a: R = params("pcb.tools.reannotate.re_annotate", v)?;
        let band = a.band.map_or(2_540_000, |l| l.0).max(1);
        let columns = match a.order.as_deref() {
            None | Some("rows") => false,
            Some("columns") => true,
            Some(o) => return Err(Error::Refused(format!("`order` is \"rows\" or \"columns\", not \"{o}\""))),
        };
        let b = board(s, a.board)?;
        // Channel parts (R1.2) take their number from the sheet. Their names, and those of parts
        // that are not on this board yet, are not free.
        let channel = coppercraft_connect::channels::expand(&s.project).drawn_names();
        let on_board: HashSet<&str> = b.components.iter().map(|c| c.designator.as_str()).collect();
        let used: HashSet<String> = channel.iter().flat_map(|(n, d)| [n, d]).chain(s.project.sch_components().map(|(_, c)| &c.designator).filter(|d| !on_board.contains(d.as_str()))).cloned().collect();
        let own = |c: &coppercraft_model::pcb::Component| channel.contains_key(&c.designator) || coppercraft_connect::channels::linked_item(&c.unique_id).is_some();
        let used: HashSet<String> = used.into_iter().chain(b.components.iter().filter(|c| own(c)).map(|c| c.designator.clone())).collect();
        let mut parts: Vec<(String, i64, i64)> = b.components.iter().filter(|c| !own(c) && !prefix(&c.designator).is_empty()).map(|c| {
            let p = c.placement.at;
            if columns { (c.designator.clone(), p.x.div_euclid(band), -p.y) } else { (c.designator.clone(), -p.y.div_euclid(band), p.x) }
        }).collect();
        parts.sort_by(|x, y| (prefix(&x.0), x.1, x.2).cmp(&(prefix(&y.0), y.1, y.2)));
        let mut plan: Vec<(String, String)> = vec![];
        let mut count: Vec<(String, usize)> = vec![];
        for (d, _, _) in &parts {
            let pre = prefix(d).to_string();
            let k = count.iter().position(|(p, _)| *p == pre).unwrap_or_else(|| { count.push((pre.clone(), 0)); count.len() - 1 });
            let new = loop {
                count[k].1 += 1;
                let new = format!("{pre}{}", count[k].1);
                if !used.contains(&new) { break new }
            };
            if new != *d {
                plan.push((d.clone(), new));
            }
        }
        // Two steps so a new name never clashes with a part not yet renamed.
        for (i, (d, _)) in plan.iter().enumerate() {
            s.run("pcb.component.set", json!({"board": a.board, "designator": d, "new_designator": format!("{}?{}", prefix(d), i)}))?;
        }
        for (i, (d, new)) in plan.iter().enumerate() {
            s.run("pcb.component.set", json!({"board": a.board, "designator": format!("{}?{}", prefix(d), i), "new_designator": new}))?;
        }
        Ok(json!({"renamed": plan.iter().map(|(a, b)| json!([a, b])).collect::<Vec<_>>()}))
    });

#[cfg(test)]
mod tests {
    use crate::Session;
    use serde_json::json;

    fn board() -> Session {
        let mut s = Session::default();
        s.run("pcb.board.add", json!({"name": "B"})).unwrap();
        s.run("pcb.outline.rect", json!({"a": [0, 0], "b": ["50mm", "50mm"]})).unwrap();
        for (d, x, y) in [("R5", 30, 40), ("R2", 10, 40), ("R9", 20, 10), ("C3", 40, 10)] {
            s.run("pcb.place.footprint", json!({"part": "RES-0603", "at": [format!("{x}mm"), format!("{y}mm")], "designator": d})).unwrap();
        }
        s
    }

    fn designators(s: &Session) -> Vec<(String, i64)> {
        let mut v: Vec<(String, i64)> = s.project.boards[0].components.iter().map(|c| (c.designator.clone(), c.placement.at.x / 1_000_000)).collect();
        v.sort();
        v
    }

    #[test]
    fn re_annotate_numbers_by_rows_then_columns() {
        let mut s = board();
        s.run("pcb.tools.reannotate.re_annotate", json!({})).unwrap();
        assert_eq!(designators(&s), vec![("C1".into(), 40), ("R1".into(), 10), ("R2".into(), 30), ("R3".into(), 20)]);
        s.run("pcb.tools.reannotate.re_annotate", json!({"order": "columns"})).unwrap();
        assert_eq!(designators(&s), vec![("C1".into(), 40), ("R1".into(), 10), ("R2".into(), 20), ("R3".into(), 30)]);
        let r = s.run("pcb.tools.reannotate.re_annotate", json!({"order": "columns"})).unwrap();
        assert_eq!(r["renamed"].as_array().unwrap().len(), 0);
        assert!(s.run("pcb.tools.reannotate.re_annotate", json!({"order": "diagonal"})).is_err());
    }

    #[test]
    fn update_footprint_reloads_an_edited_footprint() {
        let mut s = board();
        // Change R2's footprint on the board as if the library had moved on since.
        let c = s.project.boards[0].components.iter_mut().find(|c| c.designator == "R2").unwrap();
        c.footprint.items.retain(|i| !matches!(i.kind, coppercraft_model::pcb::Kind::Pad(_)));
        let r = s.run("pcb.tools.update_footprint_from_library", json!({"designators": ["R2", "R5"]})).unwrap();
        assert_eq!(r["updated"], json!(["R2"]), "{r}");
        assert_eq!(r["unchanged"], 1);
        let pads = s.project.boards[0].components.iter().find(|c| c.designator == "R2").unwrap().footprint.items.iter().filter(|i| matches!(i.kind, coppercraft_model::pcb::Kind::Pad(_))).count();
        assert_eq!(pads, 2);
        let r = s.run("pcb.tools.update_from_pcb_libraries", json!({})).unwrap();
        assert_eq!(r["updated"].as_array().unwrap().len(), 0, "{r}");
        assert!(s.run("pcb.tools.update_footprint_from_library", json!({})).unwrap_err().to_string().contains("select the parts"));
    }
}
