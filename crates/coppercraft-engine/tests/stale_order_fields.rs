//! A replaced part must not be ordered by the old part's numbers (R135, R139).

use coppercraft_engine::Session;
use serde_json::{Value, json};

/// R1, a 10k 0603 with its own MPN and LCSC number, on a sheet and a board.
fn placed() -> Session {
    let mut s = coppercraft_engine::session();
    s.run("sch.sheet.add", json!({"name": "Main"})).unwrap();
    s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["1000mil", "1000mil"], "designator": "R1", "value": "10k", "mpn": "RC0603FR-0710KL"})).unwrap();
    s.run("sch.set_param", json!({"designator": "R1", "name": "LCSC", "value": "C98220"})).unwrap();
    s.run("pcb.board.add", json!({"name": "B"})).unwrap();
    s.run("pcb.update_from_schematic", json!({})).unwrap();
    s
}

fn bom(s: &mut Session) -> String {
    s.run("reports.bill_of_materials", json!({"columns": ["Designator", "MPN", "Supplier PN", "LCSC Part #"]})).unwrap()["rows"].to_string()
}

#[test]
fn a_swapped_part_is_not_ordered_by_the_old_numbers() {
    let mut s = placed();
    let before = serde_json::to_value(&s.project).unwrap();
    let steps = |s: &mut Session| s.run("edit.history", json!({})).unwrap()["undo"].as_array().unwrap().len();
    let had = steps(&mut s);
    s.run("sch.tools.swap_parts", json!({"designators": ["R1"], "part": "RES-0805"})).unwrap();
    assert_eq!(steps(&mut s), had + 1, "one undo step");
    for when in ["after the swap", "after another update"] {
        let rows = bom(&mut s);
        assert!(!rows.contains("C98220") && !rows.contains("RC0603FR-0710KL"), "{when}: {rows}");
        s.run("pcb.update_from_schematic", json!({})).unwrap();
    }
    // Two updates and the swap.
    s.undo();
    s.undo();
    s.undo();
    assert_eq!(serde_json::to_value(&s.project).unwrap(), before);
}

/// The board does not show the old value until the next Update PCB.
#[test]
fn a_swapped_part_has_its_new_value_on_the_board() {
    let mut s = placed();
    s.run("sch.tools.swap_parts", json!({"designators": ["R1"], "part": "CAP-0603"})).unwrap();
    let on_sheet = s.project.sch_components().next().unwrap().1.params.clone();
    let value = |p: &[coppercraft_model::Param]| coppercraft_model::param(p, "Value").map(str::to_string);
    assert_eq!((value(&on_sheet).as_deref(), value(&s.project.boards[0].components[0].params).as_deref()), (Some("100n"), Some("100n")));
}

fn warnings(r: &Value) -> Vec<String> {
    r["warnings"].as_array().unwrap().iter().map(|w| w.as_str().unwrap_or_default().to_string()).collect()
}

#[test]
fn an_order_number_left_only_on_the_board_is_warned_about() {
    let mut s = placed();
    assert!(!warnings(&s.run("pcb.update_from_schematic", json!({})).unwrap()).iter().any(|w| w.contains("not on the schematic")));
    for c in s.project.sheets[0].items.iter_mut() {
        if let coppercraft_model::sch::Kind::Component(c) = &mut c.kind {
            c.params.retain(|p| p.name != "LCSC");
        }
    }
    let said = warnings(&s.run("pcb.update_from_schematic", json!({})).unwrap());
    let w: Vec<&String> = said.iter().filter(|w| w.contains("not on the schematic")).collect();
    assert_eq!(w.len(), 1, "{said:?}");
    assert!(w[0].contains("R1: LCSC C98220"), "{w:?}");
    // It is kept: an imported board may have parameters of its own.
    assert!(bom(&mut s).contains("C98220"));
    // Setting it empty on the sheet clears it.
    s.run("sch.set_param", json!({"designator": "R1", "name": "LCSC", "value": ""})).unwrap();
    let said = warnings(&s.run("pcb.update_from_schematic", json!({})).unwrap());
    assert!(!said.iter().any(|w| w.contains("not on the schematic")), "{said:?}");
    assert!(!bom(&mut s).contains("C98220"));
}

/// What design.check says under `board_matches_schematic` (R143).
fn out_of_step(s: &mut Session, board: u64) -> Vec<String> {
    let v = s.run("design.check", json!({"board": board})).unwrap();
    let c = v["checks"].as_array().unwrap().iter().find(|c| c["name"] == "board_matches_schematic").unwrap();
    assert_eq!(c["fix"], "pcb.update_from_schematic {}");
    c["details"].as_array().unwrap().iter().map(|d| d.as_str().unwrap().to_string()).collect()
}

fn set(s: &mut Session, designator: &str, name: &str, value: &str) {
    s.run("sch.set_param", json!({"designator": designator, "name": name, "value": value})).unwrap();
}

#[test]
fn a_field_changed_on_the_schematic_fails_the_check_until_the_pcb_is_updated() {
    let mut s = placed();
    assert_eq!(out_of_step(&mut s, 0), Vec::<String>::new());
    set(&mut s, "R1", "MPN", "NEW-R1");
    set(&mut s, "R1", "Value", "12k");
    set(&mut s, "R1", "LCSC", "");
    // A field the board does not have yet is taken from the schematic by the BOM.
    set(&mut s, "R1", "Supplier", "Acme");
    assert_eq!(out_of_step(&mut s, 0), [
        "R1: Value is `10k` on the board but `12k` in the schematic",
        "R1: MPN is `RC0603FR-0710KL` on the board but `NEW-R1` in the schematic",
        "R1: LCSC is `C98220` on the board but empty in the schematic",
    ]);
    s.run("pcb.update_from_schematic", json!({})).unwrap();
    assert_eq!(out_of_step(&mut s, 0), Vec::<String>::new());
    // A field only the board has, or an empty one against none, is not a difference.
    s.project.boards[0].components[0].params.retain(|p| p.name != "Supplier");
    set(&mut s, "R1", "Supplier", "");
    s.project.boards[0].components[0].params.push(coppercraft_model::Param { name: "Supplier PN".into(), value: "X1".into() });
    assert_eq!(out_of_step(&mut s, 0), Vec::<String>::new());
}

#[test]
fn every_copy_on_a_panel_is_compared_with_its_part() {
    let mut s = coppercraft_engine::session();
    s.run_script(&serde_json::from_str(include_str!("../../../examples/led-board/design.json")).unwrap()).unwrap();
    let panel = s.run("pcb.panel.new", json!({"board": 0, "rows": 1, "cols": 2})).unwrap()["board"].as_u64().unwrap();
    assert_eq!(out_of_step(&mut s, panel), Vec::<String>::new());
    set(&mut s, "R1", "MPN", "NEW-R1");
    let said = out_of_step(&mut s, panel);
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(said.iter().all(|d| d.starts_with("R1") && d.contains("`NEW-R1` in the schematic")), "{said:?}");
    s.run("pcb.update_from_schematic", json!({"board": 0})).unwrap();
    assert_eq!(out_of_step(&mut s, panel), Vec::<String>::new());
}

#[test]
fn an_imported_altium_project_is_in_step() {
    let dir = std::env::temp_dir().join(format!("coppercraft-r143-{}", std::process::id()));
    let mut from = coppercraft_engine::session();
    from.run_script(&serde_json::from_str(include_str!("../../../examples/led-board/design.json")).unwrap()).unwrap();
    from.run("export.altium", json!({"dir": dir})).unwrap();
    let prj = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("prjpcb"))).unwrap();
    let mut s = coppercraft_engine::session();
    s.run("project.import_altium", json!({"path": prj})).unwrap();
    assert_eq!(out_of_step(&mut s, 0), Vec::<String>::new());
    set(&mut s, "R1", "Value", "12k");
    s.run("pcb.update_from_schematic", json!({})).unwrap();
    assert_eq!(out_of_step(&mut s, 0), Vec::<String>::new());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_dnp_changed_on_the_schematic_fails_the_check_until_the_pcb_is_updated() {
    let mut s = placed();
    s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["2000mil", "1000mil"], "designator": "R2", "value": "10k"})).unwrap();
    set(&mut s, "R1", "DNP", "yes");
    set(&mut s, "R2", "DNP", "no");
    s.run("pcb.update_from_schematic", json!({})).unwrap();
    set(&mut s, "R1", "DNP", "no");
    set(&mut s, "R2", "DNP", "yes");
    assert_eq!(out_of_step(&mut s, 0), ["R1: DNP is `yes` on the board but `no` in the schematic", "R2: DNP is `no` on the board but `yes` in the schematic"]);
    s.run("pcb.update_from_schematic", json!({})).unwrap();
    assert_eq!(out_of_step(&mut s, 0), Vec::<String>::new());
    // Another spelling of "fitted" changes no output.
    set(&mut s, "R1", "DNP", "");
    assert_eq!(out_of_step(&mut s, 0), Vec::<String>::new());
    // A field only the schematic has reaches the outputs already.
    set(&mut s, "R1", "Do Not Populate", "yes");
    assert_eq!(out_of_step(&mut s, 0), Vec::<String>::new());
}

#[test]
fn a_comment_that_is_the_value_is_compared_too() {
    let mut s = placed();
    for item in s.project.sheets[0].items.iter_mut() {
        if let coppercraft_model::sch::Kind::Component(c) = &mut item.kind {
            c.params.retain(|p| p.name != "Value" && p.name != "Comment");
        }
    }
    s.project.boards[0].components[0].params.retain(|p| p.name != "Value" && p.name != "Comment");
    set(&mut s, "R1", "Comment", "10k");
    s.run("pcb.update_from_schematic", json!({})).unwrap();
    assert_eq!(out_of_step(&mut s, 0), Vec::<String>::new());
    set(&mut s, "R1", "Comment", "22k");
    assert_eq!(out_of_step(&mut s, 0), ["R1: Value is `10k` on the board but `22k` in the schematic"]);
    s.run("pcb.update_from_schematic", json!({})).unwrap();
    assert_eq!(out_of_step(&mut s, 0), Vec::<String>::new());
    // With a Value, the Comment is not what the outputs show.
    set(&mut s, "R1", "Value", "22k");
    s.run("pcb.update_from_schematic", json!({})).unwrap();
    set(&mut s, "R1", "Comment", "a note");
    assert_eq!(out_of_step(&mut s, 0), Vec::<String>::new());
}
