//! A replaced part must not be ordered by the old part's numbers (R135, R139).

use coppercraft_engine::Session;
use serde_json::{Value, json};

/// R1, a 10k 0603 with its own MPN and LCSC number, on a sheet and a board.
fn placed() -> Session {
    let mut s = Session::default();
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
    s.run("sch.tools.swap_parts", json!({"designators": ["R1"], "part": "RES-0805"})).unwrap();
    for when in ["after the swap", "after another update"] {
        let rows = bom(&mut s);
        assert!(!rows.contains("C98220") && !rows.contains("RC0603FR-0710KL"), "{when}: {rows}");
        s.run("pcb.update_from_schematic", json!({})).unwrap();
    }
    // The update changed nothing more, so undoing it and the swap restores the old part.
    s.undo();
    s.undo();
    s.undo();
    assert_eq!(serde_json::to_value(&s.project).unwrap(), before);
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
