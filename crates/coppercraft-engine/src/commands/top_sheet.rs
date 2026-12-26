//! The top sheet of a hierarchical design, which says what sheets are part of it.

use super::{sheet_mut, sheets::set_param};
use crate::{Command, Error, Result, Session, params};
use coppercraft_connect::top::{TOP_PARAM, candidates, left_out_names, top_sheet};
use serde::Deserialize;
use serde_json::{Value, json};

pub fn all() -> Vec<&'static Command> {
    vec![&SCH_TOP_SHEET]
}

cmd!(SCH_TOP_SHEET, "sch.set_top_sheet", "Top Sheet", "Name the top sheet of a hierarchical design: `sheet` (index or name), a sheet no sheet symbol opens. Only the sheets under it are then in the netlist, BOM and board; the others stay in the project as drawings, and `left_out` names them. `sheet` null uses every sheet again. An Altium project's own top sheet is read on import.", edits: true,
    example: json!({"sheet": 0}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { #[serde(default)] sheet: Value }
        let a: A = params("sch.set_top_sheet", v)?;
        s.project.params.retain(|p| !p.name.eq_ignore_ascii_case(TOP_PARAM));
        if a.sheet.is_null() {
            return Ok(json!({"top": null, "left_out": []}));
        }
        let i = super::docs::index(&a.sheet, s.project.sheets.iter().map(|d| d.name.as_str()), "sheet")?;
        let name = s.project.sheets[i].name.clone();
        let tops = candidates(&s.project);
        if tops.is_empty() {
            return Err(Error::Refused("the nets of this design do not follow its sheet symbols, so every sheet is part of it: it has no top sheet to set (sch.set_net_scope {\"scope\": \"Hierarchical\"} makes them follow)".into()));
        }
        let names = || tops.iter().map(|&t| s.project.sheets[t].name.as_str()).collect::<Vec<_>>().join(", ");
        if !tops.contains(&i) {
            return Err(Error::Refused(format!("{name} cannot be the top: a sheet symbol opens it, or it is empty. Choose one of: {}", names())));
        }
        set_param(&mut s.project.params, TOP_PARAM, name.clone());
        if top_sheet(&s.project) != Some(i) {
            return Err(Error::Refused(format!("another sheet is called {name} too: rename one first (sch.sheet.set {{\"sheet\": {i}, \"name\": ...}})")));
        }
        Ok(json!({"top": name, "left_out": left_out_names(&s.project)}))
    });

/// Rename a sheet. The top sheet stays the top.
pub(super) fn rename(s: &mut Session, sheet: usize, name: String) -> Result<()> {
    let top = top_sheet(&s.project) == Some(sheet);
    sheet_mut(s, sheet)?.name.clone_from(&name);
    if top {
        set_param(&mut s.project.params, TOP_PARAM, name);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::Session;
    use serde_json::json;

    /// Two sheets that could be the top, each with a symbol for the one child.
    fn two_tops() -> Session {
        let mut s = crate::session();
        let mut run = |id: &str, v| s.run(id, v).unwrap();
        run("project.new", json!({"name": "T"}));
        for name in ["Top", "Child", "Old"] {
            run("sch.sheet.add", json!({"name": name}));
        }
        run("sch.place.port", json!({"sheet": 1, "at": ["500mil", "1000mil"], "name": "SIG"}));
        for (sheet, d) in [(0, "R1"), (1, "R2"), (2, "R3")] {
            run("sch.place.part", json!({"sheet": sheet, "at": ["4000mil", "2000mil"], "part": "RES-0603", "designator": d}));
        }
        for sheet in [0, 2] {
            run("sch.place.sheet_symbol", json!({"sheet": sheet, "at": ["1600mil", "4000mil"], "child_sheet": "Child"}));
        }
        // The old top has another R1, as a copy of the sheet would.
        for i in &mut s.project.sheets[2].items {
            if let coppercraft_model::sch::Kind::Component(c) = &mut i.kind {
                c.designator = "R1".into();
            }
        }
        s
    }

    fn parts(s: &Session) -> Vec<String> {
        coppercraft_connect::channels::parts(&s.project).project.sch_components().map(|(_, c)| c.designator.clone()).collect()
    }

    fn top_errors(s: &mut Session) -> Vec<String> {
        let all = s.run("sch.erc", json!({})).unwrap();
        all["violations"].as_array().unwrap().iter().filter(|v| v["kind"] == "multiple_top_level").map(|v| v["message"].as_str().unwrap().to_string()).collect()
    }

    #[test]
    fn only_the_sheets_under_the_top_are_the_design() {
        let mut s = two_tops();
        assert_eq!(parts(&s), ["R1", "R2.1", "R1", "R2.2"], "both tops are compiled when none is named");
        assert!(top_errors(&mut s)[0].contains("Only one can be the top"));
        let r = s.run("sch.set_top_sheet", json!({"sheet": "Top"})).unwrap();
        assert_eq!(r["left_out"], json!(["Old"]));
        assert_eq!(parts(&s), ["R1", "R2"]);
        assert!(top_errors(&mut s)[0].contains("Top is used as the top, and what is not under it is in no netlist, BOM or board: Old"), "{:?}", top_errors(&mut s));
        // An unnumbered part on a sheet that is left out does not hold up Update PCB.
        s.run("sch.place.part", json!({"sheet": 2, "at": ["4000mil", "6000mil"], "part": "RES-0603", "designator": "R?"})).unwrap();
        s.run("pcb.board.add", json!({"name": "B"})).unwrap();
        s.run("pcb.update_from_schematic", json!({})).unwrap();
        let mut on: Vec<&str> = s.project.boards[0].components.iter().map(|c| c.designator.as_str()).collect();
        on.sort_unstable();
        assert_eq!(on, ["R1", "R2"]);
        // It stays the top under another name, and null takes the choice back.
        s.run("sch.sheet.set", json!({"sheet": 0, "name": "Main"})).unwrap();
        assert_eq!(parts(&s), ["R1", "R2"]);
        s.run("sch.set_top_sheet", json!({"sheet": null})).unwrap();
        assert_eq!(parts(&s).len(), 5);
    }

    #[test]
    fn a_sheet_that_cannot_be_the_top_is_refused_with_the_choice() {
        let mut s = two_tops();
        let e = s.run("sch.set_top_sheet", json!({"sheet": "Child"})).unwrap_err().to_string();
        assert!(e.contains("Choose one of: Top, Old"), "{e}");
        s.run("sch.set_net_scope", json!({"scope": "Global"})).unwrap();
        let e = s.run("sch.set_top_sheet", json!({"sheet": "Top"})).unwrap_err().to_string();
        assert!(e.contains("every sheet is part of it"), "{e}");
    }
}
