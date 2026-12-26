//! Removing a sheet or board: its file stays, or goes to the Trash at the next save (#1125).
//! The Trash here is a folder of the test's own, `Trash` beside the project's folder.

use coppercraft_engine::Session;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

fn to_folder(file: &Path) -> Result<(), String> {
    let root = file.ancestors().find(|a| a.join("Trash").is_dir()).ok_or("no Trash folder")?;
    std::fs::rename(file, root.join("Trash").join(file.file_name().unwrap())).map_err(|e| e.to_string())
}

fn session() -> Session {
    let mut s = coppercraft_engine::session();
    s.trash = to_folder;
    s
}

/// A folder of the test's own that goes when the test ends.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Scratch {
    fn file(&self, name: &str) -> PathBuf {
        self.0.join("p").join(name)
    }
    fn trashed(&self) -> Vec<String> {
        names(&self.0.join("Trash"))
    }
    fn docs(&self) -> Vec<String> {
        names(&self.0.join("p")).into_iter().filter(|n| n.ends_with(".ccsch") || n.ends_with(".ccpcb")).collect()
    }
    fn listed(&self) -> String {
        std::fs::read_to_string(self.file("P.ccprj")).unwrap()
    }
}

fn names(dir: &Path) -> Vec<String> {
    let mut all: Vec<String> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    all.sort();
    all
}

fn wire(s: &mut Session, sheet: &str) {
    let i = s.project.sheets.iter().position(|d| d.name == sheet).unwrap();
    s.run("sch.place.wire", json!({"sheet": i, "points": [[0, 0], ["100mil", 0]]})).unwrap();
}

/// A saved project with the sheets Main and Power and the board Board.
fn saved(name: &str) -> (Scratch, Session) {
    let root = std::env::temp_dir().join(format!("coppercraft-remove-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("Trash")).unwrap();
    std::fs::create_dir_all(root.join("p")).unwrap();
    let at = Scratch(root.canonicalize().unwrap());
    let mut s = session();
    s.run("project.new", json!({"name": "P"})).unwrap();
    s.run("sch.sheet.add", json!({"name": "Main"})).unwrap();
    s.run("sch.sheet.add", json!({"name": "Power"})).unwrap();
    s.run("pcb.board.add", json!({"name": "Board"})).unwrap();
    wire(&mut s, "Power");
    s.run("project.save", json!({"path": at.file("P.ccprj")})).unwrap();
    assert_eq!(at.docs(), ["Board.ccpcb", "Main.ccsch", "Power.ccsch"]);
    (at, s)
}

fn run(s: &mut Session, id: &str, v: Value) -> Value {
    s.run(id, v).unwrap()
}

fn save(s: &mut Session) -> Vec<String> {
    let v = run(s, "project.save", json!({}));
    serde_json::from_value(v["warnings"].clone()).unwrap()
}

fn sheets(s: &Session) -> Vec<&str> {
    s.project.sheets.iter().map(|d| d.name.as_str()).collect()
}

fn reopened(at: &Scratch) -> Session {
    let mut s = session();
    s.run("project.open", json!({"path": at.file("P.ccprj")})).unwrap();
    s
}

#[test]
fn a_removed_sheet_keeps_its_file_and_can_be_added_back() {
    let (at, mut s) = saved("keep");
    let was = std::fs::read(at.file("Power.ccsch")).unwrap();
    let v = run(&mut s, "sch.sheet.remove", json!({"sheet": "Power"}));
    assert_eq!((v["file"].as_str(), &v["at_next_save"]), (at.file("Power.ccsch").to_str(), &json!("stays on disk")));
    assert!(save(&mut s).is_empty());
    assert_eq!(std::fs::read(at.file("Power.ccsch")).unwrap(), was);
    assert!(!at.listed().contains("Power") && at.trashed().is_empty());
    // Added back it is saved to the file it had.
    run(&mut s, "project.add_existing_to_project", json!({"path": "Power.ccsch"}));
    assert_eq!(sheets(&s), ["Main", "Power"]);
    save(&mut s);
    assert_eq!(at.docs(), ["Board.ccpcb", "Main.ccsch", "Power.ccsch"]);
    // And after opening the project again.
    run(&mut s, "sch.sheet.remove", json!({"sheet": "Power"}));
    save(&mut s);
    let mut s = reopened(&at);
    assert_eq!(sheets(&s), ["Main"]);
    run(&mut s, "project.add_existing_to_project", json!({"path": "Power.ccsch"}));
    save(&mut s);
    assert_eq!(at.docs(), ["Board.ccpcb", "Main.ccsch", "Power.ccsch"]);
    let s = reopened(&at);
    assert_eq!((sheets(&s), s.project.sheets[1].items.len()), (vec!["Main", "Power"], 1));
}

#[test]
fn a_deleted_file_goes_to_the_trash_at_the_save_and_not_before() {
    let (at, mut s) = saved("delete");
    let v = run(&mut s, "sch.sheet.remove", json!({"sheet": "Power", "delete_file": true}));
    assert_eq!(v["at_next_save"], json!("goes to the Trash"));
    let v = run(&mut s, "pcb.board.remove", json!({"board": 0, "delete_file": true}));
    assert_eq!(v["file"].as_str(), at.file("Board.ccpcb").to_str());
    coppercraft_engine::autosave::write(&s).unwrap();
    assert!(at.docs().len() == 3 && at.trashed().is_empty(), "only a save touches the files");
    assert!(save(&mut s).is_empty());
    assert_eq!((at.docs(), at.trashed()), (vec!["Main.ccsch".to_string()], vec!["Board.ccpcb".to_string(), "Power.ccsch".to_string()]));
    // What is put there later is not the file that was agreed to.
    std::fs::write(at.file("Power.ccsch"), "mine\n").unwrap();
    wire(&mut s, "Main");
    assert!(save(&mut s).is_empty());
    assert_eq!(std::fs::read(at.file("Power.ccsch")).unwrap(), b"mine\n");
}

/// Undo before the save leaves nothing to do; after it the sheet is saved to its own file again.
/// Redo and another save do the same as the first time.
#[test]
fn undo_and_redo_are_right_before_and_after_a_save() {
    for delete in [false, true] {
        let (at, mut s) = saved(&format!("undo-{delete}"));
        let (was, before) = (std::fs::read(at.file("Power.ccsch")).unwrap(), s.project.clone());
        let all = at.docs();
        let there = |at: &Scratch| (at.file("Power.ccsch").exists(), at.trashed().len());
        run(&mut s, "sch.sheet.remove", json!({"sheet": "Power", "delete_file": delete}));
        run(&mut s, "edit.undo", json!({}));
        save(&mut s);
        assert_eq!((there(&at), at.docs()), ((true, 0), all.clone()), "undone before the save");
        run(&mut s, "edit.redo", json!({}));
        for _ in 0..2 {
            assert!(save(&mut s).is_empty());
            assert_eq!((there(&at), at.listed().contains("Power")), ((!delete, usize::from(delete)), false));
            run(&mut s, "edit.undo", json!({}));
            assert!(s.dirty && s.project.sheets == before.sheets);
            save(&mut s);
            assert_eq!((at.docs(), std::fs::read(at.file("Power.ccsch")).unwrap()), (all.clone(), was.clone()), "undone after the save");
            assert_eq!(sheets(&reopened(&at)), ["Main", "Power"]);
            run(&mut s, "edit.redo", json!({}));
            assert_eq!(sheets(&s), ["Main"]);
        }
    }
}

/// A kept file that was changed since is not written over when undo brings the sheet back.
#[test]
fn undo_after_a_save_leaves_a_file_that_changed_since() {
    let (at, mut s) = saved("changed");
    run(&mut s, "sch.sheet.remove", json!({"sheet": "Power"}));
    save(&mut s);
    std::fs::write(at.file("Power.ccsch"), "mine\n").unwrap();
    run(&mut s, "edit.undo", json!({}));
    save(&mut s);
    assert_eq!(std::fs::read(at.file("Power.ccsch")).unwrap(), b"mine\n");
    assert_eq!((at.docs().len(), sheets(&reopened(&at))), (4, vec!["Main", "Power"]));
}

/// Nor is it by a new sheet of the same name, before the save that takes the old one out or after.
#[test]
fn a_new_sheet_of_the_same_name_gets_a_file_of_its_own() {
    let (at, mut s) = saved("same-name");
    let was = std::fs::read(at.file("Power.ccsch")).unwrap();
    run(&mut s, "sch.sheet.remove", json!({"sheet": "Power"}));
    run(&mut s, "sch.sheet.add", json!({"name": "Power"}));
    save(&mut s);
    assert_eq!((at.docs().len(), std::fs::read(at.file("Power.ccsch")).unwrap()), (4, was));
    assert_eq!(reopened(&at).project.sheets[1].items.len(), 0);
}

#[test]
fn a_file_already_gone_is_no_error() {
    let (at, mut s) = saved("gone");
    std::fs::remove_file(at.file("Power.ccsch")).unwrap();
    run(&mut s, "sch.sheet.remove", json!({"sheet": "Power", "delete_file": true}));
    assert!(save(&mut s).is_empty() && at.trashed().is_empty());
    run(&mut s, "edit.undo", json!({}));
    save(&mut s);
    assert_eq!(at.docs(), ["Board.ccpcb", "Main.ccsch", "Power.ccsch"]);
}

/// Two documents can have one file, in this project or in another beside it.
#[test]
fn a_file_two_documents_share_is_not_deleted() {
    let (at, mut s) = saved("shared");
    let other = at.file("Q.ccprj");
    std::fs::copy(at.file("P.ccprj"), &other).unwrap();
    let e = s.run("sch.sheet.remove", json!({"sheet": "Power", "delete_file": true})).unwrap_err().to_string();
    assert!(e.contains("Q.ccprj") && e.contains("Power.ccsch") && sheets(&s).len() == 2, "{e}");
    // One that comes to share it after the question is seen at the save.
    std::fs::remove_file(&other).unwrap();
    run(&mut s, "sch.sheet.remove", json!({"sheet": "Power", "delete_file": true}));
    std::fs::copy(at.file("P.ccprj"), &other).unwrap();
    let said = save(&mut s);
    assert!(said.len() == 1 && said[0].contains("Q.ccprj") && at.file("Power.ccsch").is_file(), "{said:?}");
    std::fs::remove_file(&other).unwrap();

    // The same path twice in one project: the second gets an id of its own on opening.
    let line = at.listed().lines().find(|l| l.contains("Main.ccsch")).unwrap().to_string();
    std::fs::write(at.file("P.ccprj"), at.listed() + &line + "\n").unwrap();
    let mut s = reopened(&at);
    assert_eq!(sheets(&s), ["Main", "Main"]);
    for i in 0..2 {
        let e = s.run("sch.sheet.remove", json!({"sheet": i, "delete_file": true})).unwrap_err().to_string();
        assert!(e.contains("sheet Main has the same file"), "{e}");
    }
    run(&mut s, "sch.sheet.remove", json!({"sheet": 0}));
    save(&mut s);
    assert!(at.file("Main.ccsch").is_file());
    assert_eq!(sheets(&reopened(&at)), ["Main"]);
}

/// Without a Trash the file stays, the save says so, and the next one tries again.
#[test]
fn a_file_the_trash_does_not_take_stays_and_is_named() {
    let (at, mut s) = saved("refused");
    s.trash = |_| Err("there is no Trash on this disk".into());
    run(&mut s, "sch.sheet.remove", json!({"sheet": "Power", "delete_file": true}));
    let said = save(&mut s);
    let path = at.file("Power.ccsch");
    assert!(said.len() == 1 && said[0].contains(path.to_str().unwrap()) && said[0].contains("no Trash on this disk"), "{said:?}");
    assert!(path.is_file() && !at.listed().contains("Power"));
    // One that says it did and did not is not believed.
    s.trash = |_| Ok(());
    assert!(save(&mut s)[0].contains("still there"));
    s.trash = to_folder;
    assert!(save(&mut s).is_empty());
    assert_eq!(at.trashed(), ["Power.ccsch"]);
}

/// A file outside the project's folder is deleted only when its full path is given.
#[test]
fn a_file_outside_the_folder_needs_its_full_path() {
    let (at, mut s) = saved("outside");
    run(&mut s, "sch.sheet.remove", json!({"sheet": "Power"}));
    save(&mut s);
    std::fs::create_dir_all(at.0.join("theirs")).unwrap();
    let theirs = at.0.join("theirs/Power.ccsch");
    std::fs::rename(at.file("Power.ccsch"), &theirs).unwrap();
    let id = coppercraft_model::file::read_sheet(&std::fs::read_to_string(&theirs).unwrap()).unwrap().id.0;
    std::fs::write(at.file("P.ccprj"), at.listed() + &format!("{{\"sheet\":{{\"id\":{id},\"path\":\"../theirs/Power.ccsch\"}}}}\n")).unwrap();
    let mut s = reopened(&at);
    for wrong in [json!(true), json!(at.file("Power.ccsch"))] {
        let e = s.run("sch.sheet.remove", json!({"sheet": "Power", "delete_file": wrong})).unwrap_err().to_string();
        assert!(e.contains(theirs.to_str().unwrap()) && sheets(&s).len() == 2, "{e}");
    }
    run(&mut s, "sch.sheet.remove", json!({"sheet": "Power"}));
    save(&mut s);
    assert!(theirs.is_file(), "removing alone never touches it");
    run(&mut s, "edit.undo", json!({}));
    save(&mut s);
    assert!(at.listed().contains("../theirs/Power.ccsch") && !at.file("Power.ccsch").exists());
    run(&mut s, "sch.sheet.remove", json!({"sheet": "Power", "delete_file": theirs}));
    assert!(save(&mut s).is_empty());
    assert_eq!((theirs.exists(), at.trashed()), (false, vec!["Power.ccsch".to_string()]));
}

#[test]
fn a_document_never_saved_has_no_file_to_delete() {
    let (at, mut s) = saved("unsaved");
    run(&mut s, "sch.sheet.add", json!({"name": "New"}));
    let e = s.run("sch.sheet.remove", json!({"sheet": "New", "delete_file": true})).unwrap_err().to_string();
    assert!(e.contains("New was not removed") && e.contains("Leave out `delete_file`"), "{e}");
    let v = run(&mut s, "sch.sheet.remove", json!({"sheet": "New"}));
    assert!(v["file"].is_null());
    save(&mut s);
    assert_eq!(at.docs().len(), 3);
}

/// Save As leaves the old folder as it is, whatever was to be deleted there.
#[test]
fn a_save_elsewhere_deletes_nothing() {
    let (at, mut s) = saved("elsewhere");
    run(&mut s, "sch.sheet.remove", json!({"sheet": "Power", "delete_file": true}));
    run(&mut s, "project.save_copy", json!({"path": at.0.join("copy/P.ccprj")}));
    run(&mut s, "project.save_as", json!({"path": at.0.join("new/P.ccprj")}));
    save(&mut s);
    assert_eq!((at.docs().len(), at.trashed().len()), (3, 0));
    assert_eq!(names(&at.0.join("new")).iter().filter(|n| n.ends_with(".ccsch")).count(), 1);
}

/// The picture of a sheet that was removed stays with its file, and comes back with it.
#[test]
fn a_kept_sheet_keeps_its_pictures() {
    let (at, mut s) = saved("picture");
    let logo = at.0.join("dot.png");
    std::fs::write(&logo, DOT).unwrap();
    run(&mut s, "sch.place.drawing_tools.graphic", json!({"sheet": 1, "path": logo, "a": [0, 0], "width": "10mm"}));
    save(&mut s);
    let pictures = names(&at.file("images"));
    assert_eq!(pictures.len(), 1);
    run(&mut s, "sch.sheet.remove", json!({"sheet": "Power"}));
    save(&mut s);
    assert_eq!(names(&at.file("images")), pictures);
    let mut s = reopened(&at);
    assert!(s.project.images.is_empty());
    run(&mut s, "project.add_existing_to_project", json!({"path": "Power.ccsch"}));
    save(&mut s);
    assert_eq!(reopened(&at).project.images.len(), 1);
    // With the file the picture goes too.
    run(&mut s, "sch.sheet.remove", json!({"sheet": "Power", "delete_file": true}));
    save(&mut s);
    assert!(names(&at.file("images")).is_empty());
}

/// A device sheet is a copy of its file, which other projects follow: a save never writes to it,
/// though it is in the project's folder and no project lists it.
#[test]
fn a_device_sheets_file_is_not_saved_over() {
    let (at, mut s) = saved("device");
    let (file, was) = (at.file("Filter.ccsch"), std::fs::read(at.file("Power.ccsch")).unwrap());
    std::fs::write(&file, &was).unwrap();
    run(&mut s, "sch.place.device_sheet_symbol", json!({"sheet": 0, "at": ["4000mil", "5000mil"], "name": "Filter", "folder": file.parent()}));
    save(&mut s);
    run(&mut s, "project.add_existing_to_project", json!({"path": "Filter.ccsch"}));
    save(&mut s);
    assert_eq!(std::fs::read(&file).unwrap(), was);
}

/// One grey pixel.
const DOT: &[u8] = &[137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 0, 0, 0, 0, 58, 126, 155, 85, 0, 0, 0, 10, 73, 68, 65, 84, 120, 156, 99, 104, 0, 0, 0, 130, 0, 129, 119, 205, 114, 182, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130];
