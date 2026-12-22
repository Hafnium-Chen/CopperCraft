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

/// R1, an RES-0603 with its order numbers, on a sheet and a board, and the active variant Lite.
fn ordered() -> Session {
    let mut s = Session::default();
    s.run("sch.sheet.add", json!({"name": "Main"})).unwrap();
    s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["2000mil", "2000mil"], "designator": "R1", "value": "10k"})).unwrap();
    for (n, v) in [("MPN", "RC0603FR-0710KL"), ("Manufacturer", "Yageo"), ("LCSC", "C98220"), ("Supplier", "LCSC"), ("Supplier PN", "C98220")] {
        s.run("sch.set_param", json!({"designator": "R1", "name": n, "value": v})).unwrap();
    }
    s.run("pcb.board.add", json!({"name": "B"})).unwrap();
    s.run("pcb.outline.rect", json!({"a": [0, 0], "b": ["20mm", "20mm"]})).unwrap();
    s.run("pcb.update_from_schematic", json!({})).unwrap();
    s.run("project.variant.add", json!({"name": "Lite", "active": true})).unwrap();
    s
}

/// R1's line of the active variant's BOM: value, then every order field.
fn r1(s: &mut Session) -> Vec<String> {
    let columns = ["Designator", "Value", "MPN", "Manufacturer", "LCSC", "Supplier", "Supplier PN"];
    let r = s.run("reports.bill_of_materials", json!({"columns": columns})).unwrap();
    r["rows"][0].as_array().unwrap()[1..].iter().map(|c| c.as_str().unwrap().to_string()).collect()
}

fn ipc(s: &Session) -> String {
    coppercraft_outjob::ipc2581::write(&s.project, 0, Some("Lite"), "2026-12-23T00:00:00", &mut vec![]).unwrap()
}

const OWN: [&str; 6] = ["10k", "RC0603FR-0710KL", "Yageo", "C98220", "LCSC", "C98220"];

#[test]
fn an_alternate_part_never_keeps_the_originals_order_numbers() {
    let mut s = ordered();
    assert_eq!(r1(&mut s), OWN);
    assert!(ipc(&s).contains("RC0603FR-0710KL"));
    let r = s.run("project.variant.alternate", json!({"designator": "R1", "part": "CAP-0603"})).unwrap();
    assert!(r["warning"].as_str().is_some_and(|w| w.contains("no order number") && w.contains("project.variant.set_param")), "{r}");
    let empty = ["100n", "", "", "", "", ""];
    assert_eq!(r1(&mut s), empty);
    let x = ipc(&s);
    assert!(!x.contains("RC0603FR") && !x.contains("Yageo") && x.contains("100n"), "{x}");
    let pnp = s.run("reports.pick_place", json!({})).unwrap()["rows"].to_string();
    assert!(!pnp.contains("10k") && !pnp.contains("RC0603FR"), "{pnp}");
    // The base design keeps its own.
    let base = s.run("reports.bill_of_materials", json!({"variant": "", "columns": ["MPN", "LCSC"]})).unwrap();
    assert_eq!(base["rows"], json!([["RC0603FR-0710KL", "C98220"]]));

    // It is the same after a save.
    let dir = std::env::temp_dir().join(format!("cc-alternate-{}", std::process::id()));
    let path = dir.join("a.ccprj");
    std::fs::create_dir_all(&dir).unwrap();
    s.run("project.save", json!({"path": path})).unwrap();
    let mut back = Session::default();
    back.run("project.open", json!({"path": path})).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(r1(&mut back), empty);

    // A number typed for the alternate is used, and emptying it does not bring the original's back.
    s.run("project.variant.set_param", json!({"designator": "R1", "name": "MPN", "value": "CL10B104"})).unwrap();
    assert_eq!(r1(&mut s)[1], "CL10B104");
    s.run("project.variant.set_param", json!({"designator": "R1", "name": "MPN", "value": ""})).unwrap();
    assert_eq!(r1(&mut s), empty);

    s.run("project.variant.alternate", json!({"designator": "R1", "part": ""})).unwrap();
    assert_eq!(r1(&mut s), OWN);
    assert!(s.project.variants[0].overrides.is_empty());
}

#[test]
fn an_alternate_part_brings_its_own_order_numbers() {
    let mut s = ordered();
    let mut cap = s.library.get("CAP-0603").unwrap().clone();
    (cap.id, cap.mpn, cap.manufacturer) = ("CAP-TEST".into(), "ALT-MPN".into(), "Alt Maker".into());
    cap.params.retain(|p| !coppercraft_model::ORDER_FIELDS.contains(&p.name.as_str()));
    cap.params.push(coppercraft_model::Param { name: "LCSC".into(), value: "C1".into() });
    s.library.add([cap]);
    let r = s.run("project.variant.alternate", json!({"designator": "R1", "part": "CAP-TEST"})).unwrap();
    assert!(!r["warning"].to_string().contains("order number"), "{r}");
    // Supplier and its number are read from LCSC when the part names no other.
    assert_eq!(r1(&mut s), ["100n", "ALT-MPN", "Alt Maker", "C1", "LCSC", "C1"]);
    let x = ipc(&s);
    assert!(x.contains("ALT-MPN") && x.contains("Alt Maker") && !x.contains("RC0603FR"), "{x}");
    // Another alternate leaves nothing of the first.
    s.run("project.variant.alternate", json!({"designator": "R1", "part": "CAP-0603"})).unwrap();
    assert_eq!(r1(&mut s), ["100n", "", "", "", "", ""]);
    s.run("project.variant.alternate", json!({"designator": "R1", "part": ""})).unwrap();
    assert_eq!(r1(&mut s), OWN);
}

/// RES-0603 as another library part, changed by `f`, on the same footprint.
fn add_part(s: &mut Session, id: &str, f: impl FnOnce(&mut coppercraft_parts::Part)) {
    let mut part = s.library.get("RES-0603").unwrap().clone();
    part.id = id.into();
    f(&mut part);
    s.library.add([part]);
}

/// Mark a library part as checked against its datasheet, or as not checked at all.
fn checked(s: &mut Session, id: &str, yes: bool) {
    let part = s.library.parts.iter_mut().rev().find(|p| p.id == id).unwrap();
    part.checked_against.clear();
    part.verified = yes.then(coppercraft_parts::Verification::default);
}

/// R1's cell in one column of the BOM of `variant` ("" for the base design).
fn cell(s: &mut Session, variant: &str, column: &str) -> String {
    let r = s.run("reports.bill_of_materials", json!({"variant": variant, "columns": [column]})).unwrap();
    r["rows"][0][0].as_str().unwrap().to_string()
}

/// What design.check says of parts nobody checked against a datasheet.
fn unverified(s: &mut Session) -> String {
    s.run("design.check", json!({})).unwrap()["checks"].as_array().unwrap().iter().find(|c| c["name"] == "unverified_parts").unwrap()["details"].to_string()
}

#[test]
fn an_alternate_without_a_value_or_description_does_not_show_the_originals() {
    let mut s = ordered();
    s.run("sch.set_param", json!({"designator": "R1", "name": "Description", "value": "Own words"})).unwrap();
    s.run("pcb.update_from_schematic", json!({})).unwrap();
    add_part(&mut s, "NO-VALUE", |p| p.params.retain(|q| q.name != "Value"));
    add_part(&mut s, "NO-WORDS", |p| {
        p.description.clear();
        p.params.retain(|q| q.name != "Value");
        p.params.push(coppercraft_model::Param { name: "Value".into(), value: "22k".into() });
    });
    s.run("project.variant.alternate", json!({"designator": "R1", "part": "NO-VALUE"})).unwrap();
    assert_eq!((cell(&mut s, "Lite", "Value"), cell(&mut s, "Lite", "Comment")), ("NO-VALUE".into(), "NO-VALUE".into()));
    let pnp = s.run("reports.pick_place", json!({})).unwrap()["rows"].to_string();
    assert!(pnp.contains("NO-VALUE") && !pnp.contains("10k"), "{pnp}");

    s.run("project.variant.alternate", json!({"designator": "R1", "part": "NO-WORDS"})).unwrap();
    assert_eq!((cell(&mut s, "Lite", "Value"), cell(&mut s, "Lite", "Description")), ("22k".into(), String::new()));
    assert!(!cell(&mut s, "", "Description").is_empty(), "the base design keeps its own");
    let x = ipc(&s);
    assert!(!x.contains("Own words"), "{x}");
}

#[test]
fn an_alternate_part_has_its_own_verified_status() {
    let mut s = ordered();
    add_part(&mut s, "ALT", |_| {});
    // A verified part with an unverified alternate.
    checked(&mut s, "RES-0603", true);
    checked(&mut s, "ALT", false);
    s.run("sch.set_param", json!({"designator": "R1", "name": "Verified", "value": "yes"})).unwrap();
    s.run("pcb.update_from_schematic", json!({})).unwrap();
    assert_eq!((cell(&mut s, "", "Verified"), unverified(&mut s)), ("yes".into(), "[]".into()));
    s.run("project.variant.alternate", json!({"designator": "R1", "part": "ALT"})).unwrap();
    assert_eq!((cell(&mut s, "Lite", "Verified"), cell(&mut s, "", "Verified")), ("no".into(), "yes".into()));
    let said = unverified(&mut s);
    assert!(said.contains("R1 (ALT, the alternate in variant Lite) is unverified") && !said.contains("RES-0603"), "{said}");
    // The base design has the verified part.
    s.run("project.variant.set_active", json!({"variant": null})).unwrap();
    assert_eq!(unverified(&mut s), "[]");
    s.run("project.variant.set_active", json!({"variant": "Lite"})).unwrap();

    // The reverse: an unverified part with a verified alternate.
    checked(&mut s, "RES-0603", false);
    checked(&mut s, "ALT", true);
    s.run("sch.set_param", json!({"designator": "R1", "name": "Verified", "value": "no"})).unwrap();
    s.run("pcb.update_from_schematic", json!({})).unwrap();
    s.run("project.variant.alternate", json!({"designator": "R1", "part": "ALT"})).unwrap();
    assert_eq!((cell(&mut s, "Lite", "Verified"), cell(&mut s, "", "Verified"), unverified(&mut s)), ("yes".into(), "no".into(), "[]".into()));

    // An alternate that was checked with another footprint is unverified on this one.
    checked(&mut s, "CAP-0603", true);
    s.run("project.variant.alternate", json!({"designator": "R1", "part": "CAP-0603"})).unwrap();
    assert_eq!(cell(&mut s, "Lite", "Verified"), "no");
    assert!(unverified(&mut s).contains("R1 (CAP-0603, the alternate in variant Lite) is unverified"));

    // One known only by name, as from an Altium project, is unverified.
    s.project.variants[0].overrides = vec![("R1".into(), coppercraft_model::Param { name: "LibReference".into(), value: "ELSEWHERE".into() })];
    s.run("sch.set_param", json!({"designator": "R1", "name": "Verified", "value": "yes"})).unwrap();
    s.run("pcb.update_from_schematic", json!({})).unwrap();
    assert_eq!(cell(&mut s, "Lite", "Verified"), "no");
    assert!(unverified(&mut s).contains("R1 (ELSEWHERE, the alternate in variant Lite) is unverified"));

    s.run("project.variant.alternate", json!({"designator": "R1", "part": ""})).unwrap();
    assert!(s.project.variants[0].overrides.is_empty());
    assert_eq!(cell(&mut s, "Lite", "Verified"), "yes");
}

#[test]
fn verifying_an_alternate_part_later_reaches_the_variant() {
    let mut s = ordered();
    let dir = std::env::temp_dir().join(format!("cc-alternate-trust-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    s.run("project.save", json!({"path": dir.join("a.ccprj")})).unwrap();
    add_part(&mut s, "ALT", |_| {});
    checked(&mut s, "ALT", false);
    s.project_parts.push("ALT".into());
    s.run("project.variant.alternate", json!({"designator": "R1", "part": "ALT"})).unwrap();
    assert_eq!(cell(&mut s, "Lite", "Verified"), "no");
    s.run("library.verify", json!({"part": "ALT", "by": "test", "datasheet": "https://example.com/a.pdf"})).unwrap();
    assert_eq!(cell(&mut s, "Lite", "Verified"), "yes");
    // Another footprint on the board is not the one that was checked.
    s.run("sch.tools.footprint_manager.set", json!({"designators": ["R1"], "footprint": "RES-0805"})).unwrap();
    assert_eq!(cell(&mut s, "Lite", "Verified"), "no");
    // A new status does not fit a part the variant leaves out.
    s.run("sch.tools.footprint_manager.set", json!({"designators": ["R1"], "footprint": "RES-0603"})).unwrap();
    assert_eq!(cell(&mut s, "Lite", "Verified"), "yes");
    s.run("project.variant.fit", json!({"designators": ["R1"], "fitted": false})).unwrap();
    s.run("library.unverify", json!({"part": "ALT"})).unwrap();
    assert_eq!((s.project.variants[0].not_fitted.clone(), s.project.variants[0].value("R1", "Verified")), (vec!["R1".to_string()], Some("no")));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_alternate_shows_the_comment_typed_for_it_until_another_is_chosen() {
    let mut s = ordered();
    add_part(&mut s, "NO-VALUE", |p| p.params.retain(|q| q.name != "Value"));
    s.run("project.variant.alternate", json!({"designator": "R1", "part": "NO-VALUE"})).unwrap();
    s.run("project.variant.set_param", json!({"designator": "R1", "name": "Comment", "value": "22k 1%"})).unwrap();
    assert_eq!((cell(&mut s, "Lite", "Value"), cell(&mut s, "Lite", "Comment"), cell(&mut s, "", "Comment")), ("22k 1%".into(), "22k 1%".into(), "10k".into()));
    assert!(ipc(&s).contains("22k 1%"));
    s.run("project.variant.set_param", json!({"designator": "R1", "name": "Value", "value": "22k"})).unwrap();
    assert_eq!(cell(&mut s, "Lite", "Comment"), "22k");
    // Emptying a value does not bring the original's back, and the comment was for that alternate.
    s.run("project.variant.set_param", json!({"designator": "R1", "name": "Value", "value": ""})).unwrap();
    assert_eq!(cell(&mut s, "Lite", "Value"), "22k 1%");
    s.run("project.variant.alternate", json!({"designator": "R1", "part": "NO-VALUE"})).unwrap();
    assert_eq!(cell(&mut s, "Lite", "Value"), "NO-VALUE");
}

#[test]
fn a_board_is_not_ready_while_an_alternate_part_has_no_order_number() {
    let script: Value = serde_json::from_str(include_str!("../../../examples/usb_led_board.json")).unwrap();
    let steps = script.as_array().unwrap();
    let mut s = Session::default();
    s.run_script(&Value::Array(steps.iter().take_while(|c| c["command"] != "project.save").cloned().collect())).unwrap();
    let base = s.run("design.check", json!({})).unwrap();
    assert_eq!(base["ready"], true, "{base:#}");
    let by = |r: &Value, n: &str| r["checks"].as_array().unwrap().iter().find(|c| c["name"] == n).unwrap().clone();
    add_part(&mut s, "ALT", |p| {
        p.mpn.clear();
        p.params.retain(|q| q.name != "Value" && !coppercraft_model::ORDER_FIELDS.contains(&q.name.as_str()));
    });
    s.run("project.variant.add", json!({"name": "Lite"})).unwrap();
    s.run("project.variant.alternate", json!({"variant": "Lite", "designator": "R1", "part": "ALT"})).unwrap();
    // The base design has the original.
    assert_eq!(s.run("design.check", json!({})).unwrap(), base);

    s.run("project.variant.set_active", json!({"variant": "Lite"})).unwrap();
    let r = s.run("design.check", json!({})).unwrap();
    assert_eq!((r["ready"].clone(), r["failing"].clone()), (json!(false), json!(["mpn"])), "{r:#}");
    let mpn = by(&r, "mpn");
    assert_eq!(mpn["details"], json!(["R1 (ALT, the alternate in variant Lite)"]));
    let fix = mpn["fix"].as_str().unwrap();
    assert!(fix.starts_with("project.variant.set_param {") && fix.contains("\"R1\"") && fix.contains("\"Lite\""), "{fix}");
    assert_eq!(by(&r, "lcsc")["details"], json!(["R1 (ALT, the alternate in variant Lite): no LCSC number"]));
    assert_eq!(by(&r, "value")["count"], 0, "its library reference is its value");

    for (n, v) in [("MPN", "ALT-1"), ("LCSC", "C1")] {
        s.run("project.variant.set_param", json!({"designator": "R1", "name": n, "value": v})).unwrap();
    }
    let r = s.run("design.check", json!({})).unwrap();
    assert_eq!((r["ready"].clone(), by(&r, "mpn")["count"].clone(), by(&r, "lcsc")["count"].clone()), (json!(true), json!(0), json!(0)), "{r:#}");

    // A schematic part with no number is fixed on the schematic, and each fix is given.
    s.run("project.variant.set_param", json!({"designator": "R1", "name": "MPN", "value": ""})).unwrap();
    s.run("sch.set_param", json!({"designator": "R2", "name": "MPN", "value": ""})).unwrap();
    s.run("pcb.update_from_schematic", json!({})).unwrap();
    let mpn = by(&s.run("design.check", json!({})).unwrap(), "mpn");
    assert_eq!(mpn["details"], json!(["R1 (ALT, the alternate in variant Lite)", "R2"]));
    let fix = mpn["fix"].as_str().unwrap();
    assert!(fix.contains("sch.set_param {") && fix.contains("project.variant.set_param {"), "{fix}");
}
