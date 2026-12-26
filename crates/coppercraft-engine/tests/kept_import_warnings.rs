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

/// How many times each fab output of `board` says `what`.
fn fab_says(s: &mut Session, dir: &Path, board: usize, what: &str) -> Vec<usize> {
    let runs = [
        ("export.gerbers", json!({"board": board, "dir": dir.join("g")})),
        ("export.nc_drill", json!({"board": board, "dir": dir.join("d")})),
        ("export.ipc2581", json!({"board": board, "path": dir.join("t.xml")})),
        ("outjob.run", json!({"board": board, "dir": dir.join("job"), "export_anyway": true})),
    ];
    runs.into_iter().map(|(cmd, args)| {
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
        let r = s.run("export.kicad", json!({"dir": dir.join("kicad")})).unwrap();
        let held = |w: &&Value| w.as_str().unwrap().contains(SAYS);
        assert_eq!(r["warnings"].as_array().unwrap().iter().filter(held).count(), usize::from(square), "{r}");
    }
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
