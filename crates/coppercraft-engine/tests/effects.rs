//! What each command says it can touch, which agents' clients go by when they approve tools (#683).

use coppercraft_engine::{Effect, Session};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[test]
fn every_command_that_does_not_edit_says_its_effect() {
    for c in coppercraft_engine::session().commands() {
        assert!(c.edits || c.stated.is_some(), "{}: say its `effect:` after `edits: false`", c.id);
        assert!(!c.edits || matches!(c.effect(), Effect::Edits | Effect::Files), "{}: a command that edits cannot be {:?}", c.id, c.effect());
    }
}

coppercraft_engine::cmd!(UNSAID, "test.unsaid", "Test", "A command that does not say what it does.", edits: false, example: json!({}), run: |_, _| Ok(json!({})));

#[test]
fn a_command_that_says_nothing_is_taken_to_write_files() {
    assert_eq!(UNSAID.effect(), Effect::Files);
}

/// Every file under `dir`, with its bytes.
fn files(dir: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        if e.path().is_dir() { files(&e.path(), out) } else { out.insert(e.path(), std::fs::read(e.path()).unwrap()); }
    }
}

fn state(s: &Session, dir: &Path) -> (Value, BTreeMap<PathBuf, Vec<u8>>) {
    let mut found = BTreeMap::new();
    files(dir, &mut found);
    let session = json!({
        "project": s.project, "path": s.path, "dirty": s.dirty, "edits": s.edits, "selection": s.selection, "editing": s.editing,
        "history": [s.undo.len(), s.redo.len()], "library": s.library.parts.len(), "folders": s.device_sheet_folders,
    });
    (session, found)
}

/// The commands marked as only reading, each run on a saved board with something selected and a part open.
#[test]
fn commands_that_say_they_read_change_nothing() {
    let dir = std::env::temp_dir().join(format!("coppercraft-effects-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = coppercraft_engine::session();
    s.run_script(&serde_json::from_str(include_str!("../../../examples/led-board/design.json")).unwrap()).unwrap();
    s.run("project.save", json!({"path": dir.join("LED.ccprj")})).unwrap();
    s.run("part.open", json!({"part": "RES-0603", "as": "MINE"})).unwrap();
    let id = s.project.sheets[0].items[0].id.0;
    s.run("edit.select", json!({"items": [{"in": "sheet", "sheet": 0, "id": id}]})).unwrap();
    let before = state(&s, &dir);
    let reads: Vec<_> = s.commands().iter().copied().filter(|c| c.effect() == Effect::Reads).collect();
    let mut ran = 0;
    for c in &reads {
        ran += usize::from(s.run(c.id, (c.example)()).is_ok());
        assert!(state(&s, &dir) == before, "{} says it only reads, but it changed the session or a file", c.id);
    }
    // An example can name things this board lacks; most must really run for this to mean anything.
    assert!(ran * 3 > reads.len() * 2, "only {ran} of {} ran", reads.len());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A list of values in the order of the fields would pass every gate that looks a parameter up by
/// its name. Params left out still work.
#[test]
fn params_are_given_by_name() {
    let mut s = coppercraft_engine::session();
    for p in [json!(["Main"]), json!([]), json!("Main"), json!(1), json!(true)] {
        for e in [s.run("sch.sheet.add", p.clone()), s.run_within("sch.sheet.add", p.clone())] {
            let e = e.unwrap_err().to_string();
            assert!(e.contains("sch.sheet.add") && e.contains("by name") && e.contains("{\"name\""), "{e}");
        }
    }
    assert!(s.project.sheets.is_empty());
    let null = s.run("project.summary", serde_json::Value::Null).map_err(|e| e.to_string());
    assert_eq!(null, s.run("project.summary", json!({})).map_err(|e| e.to_string()));
}
