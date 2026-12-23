//! Push and pull through a bare repository in a temp folder (never a real server): two clones
//! move different parts and merge clean, then move the same part and get a per-object conflict.

use coppercraft_engine::Session;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;

fn git(dir: &Path, args: &[&str]) -> bool {
    Command::new("git").args(["-c", "user.name=t", "-c", "user.email=t@t"]).args(args).current_dir(dir).output().unwrap().status.success()
}

fn open(file: &Path) -> Session {
    let mut s = coppercraft_engine::session();
    s.run("project.open", json!({"path": file})).unwrap();
    s
}

/// One command through this build's coppercraft-cli, so git's merge driver is this build too.
fn cli(file: &Path, id: &str, params: Value) -> Result<Value, String> {
    let out = Command::new(env!("CARGO_BIN_EXE_coppercraft-cli")).args(["do", id, &params.to_string(), "--open"]).arg(file).output().unwrap();
    if out.status.success() { Ok(serde_json::from_slice(&out.stdout).unwrap()) } else { Err(String::from_utf8_lossy(&out.stderr).into_owned()) }
}

fn at(s: &Session, designator: &str) -> (i64, i64) {
    let c = s.project.boards[0].components.iter().find(|c| c.designator == designator).unwrap();
    (c.placement.at.x, c.placement.at.y)
}

fn moved(file: &Path, designator: &str, dx: i64, message: &str) {
    let mut s = open(file);
    let (x, y) = at(&s, designator);
    s.run("pcb.component.place", json!({"board": 0, "designator": designator, "at": [x + dx, y]})).unwrap();
    s.run("vcs.commit", json!({"message": message})).unwrap();
}

#[test]
fn two_clones_push_pull_and_merge() {
    if Command::new("git").arg("--version").output().is_err() {
        eprintln!("git not installed; skipped");
        return;
    }
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos();
    let dir = std::env::temp_dir().join(format!("coppercraft-cli-remote-{}-{nanos}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let hub = dir.join("hub.git");
    assert!(git(&dir, &["init", "-q", "--bare", "-b", "main", "hub.git"]));

    // Alice makes the project, sets the remote and pushes.
    let a: PathBuf = dir.join("alice").join("LED Board.ccprj");
    let script: Value = serde_json::from_str(include_str!("../../../examples/led-board/design.json")).unwrap();
    let mut s = coppercraft_engine::session();
    s.run_script(&script).unwrap();
    s.run("project.save", json!({"path": a})).unwrap();
    assert!(git(a.parent().unwrap(), &["checkout", "-q", "-B", "main"]));
    s.run("vcs.commit", json!({"message": "LED board"})).unwrap();
    let e = s.run("vcs.push", json!({})).unwrap_err().to_string();
    assert!(e.contains("no remote is set"), "{e}");
    let r = s.run("vcs.remote.set", json!({"url": hub.to_string_lossy()})).unwrap();
    assert_eq!(r["url"], hub.to_string_lossy().as_ref());
    let p = s.run("vcs.push", json!({})).unwrap();
    assert_eq!((p["branch"].as_str(), p["revisions"].as_u64()), (Some("main"), Some(1)));

    // Bob clones it.
    assert!(git(&dir, &["clone", "-q", "hub.git", "bob"]));
    let b = dir.join("bob").join("LED Board.ccprj");
    let (r1, d1) = (at(&open(&a), "R1"), at(&open(&a), "D1"));

    // Different parts: both merge clean.
    moved(&a, "R1", 1_000_000, "Move R1");
    open(&a).run("vcs.push", json!({})).unwrap();
    moved(&b, "D1", -1_000_000, "Move D1");
    let e = open(&b).run("vcs.push", json!({})).unwrap_err().to_string();
    assert!(e.contains("pull first"), "{e}");
    let pulled = cli(&b, "vcs.pull", json!({})).unwrap();
    assert_eq!(pulled["conflicts"], json!([]), "{pulled}");
    assert_eq!(pulled["fast_forward"], false);
    let mut bob = open(&b);
    assert_eq!((at(&bob, "R1"), at(&bob, "D1")), ((r1.0 + 1_000_000, r1.1), (d1.0 - 1_000_000, d1.1)));
    bob.run("vcs.push", json!({})).unwrap();
    let pulled = cli(&a, "vcs.pull", json!({})).unwrap();
    assert_eq!(pulled["fast_forward"], true, "{pulled}");
    assert_eq!(at(&open(&a), "D1"), (d1.0 - 1_000_000, d1.1));
    assert_eq!(cli(&a, "vcs.pull", json!({})).unwrap()["up_to_date"], true);

    // The same part both ways: nothing changes and the conflict names it.
    moved(&a, "R1", 2_000_000, "R1 right");
    open(&a).run("vcs.push", json!({})).unwrap();
    moved(&b, "R1", -2_000_000, "R1 left");
    let pulled = cli(&b, "vcs.pull", json!({})).unwrap();
    let objects = pulled["conflicts"][0]["objects"].to_string();
    assert_eq!(pulled["conflicts"][0]["path"], "LED Board.ccpcb", "{pulled}");
    assert!(objects.contains("(R1) was changed differently on both sides"), "{objects}");
    assert_eq!(at(&open(&b), "R1"), (r1.0 - 1_000_000, r1.1));
    assert!(open(&b).run("vcs.status", json!({})).unwrap()["files"].as_array().unwrap().is_empty());
    // Taking their side settles it.
    let pulled = cli(&b, "vcs.pull", json!({"prefer": "theirs"})).unwrap();
    assert_eq!(pulled["conflicts"], json!([]), "{pulled}");
    assert_eq!(at(&open(&b), "R1"), (r1.0 + 3_000_000, r1.1));
    let _ = std::fs::remove_dir_all(&dir);
}
