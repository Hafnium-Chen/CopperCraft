//! Choosing an existing footprint: the real pads reach the part and the board (#397).

use coppercraft_engine::Session;
use coppercraft_model::pcb;
use serde_json::{Value, json};

fn pads(fp: &pcb::Footprint) -> Vec<(String, pcb::Pad)> {
    fp.items.iter().filter_map(|i| if let pcb::Kind::Pad(p) = &i.kind { let mut q = p.clone(); q.net = None; Some((p.name.clone(), q)) } else { None }).collect()
}

fn nets(s: &Session, des: &str) -> Vec<(String, String)> {
    let b = &s.project.boards[0];
    let c = b.components.iter().find(|c| c.designator == des).unwrap();
    c.footprint.items.iter().filter_map(|i| if let pcb::Kind::Pad(p) = &i.kind { Some((p.name.clone(), p.net.map(|n| b.nets[n.0 as usize].name.clone()).unwrap_or_default())) } else { None }).collect()
}

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.run(id, p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

#[test]
fn a_chosen_footprint_reaches_the_board_and_undoes() {
    let mut s = coppercraft_engine::session();
    run(&mut s, "sch.sheet.add", json!({"name": "Main"}));
    run(&mut s, "sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": [0, 0], "designator": "R1"}));
    run(&mut s, "sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["1000mil", 0], "designator": "R2"}));
    run(&mut s, "sch.connect", json!({"from": "R1.2", "to": "R2.1"}));
    let small = pads(&s.library.get("RES-0603").unwrap().footprint);
    let big = pads(&s.library.get("RES-0805").unwrap().footprint);
    assert_ne!(small, big);

    // Chosen before there is a board: Update PCB places the chosen pads.
    run(&mut s, "sch.tools.footprint_manager.set", json!({"designators": ["R1"], "footprint": "RES-0805"}));
    run(&mut s, "pcb.board.add", json!({"name": "B"}));
    run(&mut s, "pcb.update_from_schematic", json!({"board": 0}));
    let c = &s.project.boards[0].components[0];
    assert_eq!(pads(&c.footprint), big);
    assert_eq!(coppercraft_model::param(&c.params, "Verified"), Some("no"));
    let linked = nets(&s, "R1");
    assert!(!linked[1].1.is_empty(), "{linked:?}");

    // Changed once it is on the board: the board follows, nets on the same pads, and undo.
    run(&mut s, "sch.tools.footprint_manager.set", json!({"designators": ["R1"], "footprint": "RES-0603"}));
    assert_eq!(pads(&s.project.boards[0].components[0].footprint), small);
    assert_eq!(nets(&s, "R1"), linked);
    run(&mut s, "pcb.update_from_schematic", json!({"board": 0}));
    assert_eq!(pads(&s.project.boards[0].components[0].footprint), small);
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(pads(&s.project.boards[0].components[0].footprint), big);

    let e = s.run("sch.tools.footprint_manager.set", json!({"designators": ["R1"], "footprint": "LDO-SOT23-5"})).unwrap_err().to_string();
    assert!(e.contains("R1") && e.contains("3, 4, 5"), "{e}");
}

#[test]
fn a_mismatch_is_named_and_the_part_is_unverified() {
    let mut s = coppercraft_engine::session();
    run(&mut s, "part.open", json!({"part": "RES-0603", "as": "R-WIDE"}));
    let out = run(&mut s, "part.footprint.use", json!({"part": "R-WIDE", "from": "LDO-SOT23-5"}));
    assert_eq!(out["pins_without_pad"], json!([]));
    assert_eq!(out["pads_without_pin"], json!(["3", "4", "5"]));
    assert!(out["warnings"][0].as_str().unwrap().contains("3, 4, 5"), "{out}");
    assert_eq!(out["verified"], "no");
    let part = run(&mut s, "part.get", json!({"part": "R-WIDE"}));
    assert_eq!(part["footprint"]["name"], s.library.get("LDO-SOT23-5").unwrap().footprint.name.as_str());
    let e = s.run("part.footprint.use", json!({"part": "R-WIDE", "from": "NOPE"})).unwrap_err().to_string();
    assert!(e.contains("library.search"), "{e}");
}

/// What of a `.kicad_mod` file has no equivalent here is said, along with the pad mismatch.
#[test]
fn a_kicad_footprints_warnings_are_passed_on() {
    let dir = std::env::temp_dir().join(format!("coppercraft-fp-warnings-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("LAND.kicad_mod");
    std::fs::write(&file, r#"(footprint "LAND" (clearance 0.3) (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu" "F.Mask" "F.Paste")))"#).unwrap();
    let mut s = coppercraft_engine::session();
    run(&mut s, "part.open", json!({"part": "RES-0603", "as": "R-LAND"}));
    let out = run(&mut s, "part.footprint.use", json!({"part": "R-LAND", "from": file}));
    std::fs::remove_dir_all(&dir).ok();
    let w: Vec<&str> = out["warnings"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(w.len() == 2 && w[0].contains("own clearance (0.3 mm)") && w[1].contains("pins with no pad"), "{w:?}");
}

#[test]
fn the_part_a_footprint_was_chosen_from_stays_with_the_project() {
    let root = std::env::temp_dir().join(format!("coppercraft-keep-fp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("libs")).unwrap();
    let mut team = coppercraft_engine::session().library.get("RES-0805").unwrap().clone();
    (team.id, team.footprint.name) = ("TEAM-0805".into(), "TEAM_0805".into());
    let lib = root.join("libs/team.cclib");
    coppercraft_parts::cclib::save(&lib, std::slice::from_ref(&team)).unwrap();

    let file = root.join("proj/p.ccprj");
    let mut s = coppercraft_engine::session();
    run(&mut s, "project.save", json!({"path": file}));
    run(&mut s, "library.add", json!({"path": lib}));
    run(&mut s, "sch.sheet.add", json!({"name": "Main"}));
    run(&mut s, "sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": [0, 0], "designator": "R1"}));
    run(&mut s, "sch.tools.footprint_manager.set", json!({"designators": ["R1"], "footprint": "TEAM-0805"}));
    let out = run(&mut s, "library.remove", json!({"name": "team"}));
    assert_eq!(out["kept_in_project"], json!(["TEAM-0805"]));
    run(&mut s, "project.save", json!({"path": file}));
    std::fs::remove_file(&lib).unwrap();

    let mut again = coppercraft_engine::session();
    run(&mut again, "project.open", json!({"path": file}));
    run(&mut again, "pcb.board.add", json!({"name": "B"}));
    run(&mut again, "pcb.update_from_schematic", json!({"board": 0}));
    assert_eq!(pads(&again.project.boards[0].components[0].footprint), pads(&team.footprint));

    // The part is gone: named, and the board keeps it rather than take the resistor's own footprint.
    again.library.parts.retain(|p| p.id != "TEAM-0805");
    let e = run(&mut again, "pcb.update_from_schematic", json!({"board": 0}))["warnings"].to_string();
    assert_eq!(pads(&again.project.boards[0].components[0].footprint), pads(&team.footprint));
    assert!(e.contains("R1") && e.contains("TEAM-0805") && e.contains("library.add"), "{e}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_footprint_reaches_every_channel_of_a_repeated_sheet() {
    let mut s = coppercraft_engine::session();
    run(&mut s, "sch.sheet.add", json!({"name": "Main"}));
    run(&mut s, "sch.sheet.add", json!({"name": "Channel"}));
    run(&mut s, "sch.place.part", json!({"sheet": 1, "part": "RES-0603", "at": [0, 0], "designator": "R1"}));
    run(&mut s, "sch.place.sheet_symbol", json!({"sheet": 0, "at": ["4000mil", "5000mil"], "name": "Repeat(Ch, 1, 2)", "file": "Channel", "entries": []}));
    run(&mut s, "pcb.board.add", json!({"name": "B"}));
    run(&mut s, "pcb.update_from_schematic", json!({"board": 0}));
    let out = run(&mut s, "sch.tools.footprint_manager.set", json!({"designators": ["R1"], "footprint": "RES-0805"}));
    assert_eq!(out["on_board"], json!(["R1.1", "R1.2"]));
    let big = pads(&s.library.get("RES-0805").unwrap().footprint);
    assert!(s.project.boards[0].components.iter().all(|c| pads(&c.footprint) == big));
}
