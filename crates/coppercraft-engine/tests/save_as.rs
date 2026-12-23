//! Save As copies the project folder; the undo history reads as data and steps back several at once.

use coppercraft_engine::Session;
use serde_json::{Value, json};

fn temp(name: &str) -> std::path::PathBuf {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("coppercraft-engine-{name}-{}-{t}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn led() -> Session {
    let script: Value = serde_json::from_str(include_str!("../../../examples/led-board/design.json")).unwrap();
    let mut s = coppercraft_engine::session();
    s.run_script(&script).unwrap();
    s
}

#[test]
fn save_as_copies_the_folder_but_not_its_history_or_outputs() {
    let (a, b) = (temp("save-as-a"), temp("save-as-b"));
    let mut s = led();
    s.run("project.save", json!({"path": a.join("LED Board.ccprj")})).unwrap();
    std::fs::create_dir_all(a.join("notes")).unwrap();
    std::fs::write(a.join("notes/todo.txt"), "order parts").unwrap();
    std::fs::create_dir_all(a.join("Project Outputs")).unwrap();
    std::fs::write(a.join("Project Outputs/top.gbr"), "G04*").unwrap();
    std::fs::create_dir_all(a.join(".coppercraft/autosave")).unwrap();

    let dest = b.join("Copy").join("Blinky.ccprj");
    let out = s.run("project.save_as", json!({"path": dest})).unwrap();
    let copy = b.join("Copy");
    assert_eq!(std::fs::read_to_string(copy.join("notes/todo.txt")).unwrap(), "order parts");
    for gone in ["Project Outputs", ".coppercraft", "LED Board.ccprj"] {
        assert!(!copy.join(gone).exists(), "{gone} should not be copied: {out}");
    }
    // Documents keep their own file names; the save writes them fresh.
    assert!(copy.join("Blinky.ccprj").exists() && copy.join("LED Board.ccpcb").exists() && copy.join(".git").is_dir() && copy.join(".gitignore").exists(), "{out}");
    assert!(!out["new_repository"].is_null(), "{out}");
    assert_eq!(s.path.as_deref(), Some(dest.as_path()));
    assert!(!s.dirty);
    let again = coppercraft_model::file::open(&dest).unwrap();
    assert_eq!(again.boards[0].components.len(), s.project.boards[0].components.len());
    // The original is untouched.
    assert!(a.join("LED Board.ccprj").exists() && a.join("notes/todo.txt").exists());
    let _ = std::fs::remove_dir_all(&a);
    let _ = std::fs::remove_dir_all(&b);
}

#[test]
fn history_lists_changes_and_undo_takes_steps() {
    let mut s = coppercraft_engine::session();
    s.run("project.new", json!({"name": "H"})).unwrap();
    s.run("pcb.board.add", json!({"name": "PCB1"})).unwrap();
    for x in 0..3 {
        s.run("pcb.place.via", json!({"board": 0, "at": [x * 1_000_000, 0], "diameter": 600_000, "hole": 300_000})).unwrap();
    }
    let h = s.run("edit.history", json!({})).unwrap();
    assert_eq!(h["undo"].as_array().unwrap().len(), 4, "{h}");
    let undone = s.run("edit.undo", json!({"steps": 2})).unwrap();
    assert_eq!(undone["undone"].as_array().unwrap().len(), 2);
    assert_eq!(s.project.boards[0].items.len(), 1);
    let h = s.run("edit.history", json!({})).unwrap();
    assert_eq!((h["undo"].as_array().unwrap().len(), h["redo"].as_array().unwrap().len()), (2, 2), "{h}");
    let e = s.run("edit.redo", json!({"steps": 5})).unwrap_err().to_string();
    assert!(e.contains("only 2 changes can be redone"), "{e}");
    s.run("edit.redo", json!({})).unwrap();
    assert_eq!(s.project.boards[0].items.len(), 2);
    // A plain undo with nothing left is quiet.
    s.run("edit.undo", json!({"steps": 3})).unwrap();
    assert_eq!(s.run("edit.undo", json!({})).unwrap()["undone"], json!([]));
}

/// An Untitled project takes its name from the file, or the folder, it is first saved to; a named one keeps its name.
#[test]
fn untitled_project_is_named_by_its_first_save() {
    let dir = temp("untitled");
    let mut s = coppercraft_engine::session();
    assert_eq!(s.project.name, "Untitled");
    s.run("project.save", json!({"path": dir.join("a").join("rt.ccprj")})).unwrap();
    assert_eq!(s.project.name, "rt");
    assert!(std::fs::read_to_string(dir.join("a").join("rt.ccprj")).unwrap().contains("\"rt\""));
    s.run("project.save_as", json!({"path": dir.join("b").join("other.ccprj")})).unwrap();
    assert_eq!(s.project.name, "rt");

    let mut s = coppercraft_engine::session();
    let r = s.run("project.save", json!({"path": dir.join("Blinky")})).unwrap();
    assert_eq!(s.project.name, "Blinky");
    assert!(r["path"].as_str().unwrap().ends_with("Blinky.ccprj"), "{r}");

    let mut s = coppercraft_engine::session();
    s.run("project.save_as", json!({"path": dir.join("c").join("fresh.ccprj")})).unwrap();
    assert_eq!(s.project.name, "fresh");
    std::fs::remove_dir_all(&dir).ok();
}
