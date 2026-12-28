//! A project whose `.ccprj` lists a sheet or board file that is not on disk opens with the rest,
//! keeps the missing line on save, and refuses only when none of its listed files is there.

use coppercraft_engine::Session;
use coppercraft_model::sch;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn temp(name: &str) -> Dir {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("coppercraft-missing-file-{name}-{}-{t}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    Dir(dir)
}

fn run(s: &mut Session, id: &str, v: Value) -> Value {
    s.run(id, v).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn saved(dir: &Path) -> (Session, PathBuf) {
    let file = dir.join("p.ccprj");
    let mut s = coppercraft_engine::session();
    run(&mut s, "sch.sheet.add", json!({"name": "Main"}));
    run(&mut s, "sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["100mm", "100mm"], "designator": "R1"}));
    run(&mut s, "sch.sheet.add", json!({"name": "Extra"}));
    run(&mut s, "sch.place.part", json!({"sheet": 1, "part": "RES-0603", "at": ["100mm", "100mm"], "designator": "R2"}));
    run(&mut s, "project.save", json!({"path": file}));
    (s, file)
}

fn open(file: &Path) -> Session {
    let mut s = coppercraft_engine::session();
    run(&mut s, "project.open", json!({"path": file}));
    s
}

fn parts(s: &Session) -> Vec<(String, Vec<String>)> {
    s.project.sheets.iter().map(|d| (d.name.clone(), d.items.iter().filter_map(|i| if let sch::Kind::Component(c) = &i.kind { Some(c.designator.clone()) } else { None }).collect())).collect()
}

#[test]
fn a_missing_sheet_is_left_out_kept_on_save_and_back_when_its_file_is() {
    let t = temp("one");
    let (_, file) = saved(&t.0);
    let (sheet, away) = (t.0.join("Extra.ccsch"), t.0.join("Extra.moved"));
    std::fs::rename(&sheet, &away).unwrap();
    let before = std::fs::read(&file).unwrap();
    let mut s = coppercraft_engine::session();
    let r = run(&mut s, "project.open", json!({"path": file}));
    assert_eq!(r["missing"], json!(["Extra.ccsch"]), "{r}");
    assert_eq!(parts(&s), vec![("Main".to_string(), vec!["R1".to_string()])]);
    run(&mut s, "project.save", json!({}));
    assert_eq!(std::fs::read(&file).unwrap(), before, "the missing line stays unchanged and in place");
    std::fs::rename(&away, &sheet).unwrap();
    let back = open(&file);
    assert_eq!(parts(&back), vec![("Main".to_string(), vec!["R1".to_string()]), ("Extra".to_string(), vec!["R2".to_string()])]);
    let mut again = coppercraft_engine::session();
    let r = run(&mut again, "project.open", json!({"path": file}));
    assert!(r["missing"].is_null(), "{r}");
}

#[test]
fn a_project_with_none_of_its_listed_files_refuses_and_names_them() {
    let t = temp("all");
    let (_, file) = saved(&t.0);
    for name in ["Main.ccsch", "Extra.ccsch"] {
        std::fs::rename(t.0.join(name), t.0.join(format!("{name}.moved"))).unwrap();
    }
    let mut s = coppercraft_engine::session();
    let e = s.run("project.open", json!({"path": file})).unwrap_err().to_string();
    assert_eq!(e, "none of the files this project lists are here: Main.ccsch, Extra.ccsch. Put them back beside the project file and open it again");
}

#[test]
fn a_damaged_file_still_refuses_to_open() {
    let t = temp("damaged");
    let (_, file) = saved(&t.0);
    std::fs::write(t.0.join("Extra.ccsch"), "not a CopperCraft file\n").unwrap();
    let mut s = coppercraft_engine::session();
    let e = s.run("project.open", json!({"path": file})).unwrap_err().to_string();
    assert!(e.contains("Extra.ccsch") && e.contains("not a CopperCraft file"), "{e}");
}
