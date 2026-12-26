//! A save that fails leaves the project on disk as it was, and Save can be pressed again (#1128).

use coppercraft_engine::Session;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn temp(name: &str) -> Dir {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("coppercraft-failed-save-{name}-{}-{t}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    Dir(dir)
}

fn run(s: &mut Session, id: &str, v: Value) -> Value {
    s.run(id, v).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.is_file()).map(|p| (p.clone(), std::fs::read(&p).unwrap())).collect()
}

/// Until it is dropped, `file` cannot be written: a folder has the name of its temporary file.
struct Locked(PathBuf);

fn lock(file: &Path) -> Locked {
    let tmp = file.with_file_name(format!(".{}.tmp{}", file.file_name().unwrap().to_string_lossy(), std::process::id()));
    std::fs::create_dir(&tmp).unwrap();
    Locked(tmp)
}

impl Drop for Locked {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir(&self.0);
    }
}

fn design(dir: &Path) -> (Session, PathBuf) {
    let file = dir.join("p.ccprj");
    let mut s = coppercraft_engine::session();
    run(&mut s, "sch.sheet.add", json!({"name": "Main"}));
    run(&mut s, "pcb.board.add", json!({"name": "Board"}));
    run(&mut s, "project.save", json!({"path": file}));
    run(&mut s, "sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["100mm", "100mm"], "designator": "R1"}));
    run(&mut s, "pcb.outline.rect", json!({"a": [0, 0], "b": ["20mm", "10mm"]}));
    (s, file)
}

/// The library is written with the design: when it cannot be, the design is not either.
#[test]
fn a_failed_save_changes_nothing_and_blames_nobody() {
    for name in ["Main.ccsch", "Board.ccpcb", "p.cclib", "p.ccprj"] {
        let dir = temp("each");
        let (mut s, file) = design(&dir.0);
        let (old, project) = (files(&dir.0), s.project.clone());
        let locked = lock(&dir.0.join(name));
        for _ in 0..2 {
            let e = s.run("project.save", json!({})).unwrap_err().to_string();
            assert!(e.contains(&format!("cannot write {name}: ")) && e.contains("Nothing was saved"), "{name}: {e}");
            assert!(files(&dir.0) == old, "{name}");
            assert!(s.dirty && s.project == project, "{name}");
        }
        drop(locked);
        // A change by another program in between is still noticed.
        let sheet = dir.0.join("Main.ccsch");
        std::fs::write(&sheet, [&old[&sheet][..], b"\n"].concat()).unwrap();
        let e = s.run("project.save", json!({})).unwrap_err().to_string();
        assert!(e.contains("Main.ccsch changed on disk"), "{name}: {e}");
        std::fs::write(&sheet, &old[&sheet]).unwrap();
        run(&mut s, "project.save", json!({}));
        assert!(!s.dirty);
        let mut back = coppercraft_engine::session();
        run(&mut back, "project.open", json!({"path": file}));
        assert_eq!((&back.project.sheets, &back.project.boards, &back.project.libraries), (&s.project.sheets, &s.project.boards, &s.project.libraries), "{name}");
        assert!(dir.0.join("p.cclib").is_file() && s.project.libraries.len() == 1);
    }
}

#[test]
fn a_failed_first_save_leaves_the_project_untitled_and_no_files() {
    let dir = temp("first");
    let mut s = coppercraft_engine::session();
    run(&mut s, "sch.sheet.add", json!({"name": "Main"}));
    let (name, file) = (s.project.name.clone(), dir.0.join("mine.ccprj"));
    let locked = lock(&file);
    s.run("project.save", json!({"path": file})).unwrap_err();
    assert_eq!((&s.project.name, &s.path), (&name, &None));
    assert!(files(&dir.0).is_empty());
    drop(locked);
    run(&mut s, "project.save", json!({"path": file}));
    assert_eq!(s.project.name, "mine");
}

#[test]
fn a_project_opens_without_its_logo_and_pictures_and_says_so() {
    let dir = temp("pictures");
    let (mut s, file) = design(&dir.0);
    let png = dir.0.join("in.png");
    // The header of a PNG of 2 by 1 pixels.
    std::fs::write(&png, b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x02\0\0\0\x01\x08\x02\0\0\0").unwrap();
    run(&mut s, "project.logo", json!({"path": png}));
    run(&mut s, "sch.place.drawing_tools.graphic", json!({"sheet": 0, "path": png, "a": ["1000mil", "1000mil"], "width": "40mm"}));
    run(&mut s, "project.save", json!({}));
    std::fs::remove_file(dir.0.join("logo.png")).unwrap();
    std::fs::remove_dir_all(dir.0.join("images")).unwrap();
    let mut s = coppercraft_engine::session();
    let warnings = |r: &Value| r["warnings"].as_array().unwrap().iter().map(|w| w.as_str().unwrap().to_string()).collect::<Vec<_>>();
    let said = warnings(&run(&mut s, "project.open", json!({"path": file})));
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(said.iter().any(|w| w.contains("logo.png") && w.contains("project.logo")) && said.iter().any(|w| w.contains("a picture on Main is missing (images/")), "{said:?}");
    run(&mut s, "pcb.outline.rect", json!({"a": [0, 0], "b": ["30mm", "10mm"]}));
    run(&mut s, "project.save", json!({}));
    assert_eq!(warnings(&run(&mut s, "project.open", json!({"path": file}))), said, "a save keeps them named");
    // Without the logo for good.
    run(&mut s, "project.logo", json!({"clear": true}));
    run(&mut s, "project.save", json!({}));
    assert_eq!(warnings(&run(&mut s, "project.open", json!({"path": file}))).len(), 1);
}
