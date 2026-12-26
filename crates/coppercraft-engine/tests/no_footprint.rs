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

/// [`placed`] with a finished board around a fitted resistor, so that only U1 stands in the way.
fn finished(name: &str) -> (Session, std::path::PathBuf) {
    let (mut s, dir, _) = placed(name);
    run(&mut s, "sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["4000mil", "2000mil"], "designator": "R1"}));
    run(&mut s, "pcb.outline.rect", json!({"a": [0, 0], "b": ["40mm", "30mm"]}));
    run(&mut s, "pcb.update_from_schematic", json!({}));
    run(&mut s, "pcb.component.place", json!({"board": 0, "designator": "R1", "at": ["10mm", "10mm"]}));
    (s, dir)
}

fn needs(s: &Session) -> Vec<String> {
    coppercraft_engine::commands::needs::needs(s).into_iter().map(|n| n.designator).collect()
}

/// A job with one output of each kind that is made for a fab or an assembler.
fn job(dir: &std::path::Path, kinds: &[&str]) {
    use coppercraft_outjob::{Container, Kind, OutJob, Output};
    let mut job = OutJob::new("Each");
    let outputs = kinds.iter().map(|k| Output::new(*k, Kind::from_id(k).unwrap())).collect();
    job.containers.push(Container { name: "All".into(), folder: "All".into(), zip: false, outputs, extra: Default::default() });
    std::fs::write(dir.join("Each.ccoutjob"), serde_json::to_string(&job).unwrap()).unwrap();
}

/// Every way to make fabrication files.
fn fab_routes() -> Vec<(&'static str, Value)> {
    let mut out = vec![
        ("export.gerbers", json!({"dir": "g"})),
        ("export.nc_drill", json!({"dir": "o"})),
        ("export.pick_and_place", json!({"dir": "o"})),
        ("export.ipc2581", json!({"path": "o"})),
        ("export.pdf.fab_drawing", json!({"path": "fab.pdf"})),
        ("export.pdf.assembly", json!({"path": "asm.pdf"})),
        ("reports.export_csv", json!({"report": "pick_place", "path": "p.csv"})),
        ("reports.test_point_report", json!({"dir": "o"})),
        ("outjob.run", json!({})),
        ("outjob.run", json!({"only": "Fabrication"})),
        ("vcs.release", json!({"name": "v1"})),
    ];
    for kind in FAB_KINDS { out.push(("outjob.run", json!({"job": "Each.ccoutjob", "only": kind}))) }
    out
}

const FAB_KINDS: [&str; 9] = ["gerber", "nc_drill", "gerber_job", "fab_notes", "fab_drawing_pdf", "ipc2581", "odb_plus_plus", "pick_and_place", "assembly_pdf"];

#[test]
fn every_way_to_make_fabrication_files_waits_for_the_footprint() {
    let (mut s, dir) = finished("gate");
    job(&dir, &FAB_KINDS);
    run(&mut s, "project.save", json!({}));
    run(&mut s, "vcs.init", json!({}));
    run(&mut s, "vcs.commit", json!({"message": "first"}));
    let files = || std::fs::read_dir(&dir).unwrap().count();
    let before = files();
    for (id, v) in fab_routes() {
        let e = refused(&mut s, id, v.clone());
        for part in [coppercraft_engine::commands::needs::WAIT, "U1 (SENSOR)", "sch.tools.footprint_manager.set", "sch.component.not_on_board"] { assert!(e.contains(part), "{id} {v}: {e}") }
    }
    assert_eq!(files(), before, "nothing was written");
    // The table on the screen says so; what is no fabrication file is still made.
    assert!(run(&mut s, "reports.pick_place", json!({}))["warnings"].to_string().contains("U1 (SENSOR)"));
    for (id, v) in [
        ("export.pdf.schematic", json!({"path": "sch.pdf"})), ("export.netlist", json!({"dir": "n"})), ("reports.bill_of_materials", json!({})),
        ("reports.export_csv", json!({"path": "bom.csv"})), ("export.step", json!({"path": "b.step"})), ("export.kicad", json!({"dir": dir.join("k")})), ("export.altium", json!({"dir": dir.join("a")})),
        ("outjob.run", json!({"only": "Documentation"})),
    ] { run(&mut s, id, v); }
    // Marked as not on the board, U1 is waited for no longer.
    run(&mut s, "sch.component.not_on_board", json!({"designators": ["U1"]}));
    for (id, v) in fab_routes() {
        // Nobody writes ODB++ yet, and a release still wants the board checked.
        if let Err(e) = s.run(id, v.clone()) {
            let e = e.to_string();
            assert!((v["only"] == "odb_plus_plus" || id == "vcs.release") && !e.contains(coppercraft_engine::commands::needs::WAIT), "{id} {v}: {e}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A part on the board whose footprint is only a 3D body (a heat sink, a spacer) is waited for no
/// longer: it has a footprint, though nothing of it is copper.
#[test]
fn a_part_on_the_board_with_only_a_3d_body_has_its_footprint() {
    use coppercraft_model::{geom::pt, pcb::Body};
    let (mut s, dir) = finished("body");
    let sheets = s.project.sheets.clone();
    let name = s.library.get("RES-0603").unwrap().footprint.name.clone();
    run(&mut s, "sch.tools.footprint_manager.set", json!({"designators": ["U1"], "footprint": name}));
    run(&mut s, "pcb.update_from_schematic", json!({}));
    run(&mut s, "pcb.component.place", json!({"board": 0, "designator": "U1", "at": ["20mm", "10mm"]}));
    // The library names no footprint, as with an imported board; the one there is on the board.
    s.project.sheets = sheets;
    let c = s.project.boards[0].components.iter_mut().find(|c| c.designator == "U1").unwrap();
    c.footprint.items.clear();
    assert_eq!(needs(&s), ["U1"], "a footprint with nothing in it is none");
    let c = s.project.boards[0].components.iter_mut().find(|c| c.designator == "U1").unwrap();
    let mm = 1_000_000;
    c.footprint.bodies = vec![Body::for_model(vec![pt(0, 0), pt(mm, 0), pt(mm, mm), pt(0, mm)], None)];
    assert!(needs(&s).is_empty());
    run(&mut s, "export.gerbers", json!({"dir": dir.join("g")}));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_part_marked_as_not_on_the_board_needs_no_footprint() {
    let (mut s, dir) = finished("mark");
    let up = run(&mut s, "pcb.update_from_schematic", json!({}));
    let need = &up["needs_footprint"][0];
    assert_eq!((&need["designator"], &need["value"], &need["pins"]), (&json!("U1"), &json!("SENSOR"), &json!(2)), "{up}");
    let fits = run(&mut s, "sch.tools.footprint_manager.candidates", json!({"designators": ["U1"]}));
    assert_eq!(need["fits"], fits["count"]);
    assert!(fits["count"].as_u64().unwrap() > 0);

    let done = run(&mut s, "sch.component.not_on_board", json!({"designators": ["U1"]}));
    assert_eq!(done["changed"], json!([{"designator": "U1", "was": "Standard", "type": "Graphical"}]));
    assert!(needs(&s).is_empty() && erc(&mut s).is_empty());
    let up = run(&mut s, "pcb.update_from_schematic", json!({}));
    assert_eq!((&up["no_footprint"], up.get("needs_footprint"), &up["not_on_board"]), (&json!([]), None, &json!(["U1"])), "{up}");
    assert_eq!(run(&mut s, "sch.tools.footprint_manager", json!({}))["missing"], 0);
    let check = run(&mut s, "design.check", json!({}));
    assert!(check["checks"].as_array().unwrap().iter().any(|c| c["name"] == "board_matches_schematic" && c["ok"] == true), "{check}");

    // The mark is in the file, undo takes it back, and so does `clear`.
    run(&mut s, "project.save", json!({}));
    let mut again = coppercraft_engine::session();
    run(&mut again, "project.open", json!({"path": dir.join("t.ccprj")}));
    assert!(needs(&again).is_empty());
    run(&mut s, "sch.component.not_on_board", json!({"designators": ["U1"], "clear": true}));
    assert_eq!(needs(&s), ["U1"]);
    run(&mut s, "edit.undo", json!({}));
    assert!(needs(&s).is_empty());
    let e = refused(&mut s, "sch.component.not_on_board", json!({"designators": ["U1"], "type": "Net Tie"}));
    assert!(e.contains("Graphical") && e.contains("Mechanical"), "{e}");
    let e = refused(&mut s, "sch.component.not_on_board", json!({"designators": ["U1", "U7"], "clear": true}));
    assert!(e.contains("no component U7"), "{e}");
    assert!(needs(&s).is_empty(), "a refused command changes nothing");

    // A part that has a footprint is not added either while it is marked.
    run(&mut s, "sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["5000mil", "2000mil"], "designator": "R2"}));
    run(&mut s, "sch.component.not_on_board", json!({"designators": ["R2"], "type": "Mechanical"}));
    let up = run(&mut s, "pcb.update_from_schematic", json!({}));
    assert_eq!(up["added"], json!([]), "{up}");
    run(&mut s, "sch.component.not_on_board", json!({"designators": ["R2"], "clear": true}));
    assert_eq!(run(&mut s, "pcb.update_from_schematic", json!({}))["added"], json!(["R2"]));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_footprint_that_no_library_has_is_needed_too() {
    let (mut s, dir) = finished("gone");
    run(&mut s, "sch.component.not_on_board", json!({"designators": ["U1"]}));
    run(&mut s, "sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["5000mil", "2000mil"], "designator": "R2"}));
    let set = |s: &mut Session, d: &str, f: &dyn Fn(&mut coppercraft_model::sch::Component)| {
        for item in s.project.sheets.iter_mut().flat_map(|x| &mut x.items) {
            if let coppercraft_model::sch::Kind::Component(c) = &mut item.kind && c.designator == d { f(c) }
        }
    };
    for d in ["R1", "R2"] { set(&mut s, d, &|c| c.footprints = vec!["NOWHERE".into()]) }
    // R1 is on the board with a footprint, so nothing waits for it.
    let up = run(&mut s, "pcb.update_from_schematic", json!({}));
    assert_eq!((&up["added"], &up["removed"]), (&json!([]), &json!([])), "{up}");
    assert_eq!((&up["needs_footprint"][0]["designator"], &up["needs_footprint"][0]["missing"], up["needs_footprint"].as_array().unwrap().len()), (&json!("R2"), &json!("NOWHERE"), 1));
    let e = refused(&mut s, "export.gerbers", json!({"dir": "g"}));
    assert!(e.contains("R2") && e.contains("NOWHERE is in no library"), "{e}");
    // A part in no library is found by the footprint the sheet names, when some library has that.
    let name = s.library.get("RES-0603").unwrap().footprint.name.clone();
    set(&mut s, "R2", &|c| (c.lib_ref, c.footprints) = ("ELSEWHERE".into(), vec![name.clone()]));
    assert!(needs(&s).is_empty());
    assert_eq!(run(&mut s, "pcb.update_from_schematic", json!({}))["added"], json!(["R2"]));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn units_and_channels_count_once_and_not_fitted_parts_count() {
    let (mut s, dir) = finished("count");
    // A second unit of U1, and a variant that leaves U1 off.
    let sheet = &mut s.project.sheets[0];
    let mut unit = sheet.items.iter().find(|i| matches!(&i.kind, coppercraft_model::sch::Kind::Component(c) if c.designator == "U1")).unwrap().clone();
    unit.id = coppercraft_model::Id(9_000_000);
    if let coppercraft_model::sch::Kind::Component(c) = &mut unit.kind { (c.part, c.part_count) = (2, 2) }
    sheet.items.push(unit);
    run(&mut s, "project.variant.add", json!({"name": "Lite"}));
    run(&mut s, "project.variant.fit", json!({"variant": "Lite", "designators": ["U1"], "fitted": false}));
    assert_eq!(needs(&s), ["U1"]);
    run(&mut s, "sch.component.not_on_board", json!({"designators": ["U1"]}));
    assert!(needs(&s).is_empty(), "every unit is marked");
    let _ = std::fs::remove_dir_all(&dir);

    // The board alone, and board parts with no schematic part, make files as before.
    let mut s = coppercraft_engine::session();
    run(&mut s, "pcb.board.add", json!({"name": "PCB1"}));
    run(&mut s, "pcb.outline.rect", json!({"a": [0, 0], "b": ["40mm", "30mm"]}));
    run(&mut s, "pcb.place.footprint", json!({"board": 0, "part": "RES-0603", "at": ["20mm", "15mm"], "designator": "R9"}));
    for sheet in [false, true] {
        if sheet { run(&mut s, "sch.sheet.add", json!({"name": "Main"})); }
        assert!(needs(&s).is_empty());
        run(&mut s, "export.gerbers", json!({"dir": dir.join("g")}));
    }
    let _ = std::fs::remove_dir_all(&dir);
}
