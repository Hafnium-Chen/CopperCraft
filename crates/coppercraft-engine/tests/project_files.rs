//! The LED example saved as a `.ccprj` with its documents beside it: equal after a round trip,
//! byte-identical when saved again, and one moved component is one changed line.

use coppercraft_engine::Session;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

fn led() -> Session {
    let script: Value = serde_json::from_str(include_str!("../../../examples/led-board/design.json")).unwrap();
    let mut s = coppercraft_engine::session();
    s.run_script(&script).unwrap();
    s
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("coppercraft-engine-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn read_all(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    for sub in ["", "models"] {
        let Ok(rd) = std::fs::read_dir(dir.join(sub)) else { continue };
        for e in rd {
            let p = e.unwrap().path();
            if p.is_file() {
                out.push((p.strip_prefix(dir).unwrap().to_path_buf(), std::fs::read(&p).unwrap()));
            }
        }
    }
    out.sort();
    out
}

#[test]
fn led_board_round_trips_through_text_files() {
    let dir = scratch("led");
    let mut s = led();
    let saved = s.run("project.save", json!({"path": dir.join("LED Board.ccprj")})).unwrap();
    let header = PathBuf::from(saved["path"].as_str().unwrap());
    assert_eq!(s.path.as_deref(), Some(header.as_path()));
    let names: Vec<PathBuf> = read_all(&dir).into_iter().map(|(p, _)| p).collect();
    assert_eq!(names, [".gitattributes", ".gitignore", "LED Board.cceco", "LED Board.cclib", "LED Board.ccpcb", "LED Board.ccprj", "Main.ccsch"].map(PathBuf::from));
    assert!(dir.join(".git").is_dir(), "the first save of a new project makes a repository");
    assert_eq!(saved["new_repository"].as_str().map(PathBuf::from), Some(dir.clone()));

    assert_eq!(coppercraft_model::file::open(&header).unwrap(), s.project);

    let first = read_all(&dir);
    let mut again = coppercraft_engine::session();
    again.run("project.open", json!({"path": header})).unwrap();
    again.run("project.save", json!({})).unwrap();
    assert_eq!(read_all(&dir), first, "a second save is byte-identical");

    let pcb = dir.join("LED Board.ccpcb");
    let before = std::fs::read_to_string(&pcb).unwrap();
    let r1 = s.project.boards[0].components.iter().position(|c| c.designator == "R1").unwrap();
    s.project.boards[0].components[r1].placement.at.x += 1_000_000;
    s.run("project.save", json!({})).unwrap();
    let after = std::fs::read_to_string(&pcb).unwrap();
    let (b, a): (Vec<&str>, Vec<&str>) = (before.lines().collect(), after.lines().collect());
    assert_eq!(a.len(), b.len());
    let changed: Vec<usize> = (0..a.len()).filter(|&i| a[i] != b[i]).collect();
    assert_eq!(changed.len(), 1, "exactly one line changes");
    assert!(a[changed[0]].starts_with("{\"component\":") && a[changed[0]].contains("\"R1\""));
    let _ = std::fs::remove_dir_all(&dir);
}
