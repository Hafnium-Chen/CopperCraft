//! A new part has no footprint until one is chosen, generated or drawn (#649).

use coppercraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, v: Value) -> Value {
    s.run(id, v.clone()).unwrap_or_else(|e| panic!("{id} {v}: {e}"))
}

fn refused(s: &mut Session, id: &str, v: Value) -> String {
    s.run(id, v).unwrap_err().to_string()
}

/// A saved project with a sheet, a board and the new two-pin part SENSOR placed as U1.
fn placed(name: &str) -> (Session, std::path::PathBuf, Value) {
    let dir = std::env::temp_dir().join(format!("coppercraft-nofp-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = coppercraft_engine::session();
    run(&mut s, "sch.sheet.add", json!({"name": "Main"}));
    run(&mut s, "pcb.board.add", json!({"name": "PCB1"}));
    run(&mut s, "project.save", json!({"path": dir.join("t.ccprj")}));
    run(&mut s, "part.new", json!({"id": "SENSOR", "prefix": "U"}));
    run(&mut s, "part.pin.add", json!({"part": "SENSOR", "at": ["-300mil", 0], "side": "left", "name": "A"}));
    run(&mut s, "part.pin.add", json!({"part": "SENSOR", "at": ["300mil", 0], "side": "right", "name": "B"}));
    let saved = run(&mut s, "part.save", json!({"part": "SENSOR"}));
    run(&mut s, "sch.place.part", json!({"sheet": 0, "part": "SENSOR", "at": ["2000mil", "2000mil"], "designator": "U1"}));
    (s, dir, saved)
}

fn erc(s: &mut Session) -> Vec<Value> {
    run(s, "sch.erc", json!({}))["violations"].as_array().unwrap().iter().filter(|v| v["kind"] == "no_footprint").cloned().collect()
}

#[test]
fn a_new_part_places_without_a_footprint_and_every_check_says_so() {
    let (mut s, dir, saved) = placed("checks");
    assert!(saved["warning"].as_str().unwrap().contains("SENSOR has no footprint"), "{saved}");
    let on_file = coppercraft_parts::cclib::load(&dir.join("t.cclib")).unwrap();
    assert!(on_file.iter().find(|p| p.id == "SENSOR").unwrap().symbol_only());

    let e = erc(&mut s);
    assert_eq!(e.len(), 1, "{e:?}");
    assert_eq!(e[0]["severity"], "warning");
    assert!(e[0]["message"].as_str().unwrap().contains("U1 has no footprint"), "{e:?}");
    assert!(e[0]["fix"].as_str().unwrap().contains("part.footprint.use"), "{e:?}");

    let up = run(&mut s, "pcb.update_from_schematic", json!({}));
    assert_eq!(up["no_footprint"], json!(["U1"]), "{up}");
    assert!(up["no_footprint_fix"].as_str().unwrap().contains("sch.tools.footprint_manager.set"), "{up}");
    assert!(s.project.boards[0].components.is_empty());

    let check = run(&mut s, "design.check", json!({})).to_string();
    assert!(check.contains("U1 has no footprint, so it is not on the board"), "{check}");
    assert_eq!(run(&mut s, "sch.tools.footprint_manager", json!({}))["missing"], 1);

    run(&mut s, "sch.erc.set_level", json!({"kind": "no_footprint", "level": "No Report"}));
    assert!(erc(&mut s).is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_footprint_chosen_after_placing_reaches_the_board() {
    // For the library part, by choosing an existing one.
    let (mut s, dir, _) = placed("part");
    run(&mut s, "part.open", json!({"part": "SENSOR"}));
    run(&mut s, "part.footprint.use", json!({"part": "SENSOR", "from": "RES-0603"}));
    let saved = run(&mut s, "part.save", json!({"part": "SENSOR"}));
    assert!(saved.get("warning").is_none(), "{saved}");
    assert!(erc(&mut s).is_empty());
    assert_eq!(run(&mut s, "sch.tools.footprint_manager", json!({}))["missing"], 0);
    let up = run(&mut s, "pcb.update_from_schematic", json!({}));
    assert_eq!((&up["no_footprint"], up.get("no_footprint_fix")), (&json!([]), None), "{up}");
    assert_eq!(s.project.boards[0].components.len(), 1);
    let _ = std::fs::remove_dir_all(&dir);

    // For the placed component only.
    let (mut s, dir, _) = placed("placed");
    let name = s.library.get("RES-0603").unwrap().footprint.name.clone();
    run(&mut s, "sch.tools.footprint_manager.set", json!({"designators": ["U1"], "footprint": name}));
    assert!(erc(&mut s).is_empty());
    run(&mut s, "pcb.update_from_schematic", json!({}));
    assert_eq!(s.project.boards[0].components[0].footprint.name, name);
    assert!(s.library.get("SENSOR").unwrap().symbol_only(), "the library part is as it was");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn drawing_starts_a_footprint_that_shares_no_other_ones_name() {
    let (mut s, dir, _) = placed("draw");
    run(&mut s, "part.open", json!({"part": "SENSOR"}));
    let e = refused(&mut s, "part.set", json!({"part": "SENSOR", "footprint": "MINE"}));
    assert!(e.contains("no footprint to rename") && e.contains("part.footprint.use"), "{e}");
    // A pad that is refused leaves the part with no footprint.
    refused(&mut s, "part.pad.add", json!({"part": "SENSOR", "at": [0, 0], "size": ["1mm", "1mm"], "hole": "2mm"}));
    assert!(s.editing[0].symbol_only());
    run(&mut s, "part.pad.add", json!({"part": "SENSOR", "at": [0, 0], "size": ["1mm", "1mm"]}));
    assert_eq!(s.editing[0].footprint.name, "SENSOR");
    let e = refused(&mut s, "part.set", json!({"part": "SENSOR", "footprint": " "}));
    assert!(e.contains("a name"), "{e}");
    run(&mut s, "part.set", json!({"part": "SENSOR", "footprint": "OTHER"}));
    run(&mut s, "part.save", json!({"part": "SENSOR"}));
    // OTHER is taken now: a part of that name draws OTHER-2, not a change to SENSOR's.
    run(&mut s, "part.new", json!({"id": "OTHER", "prefix": "U"}));
    run(&mut s, "part.pad.array", json!({"part": "OTHER", "at": [0, 0], "count": 2, "pitch": ["2mm", 0], "size": ["1mm", "1mm"]}));
    let other = s.editing.iter().find(|p| p.id == "OTHER").unwrap();
    assert_eq!(other.footprint.name, "OTHER-2");
    let _ = std::fs::remove_dir_all(&dir);
}
