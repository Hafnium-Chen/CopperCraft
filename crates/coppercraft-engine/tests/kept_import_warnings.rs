//! What an Altium import could not hold is still said by DRC and every fab output once the design is
//! saved and opened again. Hand-made files only.

use coppercraft_altium::pcb::PcbDoc;
use coppercraft_engine::Session;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

const SAYS: &str = "with a square hole";

/// The LED board as Altium files in `dir`, written once, with the holes of its pads square or round.
fn altium(dir: &Path, square: bool) -> PathBuf {
    if !dir.exists() {
        let mut s = coppercraft_engine::session();
        s.run_script(&serde_json::from_str(include_str!("../../../examples/led-board/design.json")).unwrap()).unwrap();
        s.run("export.altium", json!({"dir": dir})).unwrap();
    }
    let pcb = with_ext(dir, "PcbDoc");
    let mut doc = PcbDoc::read(&pcb).unwrap();
    let mut holes = 0;
    for p in doc.pads_mut().iter_mut().filter(|p| p.hole() > 0) {
        assert!(p.patch_size_shape(262, &[u8::from(square)]));
        holes += 1;
    }
    assert!(holes > 0, "the board has a pad with a hole");
    doc.to_compound().write(&pcb).unwrap();
    with_ext(dir, "PrjPcb")
}

fn with_ext(dir: &Path, ext: &str) -> PathBuf {
    std::fs::read_dir(dir).unwrap().map(|f| f.unwrap().path()).find(|p| p.extension().is_some_and(|e| e == ext)).unwrap()
}

/// The Altium project imported, saved in `dir` and opened again.
fn reopened(prj: &Path, dir: &Path) -> Session {
    let session = || {
        let mut s = coppercraft_engine::session();
        s.altium_originals = Some(dir.join("store"));
        s
    };
    let mut s = session();
    s.run("project.import_altium", json!({"path": prj})).unwrap();
    s.run("project.save", json!({"path": dir.join("L.ccprj"), "overwrite": true})).unwrap();
    let mut s = session();
    s.run("project.open", json!({"path": dir.join("L.ccprj")})).unwrap();
    s
}

fn board_file(dir: &Path) -> String {
    std::fs::read_to_string(with_ext(dir, "ccpcb")).unwrap()
}

/// How many times each fab output says it.
fn fab(s: &mut Session, dir: &Path) -> Vec<usize> {
    fab_says(s, dir, 0, SAYS)
}

/// The commands that make copper or holes of `board`, each into a place of its own under `dir`.
fn fab_runs(dir: &Path, board: usize, anyway: bool) -> [(&'static str, Value); 4] {
    [
        ("export.gerbers", json!({"board": board, "dir": dir.join("g"), "export_anyway": anyway})),
        ("export.nc_drill", json!({"board": board, "dir": dir.join("d"), "export_anyway": anyway})),
        ("export.ipc2581", json!({"board": board, "path": dir.join("t.xml"), "export_anyway": anyway})),
        ("outjob.run", json!({"board": board, "dir": dir.join("job"), "export_anyway": anyway})),
    ]
}

/// How many times each fab output of `board` says `what`, made whatever is wrong.
fn fab_says(s: &mut Session, dir: &Path, board: usize, what: &str) -> Vec<usize> {
    fab_runs(dir, board, true).into_iter().map(|(cmd, args)| {
        let r = s.run(cmd, args).unwrap_or_else(|e| panic!("{cmd}: {e}"));
        r["warnings"].as_array().unwrap().iter().filter(|w| w.as_str().unwrap().contains(what)).count()
    }).collect()
}

fn lost(s: &mut Session) -> Vec<Value> {
    s.run("pcb.drc", json!({"limit": 0})).unwrap()["violations"].as_array().unwrap().iter().filter(|v| v["kind"] == "import_loss").cloned().collect()
}

#[test]
fn what_an_import_could_not_hold_is_said_after_a_save_by_drc_and_every_fab_output() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let mut s = reopened(&altium(&dir.join("altium"), true), dir);
    let found = lost(&mut s);
    assert!(found.len() == 1 && found[0]["severity"] == "error" && found[0]["message"].as_str().unwrap().contains(SAYS), "{found:?}");
    let check = s.run("design.check", json!({})).unwrap();
    assert!(check["ready"] == false && check.to_string().contains(SAYS), "{check}");
    assert_eq!(fab(&mut s, dir), [1; 4]);

    // Waived, DRC is quiet; the files are as wrong as before, so they still say it.
    s.run("pcb.drc.waive", json!({"violation": found[0], "reason": "round pins"})).unwrap();
    assert!(lost(&mut s).is_empty());
    assert_eq!(fab(&mut s, dir), [1; 4]);
}

#[test]
fn a_board_the_import_holds_whole_says_nothing_and_a_new_import_takes_the_words_away() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    reopened(&altium(&dir.join("altium"), true), dir);
    assert!(board_file(dir).contains("not_held"));
    let mut s = reopened(&altium(&dir.join("altium"), false), dir);
    let file = board_file(dir);
    assert!(!file.contains("not_held"));
    assert!(lost(&mut s).is_empty());
    assert_eq!(fab(&mut s, dir), [0; 4]);
    s.run("project.save", json!({"path": dir.join("L.ccprj"), "overwrite": true})).unwrap();
    assert!(board_file(dir) == file, "saving again changed the file");
}

#[test]
fn the_kicad_export_says_it_once_and_nothing_on_a_board_held_whole() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    for square in [true, false] {
        let mut s = reopened(&altium(&dir.join("altium"), square), dir);
        let r = s.run("export.kicad", json!({"dir": dir.join("kicad"), "export_anyway": true})).unwrap();
        let held = |w: &&Value| w.as_str().unwrap().contains(SAYS);
        assert_eq!(r["warnings"].as_array().unwrap().iter().filter(held).count(), usize::from(square), "{r}");
    }
}

/// Files with wrong copper or holes are not written unless they are asked for as they are, and what
/// has neither is written as before.
#[test]
fn a_board_the_import_could_not_hold_stops_every_output_with_copper_or_holes_and_no_other() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    for square in [true, false] {
        let mut s = reopened(&altium(&dir.join("altium"), square), dir);
        let out = dir.join(format!("out-{square}"));
        for (cmd, args) in fab_runs(&out, 0, false).into_iter().chain([("export.kicad", json!({"dir": out.join("k")}))]) {
            let r = s.run(cmd, args);
            assert_eq!(r.is_err(), square, "{cmd}: {r:?}");
            let Err(e) = r else { continue };
            let e = e.to_string();
            assert!(e.contains(SAYS) && e.contains("J1.1") && e.contains("in Altium") && e.contains("`export_anyway: true`"), "{cmd}: {e}");
            assert_eq!(coppercraft_engine::commands::export_problems(&e).len(), 1, "{cmd}: {e}");
            assert!(!out.exists(), "{cmd} wrote something");
        }
        for (cmd, args) in [
            ("export.pick_and_place", json!({"dir": out.join("p")})),
            ("export.netlist", json!({"dir": out.join("n")})),
            ("export.pdf.assembly", json!({"path": out.join("a.pdf")})),
            ("export.step", json!({"path": out.join("b.step")})),
            ("reports.export_csv", json!({"path": out.join("b.csv"), "export_anyway": true})),
        ] {
            std::fs::create_dir_all(&out).unwrap();
            s.run(cmd, args).unwrap_or_else(|e| panic!("{cmd}: {e}"));
        }
    }
}

/// A job stops for the outputs it is asked to make, and for the board each is made from.
#[test]
fn an_output_job_stops_only_for_the_outputs_and_boards_it_makes() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let mut s = reopened(&altium(&dir.join("altium"), true), dir);
    let mut good = (*s.project.boards[0]).clone();
    (good.id, good.name, good.file) = (s.project.new_id(), "Good".into(), "Good.ccpcb".into());
    good.not_held.clear();
    s.project.boards.push(good.into());
    let held = s.project.boards[0].name.clone();
    let job = |source: &str| {
        let path = dir.join("j.ccoutjob");
        let output = |name: &str, kind| coppercraft_outjob::Output { source: Some(source.into()), ..coppercraft_outjob::Output::new(name, kind) };
        let mut job = coppercraft_outjob::OutJob::new("j");
        let outputs = vec![output("Copper", coppercraft_outjob::Kind::Gerber(Default::default())), output("Places", coppercraft_outjob::Kind::PickAndPlace(Default::default()))];
        job.containers.push(coppercraft_outjob::Container { name: "All".into(), folder: String::new(), zip: false, outputs, extra: Default::default() });
        std::fs::write(&path, job.to_text()).unwrap();
        path
    };
    for (board, source, only, stops) in [(0, "", None, true), (0, "", Some("Places"), false), (0, "Good", None, false), (1, "", None, false), (1, &*held, None, true)] {
        let r = s.run("outjob.run", json!({"board": board, "job": job(source), "only": only, "dir": dir.join("job")}));
        assert_eq!(r.is_err(), stops, "board {board}, source {source:?}, only {only:?}: {r:?}");
        assert!(r.err().is_none_or(|e| e.to_string().contains(SAYS)));
    }
    let panel = s.run("pcb.panel.new", json!({"board": 0, "rows": 1, "cols": 2, "auto": false})).unwrap()["board"].clone();
    s.run("pcb.outline.rect", json!({"board": panel, "a": ["-50mm", "-50mm"], "b": ["400mm", "200mm"]})).unwrap();
    let e = s.run("export.gerbers", json!({"board": panel, "dir": dir.join("panel")})).unwrap_err().to_string();
    assert!(e.contains(SAYS), "{e}");
}

/// A design saved before the words were kept has none, which is not a change made here: a reload that
/// keeps the changes made here gives it those of the new files.
#[test]
fn a_reload_from_altium_takes_the_words_of_the_new_files() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    for square in [false, true] {
        let mut s = reopened(&altium(&dir.join("altium"), !square), dir);
        s.project.boards[0].not_held.clear();
        altium(&dir.join("altium"), square);
        let r = s.run("project.altium_changes", json!({})).unwrap();
        assert!(r["state"] == "changed" && r["here"] == json!([]), "{r}");
        s.run("project.reload_altium", json!({"keep": true})).unwrap();
        assert_eq!(lost(&mut s).len(), usize::from(square));
    }
}

/// A new Altium file is made from the board here, so it is wrong where the import was; one written from the
/// originals keeps what they had.
#[test]
fn new_altium_files_say_what_is_wrong_in_them_and_those_from_the_originals_do_not() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    for square in [true, false] {
        let mut s = reopened(&altium(&dir.join("altium"), square), dir);
        for new_files in [true, false] {
            let r = s.run("export.altium", json!({"dir": dir.join(format!("out-{square}-{new_files}")), "new_files": new_files})).unwrap();
            let said: Vec<&str> = r["warnings"].as_array().unwrap().iter().filter_map(Value::as_str).filter(|w| w.contains(SAYS)).collect();
            assert_eq!(said.len(), usize::from(square && new_files), "{r}");
            assert!(said.iter().all(|w| w.contains("an unchanged copy of the original project (`source`)") && w.contains("design rule check")), "{said:?}");
        }
    }
}

/// A board from an older import, alone or on a panel, is named by every fab output and by design.check.
#[test]
fn a_board_from_an_older_import_is_said_alone_and_on_a_panel() {
    const AGAIN: &str = "import it again";
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let mut s = coppercraft_engine::session();
    s.run_script(&serde_json::from_str(include_str!("../../../examples/led-board/design.json")).unwrap()).unwrap();
    let mut other = (*s.project.boards[0]).clone();
    (other.id, other.name, other.file) = (s.project.new_id(), "Other".into(), "Other.ccpcb".into());
    s.project.boards.push(other.into());
    let panel = s.run("pcb.panel.new", json!({"board": 0, "auto": false})).unwrap()["board"].as_u64().unwrap() as usize;
    s.run("pcb.place.embedded_board", json!({"board": panel, "child": "Other", "at": ["200mm", "0mm"]})).unwrap();
    s.run("pcb.outline.rect", json!({"board": panel, "a": ["-50mm", "-50mm"], "b": ["400mm", "200mm"]})).unwrap();
    let age = |s: &mut Session, board: usize| {
        let r = s.run("design.check", json!({"board": board})).unwrap();
        let c = r["checks"].as_array().unwrap().iter().find(|c| c["name"] == "import_age").unwrap().clone();
        assert!(c["blocking"] == false && !r["failing"].to_string().contains("import_age"), "{r}");
        c["details"].as_array().unwrap().iter().map(|d| d.as_str().unwrap().to_string()).collect::<Vec<_>>()
    };
    for board in [0, panel] {
        assert!(age(&mut s, board).is_empty());
        assert_eq!(fab_says(&mut s, dir, board, AGAIN), [0; 4]);
    }
    s.project.boards[1].imported = 9;
    assert!(age(&mut s, 0).is_empty());
    for (board, who) in [(1, "this board was"), (panel, "board `Other` was")] {
        let said = age(&mut s, board);
        assert!(said.len() == 1 && said[0].starts_with(who) && said[0].contains(AGAIN), "{said:?}");
        assert_eq!((fab_says(&mut s, dir, board, AGAIN), fab_says(&mut s, dir, board, who)), (vec![1; 4], vec![1; 4]));
    }
}

/// It is advice: a new import would lose the edits made here, so a board that is ready stays so, and
/// its release and its output job with a design check go ahead.
#[test]
fn an_older_import_does_not_stop_a_release_or_a_checked_job() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("led.ccprj");
    let mut s = coppercraft_engine::session();
    s.run_script(&serde_json::from_str(include_str!("../../../bench/specs/led/golden.json")).unwrap()).unwrap();
    s.project.boards[0].imported = 9;
    s.run("project.save", json!({"path": file})).unwrap();
    s.run("project.add_template", json!({"kind": "outjob", "name": "JLCPCB"})).unwrap();
    let job = std::fs::read_to_string(tmp.path().join("JLCPCB.ccoutjob")).unwrap();
    assert!(job.contains("design_check") && job.contains("\"stop_on_validation_errors\": true"), "{job}");
    s.run("vcs.commit", json!({"message": "Old import"})).unwrap();

    let check = |s: &mut Session, board: Value, who: &str| {
        let r = s.run("design.check", json!({"board": board})).unwrap();
        let c = r["checks"].as_array().unwrap().iter().find(|c| c["name"] == "import_age").unwrap();
        assert!(r["ready"] == true && c["ok"] == false && c["count"] == 1, "{r}");
        let said = c["details"][0].as_str().unwrap();
        assert!(said.starts_with(who) && said.contains("import it again"), "{said}");
    };
    check(&mut s, json!(0), "this board was");
    let ran = s.run("outjob.run", json!({"job": "JLCPCB.ccoutjob"})).unwrap();
    assert!(ran["warnings"].to_string().contains("import it again"), "{ran}");
    let r = s.run("vcs.release", json!({"name": "v1"})).unwrap();
    assert_eq!((&r["tag"], &r["job"]), (&json!("release/v1"), &json!("JLCPCB.ccoutjob")));
    assert!(r["warnings"].to_string().contains("import it again"), "{r}");
    let panel = s.run("pcb.panel.new", json!({"board": 0, "rows": 2, "cols": 2, "preset": "JLCPCB"})).unwrap()["board"].clone();
    check(&mut s, panel, "board `");
}

/// Waived in DRC, the board is ready, but its release still has the wrong holes: it takes the same word.
#[test]
fn a_release_of_a_board_the_import_could_not_hold_takes_export_anyway() {
    let tmp = tempfile::tempdir().unwrap();
    let mut s = coppercraft_engine::session();
    s.run_script(&serde_json::from_str(include_str!("../../../bench/specs/led/golden.json")).unwrap()).unwrap();
    s.project.boards[0].not_held = vec![format!("L.PcbDoc: 1 pad {SAYS} (J1.1)")];
    let found = lost(&mut s);
    s.run("pcb.drc.waive", json!({"violation": found[0], "reason": "round pins"})).unwrap();
    s.run("project.save", json!({"path": tmp.path().join("led.ccprj")})).unwrap();
    s.run("vcs.commit", json!({"message": "Import"})).unwrap();
    let e = s.run("vcs.release", json!({"name": "v1"})).unwrap_err().to_string();
    assert!(e.contains(SAYS) && e.contains("export_anyway"), "{e}");
    let r = s.run("vcs.release", json!({"name": "v1", "export_anyway": true})).unwrap();
    assert!(r["tag"] == "release/v1" && r["warnings"].to_string().contains(SAYS), "{r}");
}
