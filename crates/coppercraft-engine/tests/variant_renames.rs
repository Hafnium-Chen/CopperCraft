//! Variant entries are keyed by designator, so every command that renames a part on the sheet
//! has to take them along (#422).

use coppercraft_engine::Session;
use coppercraft_model::sch;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.run(id, p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn place(s: &mut Session, sheet: usize, des: &str, x: i64, y: i64) {
    run(s, "sch.place.part", json!({"sheet": sheet, "part": "RES-0603", "at": [format!("{x}mil"), format!("{y}mil")], "designator": des, "value": "10k"}));
}

/// Parts left to right on one sheet, and the active variant Lite with nothing in it yet.
fn design(names: &[&str]) -> Session {
    let mut s = Session::default();
    run(&mut s, "sch.sheet.add", json!({"name": "Main"}));
    for (i, d) in names.iter().enumerate() {
        place(&mut s, 0, d, 1000 + 1000 * i as i64, 2000);
    }
    run(&mut s, "project.variant.add", json!({"name": "Lite", "active": true}));
    s
}

fn leave_off(s: &mut Session, des: &str) {
    run(s, "project.variant.fit", json!({"designators": [des], "fitted": false}));
}

fn value(s: &mut Session, des: &str, v: &str) {
    run(s, "project.variant.set_param", json!({"designator": des, "name": "Value", "value": v}));
}

/// Lite's parts left off, and its overrides as "R1=4k7".
fn lite(s: &Session) -> (Vec<String>, Vec<String>) {
    let v = &s.project.variants[0];
    (v.not_fitted.clone(), v.overrides.iter().map(|(d, q)| format!("{d}={}", q.value)).collect())
}

fn is(s: &Session, off: &[&str], with: &[&str]) {
    let (a, b) = lite(s);
    assert_eq!((a.iter().map(String::as_str).collect::<Vec<_>>(), b.iter().map(String::as_str).collect::<Vec<_>>()), (off.to_vec(), with.to_vec()));
}

fn update(s: &mut Session) -> Value {
    if s.project.boards.is_empty() {
        run(s, "pcb.board.add", json!({"name": "B"}));
    }
    run(s, "pcb.update_from_schematic", json!({}))
}

/// The designators in Lite's BOM, and the ones it says it leaves off.
fn bom(s: &mut Session) -> (Vec<String>, Value) {
    let r = run(s, "reports.bill_of_materials", json!({}));
    let mut d: Vec<String> = r["rows"].as_array().unwrap().iter().flat_map(|row| row[0].as_str().unwrap().split(',').map(|d| d.trim().to_string()).collect::<Vec<_>>()).collect();
    d.sort();
    (d, r["not_fitted"].clone())
}

fn rename(s: &mut Session, from: &str, to: &str) {
    run(s, "sch.set_param", json!({"designator": from, "name": "Designator", "value": to}));
}

fn names(s: &Session) -> Vec<String> {
    s.project.sch_components().map(|(_, c)| c.designator.clone()).collect()
}

#[test]
fn force_annotate_keeps_the_left_off_part_off_the_bom() {
    let mut s = design(&["R7", "R3"]);
    leave_off(&mut s, "R7");
    value(&mut s, "R3", "4k7");
    update(&mut s);
    run(&mut s, "sch.tools.annotation.force_annotate_all_schematics", json!({}));
    assert_eq!(names(&s), ["R1", "R2"]);
    is(&s, &["R1"], &["R2=4k7"]);
    update(&mut s);
    assert_eq!(bom(&mut s), (vec!["R2".to_string()], json!(["R1"])));
}

#[test]
fn back_annotate_swaps_and_chains_take_the_entries() {
    let mut s = design(&["R10", "R11"]);
    leave_off(&mut s, "R10");
    value(&mut s, "R11", "4k7");
    update(&mut s);
    run(&mut s, "sch.back_annotate", json!({"mapping": [{"from": "R10", "to": "R11"}, {"from": "R11", "to": "R10"}]}));
    is(&s, &["R11"], &["R10=4k7"]);
    update(&mut s);
    assert_eq!(bom(&mut s), (vec!["R10".to_string()], json!(["R11"])));
    // R7 to R1 while R3 becomes R2, then a chain where the new name of one is the old of another.
    let mut s = design(&["R7", "R3"]);
    leave_off(&mut s, "R7");
    run(&mut s, "sch.back_annotate", json!({"mapping": [{"from": "R7", "to": "R3"}, {"from": "R3", "to": "R2"}]}));
    is(&s, &["R3"], &[]);
}

/// The Properties panel renames with sch.set_param too.
#[test]
fn set_param_takes_the_entries_and_undo_puts_them_back() {
    let mut s = design(&["R1", "R2"]);
    leave_off(&mut s, "R1");
    value(&mut s, "R2", "4k7");
    rename(&mut s, "R1", "R5");
    is(&s, &["R5"], &["R2=4k7"]);
    rename(&mut s, "R2", "R1");
    is(&s, &["R5"], &["R1=4k7"]);
    s.undo();
    is(&s, &["R5"], &["R2=4k7"]);
    s.undo();
    is(&s, &["R1"], &["R2=4k7"]);
    assert_eq!(names(&s), ["R1", "R2"]);
}

#[test]
fn annotate_takes_the_entry_of_an_unnumbered_part() {
    let mut s = design(&["R?"]);
    leave_off(&mut s, "R?");
    run(&mut s, "sch.tools.annotate", json!({}));
    is(&s, &["R1"], &[]);
}

#[test]
fn update_from_pcb_takes_the_entries_without_applying_them_twice() {
    let mut s = design(&["R1", "R2"]);
    leave_off(&mut s, "R1");
    // Nets on both, so a part renamed on the board is found by them.
    run(&mut s, "sch.connect", json!({"from": "R1.2", "to": "R2.1"}));
    for (t, x) in [("A", "800mil"), ("M", "1800mil"), ("B", "2200mil")] {
        run(&mut s, "sch.place.net_label", json!({"sheet": 0, "at": [x, "2000mil"], "text": t}));
    }
    update(&mut s);
    // As an import or a board-side tool would, leaving the sheet behind.
    for c in &mut s.project.boards[0].components {
        if c.designator == "R1" {
            c.designator = "R8".into();
        }
    }
    run(&mut s, "sch.update_from_pcb", json!({}));
    assert_eq!(names(&s), ["R8", "R2"]);
    is(&s, &["R8"], &[]);
}

#[test]
fn renaming_on_the_board_moves_the_entries_once() {
    let mut s = design(&["R1", "R2"]);
    leave_off(&mut s, "R1");
    value(&mut s, "R2", "4k7");
    update(&mut s);
    run(&mut s, "pcb.component.set", json!({"board": 0, "designator": "R1", "new_designator": "R9"}));
    is(&s, &["R9"], &["R2=4k7"]);
    // Re-Annotate swaps them by where they sit, as one undo step.
    for (d, x) in [("R9", "40mm"), ("R2", "10mm")] {
        run(&mut s, "pcb.component.place", json!({"board": 0, "designator": d, "at": [x, "10mm"]}));
    }
    run(&mut s, "pcb.tools.reannotate.re_annotate", json!({}));
    is(&s, &["R2"], &["R1=4k7"]);
    s.undo();
    is(&s, &["R9"], &["R2=4k7"]);
    assert_eq!(names(&s), ["R9", "R2"], "one undo step");
}

#[test]
fn find_and_replace_takes_the_entries() {
    let mut s = design(&["R1", "R2"]);
    leave_off(&mut s, "R1");
    run(&mut s, "edit.replace_text", json!({"find": "R1", "replace": "R7", "in": ["designators"]}));
    is(&s, &["R7"], &[]);
}

#[test]
fn reset_designators_refuses_while_a_variant_names_a_part() {
    let mut s = design(&["R7", "R3"]);
    leave_off(&mut s, "R7");
    let before = s.project.clone();
    let e = s.run("sch.tools.annotation.reset_schematic_designators", json!({})).unwrap_err().to_string();
    for word in ["R7", "Lite", "force_annotate_all_schematics", "project.variant.exclude"] {
        assert!(e.contains(word), "{e}");
    }
    assert!(before == s.project, "a refused command changes nothing");
    // The same for one part set back by hand.
    assert!(s.run("sch.set_param", json!({"designator": "R7", "name": "Designator", "value": "R?"})).is_err());
    // With nothing to lose it works.
    run(&mut s, "project.variant.exclude", json!({"designators": ["R7"]}));
    run(&mut s, "sch.tools.annotation.reset_schematic_designators", json!({}));
    assert_eq!(names(&s), ["R?", "R?"]);
}

#[test]
fn a_copy_does_not_take_the_originals_entry() {
    let mut s = design(&["R1", "R2"]);
    leave_off(&mut s, "R1");
    let id = s.project.sheets[0].items[0].id.0;
    run(&mut s, "edit.duplicate", json!({"items": [{"in": "sheet", "sheet": 0, "id": id}], "offset": [0, "-500mil"]}));
    run(&mut s, "sch.tools.annotate", json!({}));
    assert_eq!(names(&s), ["R1", "R2", "R3"]);
    is(&s, &["R1"], &[]);
    // Two parts named alike: the one that keeps the name keeps the entry.
    for item in &mut s.project.sheets[0].items {
        if let sch::Kind::Component(c) = &mut item.kind && c.designator == "R3" {
            c.designator = "R1".into();
        }
    }
    run(&mut s, "sch.tools.annotation.reset_duplicate_schematic_designators", json!({}));
    run(&mut s, "sch.tools.annotate", json!({}));
    assert_eq!(names(&s), ["R1", "R2", "R3"]);
    is(&s, &["R1"], &[]);
}

/// A part renamed to a name the variant treats differently cannot be told apart from it.
#[test]
fn renaming_onto_a_part_the_variant_treats_differently_is_refused() {
    let mut s = design(&["R1", "R2"]);
    leave_off(&mut s, "R1");
    for (from, to) in [("R1", "R2"), ("R2", "R1")] {
        let e = s.run("sch.set_param", json!({"designator": from, "name": "Designator", "value": to})).unwrap_err().to_string();
        assert!(e.contains("Lite") && e.contains("R1") && e.contains("R2"), "{e}");
    }
    assert_eq!(names(&s), ["R1", "R2"]);
}

#[test]
fn an_entry_left_by_a_deleted_part_does_not_pass_to_a_renamed_one() {
    let mut s = design(&["R1", "R2"]);
    leave_off(&mut s, "R1");
    // The board still has R1 until the next update.
    update(&mut s);
    let id = s.project.sheets[0].items[0].id.0;
    run(&mut s, "edit.delete", json!({"items": [{"in": "sheet", "sheet": 0, "id": id}]}));
    rename(&mut s, "R2", "R1");
    is(&s, &[], &[]);
}

#[test]
fn the_units_of_one_part_share_an_entry() {
    let mut s = design(&["U1", "U2", "R1"]);
    // Make the first two the units of one two-unit part.
    let mut unit = 0;
    for item in &mut s.project.sheets[0].items {
        if let sch::Kind::Component(c) = &mut item.kind && c.designator.starts_with('U') {
            unit += 1;
            (c.designator, c.part, c.part_count) = ("U1".into(), unit, 2);
        }
    }
    leave_off(&mut s, "U1");
    run(&mut s, "sch.tools.annotation.force_annotate_all_schematics", json!({"start_index": 4}));
    assert_eq!(names(&s), ["U4", "U4", "R4"]);
    is(&s, &["U4"], &[]);
}

/// Sheet Channel with R1 and R2, used twice by Main.
fn channels() -> Session {
    let mut s = Session::default();
    run(&mut s, "sch.sheet.add", json!({"name": "Main"}));
    run(&mut s, "sch.sheet.add", json!({"name": "Channel"}));
    place(&mut s, 1, "R1", 2000, 2000);
    place(&mut s, 1, "R2", 3000, 2000);
    for y in ["5000mil", "3000mil"] {
        run(&mut s, "sch.place.sheet_symbol", json!({"sheet": 0, "at": ["4000mil", y], "child_sheet": "Channel"}));
    }
    run(&mut s, "project.variant.add", json!({"name": "Lite", "active": true}));
    s
}

#[test]
fn channel_entries_follow_the_drawn_part_through_update_pcb() {
    let mut s = channels();
    leave_off(&mut s, "R1.2");
    value(&mut s, "R2.1", "4k7");
    update(&mut s);
    rename(&mut s, "R1", "R5");
    is(&s, &["R5.2"], &["R2.1=4k7"]);
    update(&mut s);
    is(&s, &["R5.2"], &["R2.1=4k7"]);
    assert_eq!(bom(&mut s).1, json!(["R5.2"]));
    // A swap of the drawn names must not be applied again by Update PCB.
    run(&mut s, "sch.back_annotate", json!({"mapping": [{"from": "R5", "to": "R2"}, {"from": "R2", "to": "R5"}]}));
    is(&s, &["R2.2"], &["R5.1=4k7"]);
    update(&mut s);
    is(&s, &["R2.2"], &["R5.1=4k7"]);
    assert_eq!(bom(&mut s).1, json!(["R2.2"]));
}

#[test]
fn a_drawn_entry_of_a_repeated_part_follows_it() {
    let mut s = channels();
    s.project.variants[0].not_fitted = vec!["R1".into()];
    rename(&mut s, "R1", "R5");
    is(&s, &["R5"], &[]);
}

/// R145: excluding one channel from a variant written before its sheet was repeated.
#[test]
fn excluding_one_channel_splits_the_drawn_entry() {
    let mut s = channels();
    s.project.variants[0].not_fitted = vec!["R1".into(), "R2".into()];
    let r = run(&mut s, "project.variant.exclude", json!({"designators": ["R1.2"]}));
    assert_eq!(r["changed"], json!(["Lite"]));
    is(&s, &["R1.1", "R2.1", "R2.2"], &[]);
    update(&mut s);
    assert_eq!(bom(&mut s).1, json!(["R1.1", "R2.1", "R2.2"]));
}
