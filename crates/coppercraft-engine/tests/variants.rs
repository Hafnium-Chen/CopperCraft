//! Variants, the active variant, and the reports that follow it, on the LED board from the benchmark.

use coppercraft_engine::Session;
use serde_json::{Value, json};

fn led() -> Session {
    let golden: Value = serde_json::from_str(include_str!("../../../bench/specs/led/golden.json")).unwrap();
    let mut s = Session::default();
    s.run_script(&golden).unwrap();
    s
}

fn designators(r: &Value) -> Vec<String> {
    r["rows"].as_array().unwrap().iter().flat_map(|row| row[0].as_str().unwrap().split(',').map(|d| d.trim().to_string()).collect::<Vec<_>>()).collect()
}

#[test]
fn the_active_variant_drives_bom_and_pick_and_place() {
    let mut s = led();
    let bom = s.run("reports.bill_of_materials", json!({})).unwrap();
    assert!(designators(&bom).contains(&"D1".to_string()));

    s.run("project.variant.add", json!({"name": "No LED"})).unwrap();
    s.run("project.variant.fit", json!({"variant": "no led", "designators": "D1", "fitted": false})).unwrap();
    // Not active yet: the BOM is still the base design.
    assert!(designators(&s.run("reports.bill_of_materials", json!({})).unwrap()).contains(&"D1".to_string()));

    s.run("project.variant.set_active", json!({"variant": "No LED"})).unwrap();
    let bom = s.run("reports.bill_of_materials", json!({})).unwrap();
    assert!(!designators(&bom).contains(&"D1".to_string()), "{bom}");
    assert_eq!((bom["variant"].clone(), bom["not_fitted"].clone()), (json!("No LED"), json!(["D1"])));
    let pnp = s.run("reports.pick_place", json!({})).unwrap();
    assert!(!designators(&pnp).contains(&"D1".to_string()));
    let path = std::env::temp_dir().join(format!("coppercraft-variant-bom-{}.csv", std::process::id()));
    let r = s.run("reports.export_csv", json!({"path": path})).unwrap();
    let csv = std::fs::read_to_string(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    assert_eq!(r["variant"], "No LED");
    assert!(csv.starts_with("Designator") || csv.lines().next().unwrap().contains("Designator"), "{csv}");
    assert!(!csv.contains("D1") && csv.lines().count() == r["rows"].as_u64().unwrap() as usize + 1, "{csv}");
    assert!(s.run("reports.export_csv", json!({"report": "nope", "path": path})).unwrap_err().to_string().contains("bill_of_materials"));
    // "" asks for the base design whatever is active.
    assert!(designators(&s.run("reports.bill_of_materials", json!({"variant": ""})).unwrap()).contains(&"D1".to_string()));
    assert!(!s.project.fitted("D1") && s.project.fitted("R1"));

    let x = s.run("reports.component_cross_reference", json!({})).unwrap();
    let d1 = x["rows"].as_array().unwrap().iter().find(|r| r[0] == "D1").unwrap().clone();
    assert_eq!((d1[5].as_str(), d1[6].as_str()), (Some("yes"), Some("no")), "{d1}");

    // Copy, rename, refuse, remove, undo.
    s.run("project.variant.add", json!({"name": "Lite", "from": "No LED"})).unwrap();
    assert_eq!(s.project.variants[1].not_fitted, ["D1"]);
    assert!(!s.project.variants[1].active, "a copy is not active");
    s.run("project.variant.rename", json!({"variant": 1, "name": "Basic"})).unwrap();
    for (cmd, p, want) in [
        ("project.variant.add", json!({"name": "basic"}), "already a variant"),
        ("project.variant.add", json!({"name": " "}), "needs a `name`"),
        ("project.variant.fit", json!({"variant": "Basic", "designators": ["Q7"], "fitted": false}), "no component Q7"),
        ("project.variant.remove", json!({"variant": "Gold"}), "the variants are: No LED, Basic"),
    ] {
        let e = s.run(cmd, p).unwrap_err().to_string();
        assert!(e.contains(want), "{cmd}: {e}");
    }
    s.run("project.variant.remove", json!({"variant": "No LED"})).unwrap();
    assert!(s.project.active_variant().is_none(), "removing the active variant goes back to the base design");
    s.run("edit.undo", json!({})).unwrap();
    assert_eq!(s.project.active_variant().map(|v| v.name.as_str()), Some("No LED"));
    s.run("project.variant.set_active", json!({"variant": null})).unwrap();
    assert!(s.project.active_variant().is_none());
    let list = s.run("project.variant.list", json!({})).unwrap();
    assert_eq!(list["variants"].as_array().unwrap().len(), 2);
    assert!(list["components"].as_array().unwrap().contains(&json!("R1")));
}

#[test]
fn hierarchy_and_measure() {
    let mut s = Session::default();
    s.run("sch.sheet.add", json!({"name": "Top"})).unwrap();
    s.run("sch.sheet.add", json!({"name": "Power"})).unwrap();
    s.run("sch.sheet.add", json!({"name": "Notes"})).unwrap();
    s.run("sch.place.sheet_symbol", json!({"sheet": 0, "at": ["1000mil", "3000mil"], "child_sheet": 1})).unwrap();
    let h = s.run("reports.report_project_hierarchy", json!({})).unwrap();
    assert_eq!(h["text"], "Top\n  Power\nNotes\n", "{h}");
    assert_eq!(h["tree"][0]["children"][0]["name"], "Power");
    let m = s.run("reports.measure_distance", json!({"a": ["1mm", "1mm"], "b": ["4mm", "5mm"]})).unwrap();
    assert_eq!(m["distance_mm"], 5.0);
}

#[test]
fn excluded_parts_are_fitted_in_every_variant() {
    let mut s = led();
    assert!(s.run("project.variant.exclude", json!({"designators": "D1"})).unwrap_err().to_string().contains("no variants"));
    s.run("project.variant.add", json!({"name": "A", "active": true})).unwrap();
    s.run("project.variant.fit", json!({"designators": ["D1", "R1"], "fitted": false})).unwrap();
    s.run("project.variant.add", json!({"name": "B", "from": "A"})).unwrap();
    let r = s.run("project.variant.exclude", json!({"designators": ["D1"]})).unwrap();
    assert_eq!(r["changed"], json!(["A", "B"]));
    assert!(s.project.fitted("D1") && !s.project.fitted("R1"));
    assert!(s.project.variants.iter().all(|v| v.not_fitted == ["R1"]));
    assert!(s.run("project.variant.exclude", json!({"designators": ["Q9"]})).unwrap_err().to_string().contains("no component Q9"));
}

#[test]
fn renaming_parts_on_the_board_takes_their_variant_entries_along() {
    let mut s = Session::default();
    s.run("sch.sheet.add", json!({"name": "Main"})).unwrap();
    for (d, x) in [("R1", "2000mil"), ("R2", "3000mil")] {
        s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": [x, "2000mil"], "designator": d, "value": "10k"})).unwrap();
    }
    s.run("pcb.board.add", json!({"name": "B"})).unwrap();
    s.run("pcb.update_from_schematic", json!({})).unwrap();
    for (d, x) in [("R1", "40mm"), ("R2", "10mm")] {
        s.run("pcb.component.place", json!({"board": 0, "designator": d, "at": [x, "10mm"]})).unwrap();
    }
    s.run("project.variant.add", json!({"name": "Lite", "active": true})).unwrap();
    s.run("project.variant.fit", json!({"designators": ["R1"], "fitted": false})).unwrap();
    s.run("project.variant.set_param", json!({"designator": "R2", "name": "Value", "value": "4k7"})).unwrap();
    // R2 is on the left, so the two swap names.
    s.run("pcb.tools.reannotate.re_annotate", json!({})).unwrap();
    let v = &s.project.variants[0];
    assert_eq!((v.not_fitted.clone(), v.overrides[0].0.as_str()), (vec!["R2".to_string()], "R1"));
}
