//! Saving a project never loses parts from the `.cclib` beside it.

use coppercraft_engine::Session;
use serde_json::json;
use std::path::{Path, PathBuf};

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cc-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn design() -> Session {
    let mut s = coppercraft_engine::session();
    s.run("sch.sheet.add", json!({"name": "Top"})).unwrap();
    s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["10mm", "10mm"]})).unwrap();
    s
}

fn files(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut out: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).filter(|p| p.is_file()).map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), std::fs::read(&p).unwrap())).collect();
    out.sort();
    out
}

fn library(s: &Session, id: &str, description: &str) -> String {
    let mut part = s.library.get("RES-0603").unwrap().clone();
    (part.id, part.mpn, part.description) = (id.into(), id.into(), description.into());
    coppercraft_parts::cclib::to_text(&[part])
}

#[test]
fn a_library_that_does_not_load_is_never_overwritten() {
    let dir = folder("lib-broken");
    let path = dir.join("foo.ccprj");
    design().run("project.save", json!({"path": path})).unwrap();
    let lib = dir.join("foo.cclib");
    std::fs::write(&lib, format!("<<<<<<< HEAD\n{}", std::fs::read_to_string(&lib).unwrap())).unwrap();
    let mut s = coppercraft_engine::session();
    let r = s.run("project.open", json!({"path": path})).unwrap();
    assert!(r["warnings"][0].as_str().unwrap().contains("foo.cclib"), "{r}");
    s.run("sch.sheet.add", json!({"name": "More"})).unwrap();
    let before = files(&dir);
    for (cmd, args) in [("project.save", json!({})), ("project.save_as", json!({"path": dir.join("other/bar.ccprj")}))] {
        let e = s.run(cmd, args).unwrap_err().to_string();
        assert!(e.contains("foo.cclib") && e.contains("nothing was saved"), "{cmd}: {e}");
        assert!(s.dirty && s.path.as_deref() == Some(path.as_path()), "{cmd}");
        assert_eq!(files(&dir), before, "{cmd}");
    }
    assert!(!dir.join("other/bar.ccprj").exists());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_first_save_beside_another_library_keeps_its_parts() {
    let dir = folder("lib-beside");
    let (path, lib) = (dir.join("foo.ccprj"), dir.join("foo.cclib"));
    let mut s = design();
    let other = library(&s, "THEIRS", "someone else's");
    std::fs::write(&lib, &other).unwrap();
    s.run("project.save", json!({"path": path})).unwrap();
    let ids = |lib: &Path| coppercraft_parts::cclib::load(lib).unwrap().into_iter().map(|p| p.id).collect::<Vec<_>>();
    assert_eq!(ids(&lib), ["RES-0603", "THEIRS"]);
    // Saving again, before and after reopening, gives the same bytes.
    let first = files(&dir);
    s.run("project.save", json!({})).unwrap();
    assert_eq!(files(&dir), first);
    s.run("project.open", json!({"path": path})).unwrap();
    s.run("project.save", json!({})).unwrap();
    assert_eq!(files(&dir), first);

    // The same id with other content is not picked between.
    let dir2 = folder("lib-clash");
    let mut s = design();
    let other = library(&s, "RES-0603", "a different resistor");
    std::fs::write(dir2.join("foo.cclib"), &other).unwrap();
    let e = s.run("project.save", json!({"path": dir2.join("foo.ccprj")})).unwrap_err().to_string();
    assert!(e.contains("`RES-0603`") && e.contains("foo.cclib"), "{e}");
    assert!(s.dirty && s.path.is_none());
    assert_eq!(files(&dir2), [("foo.cclib".to_string(), other.into_bytes())]);

    // A part this session had and dropped stays dropped.
    let mut s = coppercraft_engine::session();
    s.run("project.open", json!({"path": path})).unwrap();
    s.library.parts.retain(|p| p.id != "THEIRS");
    s.project_parts.retain(|p| p != "THEIRS");
    s.run("project.save", json!({})).unwrap();
    assert_eq!(ids(&lib), ["RES-0603"]);
    std::fs::remove_dir_all(&dir).ok();
    std::fs::remove_dir_all(&dir2).ok();
}

#[test]
fn a_footprint_edit_of_a_built_in_saves_and_stays_in_the_library() {
    for reopen in [true, false] {
        let dir = folder(&format!("lib-edit-{reopen}"));
        let (path, lib) = (dir.join("foo.ccprj"), dir.join("foo.cclib"));
        let mut s = design();
        s.run("project.save", json!({"path": path})).unwrap();
        if reopen {
            s = coppercraft_engine::session();
            s.run("project.open", json!({"path": path})).unwrap();
        }
        s.run("part.open", json!({"part": "RES-0603"})).unwrap();
        s.run("part.footprint.origin", json!({"part": "RES-0603-EDIT", "to": "pin1"})).unwrap();
        s.run("part.save", json!({"part": "RES-0603-EDIT"})).unwrap();
        let footprint = |id: &str| coppercraft_parts::cclib::load(&lib).unwrap().into_iter().find(|p| p.id == id).unwrap().footprint;
        let (edited, built_in) = (footprint("RES-0603-EDIT"), footprint("RES-0603"));
        assert_ne!(edited, built_in, "part.save leaves the record of the built-in alone");
        s.run("project.save", json!({})).unwrap_or_else(|e| panic!("reopen {reopen}: {e}"));
        assert_eq!((footprint("RES-0603-EDIT"), footprint("RES-0603")), (edited, built_in), "reopen {reopen}");
        let first = files(&dir);
        s.run("project.save", json!({})).unwrap();
        assert_eq!(files(&dir), first);
        std::fs::remove_dir_all(&dir).ok();
    }
}

#[test]
fn a_changed_copy_of_a_generated_part_stays_in_the_library() {
    let dir = folder("lib-generated");
    let (path, lib) = (dir.join("foo.ccprj"), dir.join("foo.cclib"));
    let mut s = design();
    s.run("sch.place.part", json!({"sheet": 0, "part": "RC0603FR-0710KL", "at": ["30mm", "10mm"]})).unwrap();
    s.run("project.save", json!({"path": path})).unwrap();
    let mut parts = coppercraft_parts::cclib::load(&lib).unwrap();
    parts.iter_mut().find(|p| p.id == "RC0603FR-0710KL").unwrap().description = "changed in the file".into();
    coppercraft_parts::cclib::save(&lib, &parts).unwrap();
    s.run("project.save", json!({})).unwrap();
    let kept = coppercraft_parts::cclib::load(&lib).unwrap().into_iter().find(|p| p.id == "RC0603FR-0710KL").unwrap();
    assert_eq!(kept.description, "changed in the file");
    std::fs::remove_dir_all(&dir).ok();
}
