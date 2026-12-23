//! git with Coppercraft's merge driver: two branches moving neighbouring components (one line
//! apart in the .ccpcb, which plain git calls a conflict) merge cleanly.

use coppercraft_engine::Session;
use serde_json::{Value, json};
use std::path::Path;
use std::process::Command;

fn git(dir: &Path, args: &[&str]) -> std::process::Output {
    Command::new("git").args(["-c", "user.name=t", "-c", "user.email=t@t"]).args(args).current_dir(dir).output().unwrap()
}

fn open(file: &Path) -> Session {
    let mut s = coppercraft_engine::session();
    s.run("project.open", json!({"path": file})).unwrap();
    s
}

fn nudge(s: &mut Session, designator: &str, dx: i64) {
    let c = s.project.boards[0].components.iter().find(|c| c.designator == designator).unwrap();
    let (x, y) = (c.placement.at.x + dx, c.placement.at.y);
    s.run("pcb.component.place", json!({"board": 0, "designator": designator, "at": [x, y]})).unwrap();
}

fn x_of(s: &Session, designator: &str) -> i64 {
    s.project.boards[0].components.iter().find(|c| c.designator == designator).unwrap().placement.at.x
}

#[test]
fn neighbouring_components_merge_with_the_driver() {
    if Command::new("git").arg("--version").output().is_err() {
        eprintln!("git not installed; skipped");
        return;
    }
    let dir = std::env::temp_dir().join(format!("coppercraft-cli-merge-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("LED Board.ccprj");
    let script: Value = serde_json::from_str(include_str!("../../../examples/led-board/design.json")).unwrap();
    let mut s = coppercraft_engine::session();
    s.run_script(&script).unwrap();
    s.run("project.save", json!({"path": file})).unwrap();
    assert!(std::fs::read_to_string(dir.join(".gitattributes")).unwrap().contains("*.ccpcb merge=coppercraft"));
    // Point the driver at this build's binary (the app finds the one beside itself).
    let driver = format!("'{}' merge-driver %O %A %B", env!("CARGO_BIN_EXE_coppercraft-cli"));
    assert!(git(&dir, &["config", "merge.coppercraft.driver", &driver]).status.success());
    s.run("vcs.commit", json!({"message": "LED board"})).unwrap();

    // C1 and D1 are on neighbouring lines (the board takes parts in designator order).
    let pcb = std::fs::read_to_string(dir.join("LED Board.ccpcb")).unwrap();
    let line = |d: &str| pcb.lines().position(|l| l.starts_with("{\"component\":") && l.contains(&format!("\"designator\":\"{d}\""))).unwrap();
    assert_eq!(line("D1"), line("C1") + 1);
    let (c1, d1) = (x_of(&s, "C1"), x_of(&s, "D1"));
    let base = String::from_utf8(git(&dir, &["rev-parse", "--abbrev-ref", "HEAD"]).stdout).unwrap().trim().to_string();

    assert!(git(&dir, &["checkout", "-q", "-b", "move-c1"]).status.success());
    let mut a = open(&file);
    nudge(&mut a, "C1", 1_000_000);
    a.run("vcs.commit", json!({"message": "Move C1"})).unwrap();

    assert!(git(&dir, &["checkout", "-q", &base]).status.success());
    let mut b = open(&file);
    nudge(&mut b, "D1", -2_000_000);
    b.run("vcs.commit", json!({"message": "Move D1"})).unwrap();

    let m = git(&dir, &["merge", "--no-edit", "move-c1"]);
    assert!(m.status.success(), "merge: {}{}", String::from_utf8_lossy(&m.stdout), String::from_utf8_lossy(&m.stderr));
    let merged = open(&file);
    assert_eq!((x_of(&merged, "C1"), x_of(&merged, "D1")), (c1 + 1_000_000, d1 - 2_000_000));
    let st = git(&dir, &["status", "--porcelain"]);
    assert!(st.stdout.is_empty(), "{}", String::from_utf8_lossy(&st.stdout));

    // The same component moved differently on both sides is a real conflict.
    assert!(git(&dir, &["checkout", "-q", "-b", "other"]).status.success());
    let mut a = open(&file);
    nudge(&mut a, "D1", 1_000_000);
    a.run("vcs.commit", json!({"message": "D1 right"})).unwrap();
    assert!(git(&dir, &["checkout", "-q", &base]).status.success());
    let mut b = open(&file);
    nudge(&mut b, "D1", -1_000_000);
    b.run("vcs.commit", json!({"message": "D1 left"})).unwrap();
    let m = git(&dir, &["merge", "--no-edit", "other"]);
    assert!(!m.status.success());
    let text = std::fs::read_to_string(dir.join("LED Board.ccpcb")).unwrap();
    assert_eq!(text.matches("<<<<<<< ours").count(), 1, "one marked conflict, the rest merged");
    let _ = std::fs::remove_dir_all(&dir);
}
