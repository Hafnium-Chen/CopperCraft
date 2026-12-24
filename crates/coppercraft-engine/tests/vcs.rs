//! Revisions of the LED example: commit, move R1, and the diff says "R1 moved"; two branches
//! editing different parts merge cleanly in plain git.

use coppercraft_engine::Session;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;

fn led() -> Session {
    let script: Value = serde_json::from_str(include_str!("../../../examples/led-board/design.json")).unwrap();
    let mut s = coppercraft_engine::session();
    s.run_script(&script).unwrap();
    s
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("coppercraft-engine-vcs-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

fn nudge(s: &mut Session, designator: &str, dx_mm: i64) {
    let c = s.project.boards[0].components.iter().find(|c| c.designator == designator).unwrap();
    let (x, y) = (c.placement.at.x + dx_mm * 1_000_000, c.placement.at.y);
    s.run("pcb.component.place", json!({"board": 0, "designator": designator, "at": [x, y]})).unwrap();
}

fn x_of(s: &Session, designator: &str) -> i64 {
    s.project.boards[0].components.iter().find(|c| c.designator == designator).unwrap().placement.at.x
}

fn summaries(v: &Value) -> Vec<String> {
    v["changes"].as_array().unwrap().iter().map(|c| c["summary"].as_str().unwrap().to_string()).collect()
}

#[test]
fn commit_move_r1_and_the_diff_says_so() {
    let dir = scratch("led");
    let mut s = led();
    s.run("project.save", json!({"path": dir.join("LED Board.ccprj")})).unwrap();
    assert!(s.run("vcs.diff", json!({})).unwrap_err().to_string().contains("vcs.commit first"));
    let first = s.run("vcs.commit", json!({"message": "LED board"})).unwrap();
    assert!(first["files"].as_array().unwrap().len() >= 4);
    assert!(s.run("vcs.status", json!({})).unwrap()["files"].as_array().unwrap().is_empty());
    assert!(s.run("vcs.diff", json!({})).unwrap()["changes"].as_array().unwrap().is_empty());

    let x0 = x_of(&s, "R1");
    nudge(&mut s, "R1", 2);
    let d = s.run("vcs.diff", json!({})).unwrap();
    assert_eq!(summaries(&d), ["R1 moved 2.0 mm"], "unsaved edits are compared too");
    let c = &d["changes"][0];
    assert_eq!((c["change"].as_str(), c["object"].as_str()), (Some("changed"), Some("component")));
    assert_eq!(c["sel"]["in"], "board");
    let r1 = s.project.boards[0].components.iter().find(|c| c.designator == "R1").unwrap().id.0;
    assert_eq!(c["sel"]["id"], r1);

    s.run("vcs.commit", json!({"message": "Move R1"})).unwrap();
    let d = s.run("vcs.diff", json!({"from": "HEAD~1", "to": "HEAD"})).unwrap();
    assert_eq!(summaries(&d), ["R1 moved 2.0 mm"]);
    let log = s.run("vcs.log", json!({"limit": 5})).unwrap();
    let msgs: Vec<&str> = log["commits"].as_array().unwrap().iter().map(|c| c["message"].as_str().unwrap()).collect();
    assert_eq!(msgs, ["Move R1", "LED board"]);
    assert_eq!(log["commits"][0]["files"][0]["path"], "LED Board.ccpcb");
    s.run("vcs.tag", json!({"name": "v1"})).unwrap();

    nudge(&mut s, "R1", 5);
    s.run("project.save", json!({})).unwrap();
    assert_eq!(s.run("vcs.status", json!({})).unwrap()["files"][0]["status"], "modified");
    s.run("vcs.discard", json!({})).unwrap();
    assert_eq!(x_of(&s, "R1"), x0 + 2_000_000, "discard reopens the last revision");
    let d = s.run("vcs.diff", json!({"from": "v1"})).unwrap();
    assert!(summaries(&d).is_empty());

    let files = || std::fs::read_dir(&dir).unwrap().count();
    let before = files();
    s.run("vcs.open", json!({"rev": "HEAD~1"})).unwrap();
    assert_eq!((x_of(&s, "R1"), s.path.clone(), s.dirty, files()), (x0, None, true, before), "an old revision opens as a new project");
    let _ = std::fs::remove_dir_all(&dir);
}

fn git(dir: &Path, args: &[&str]) -> std::process::Output {
    Command::new("git").args(["-c", "user.name=t", "-c", "user.email=t@t"]).args(args).current_dir(dir).output().unwrap()
}

fn open(file: &Path) -> Session {
    let mut s = coppercraft_engine::session();
    s.run("project.open", json!({"path": file})).unwrap();
    s
}

/// The line format merges in plain git when branches touch different objects. Uses the git
/// program to prove other tools agree; skipped when it is not installed.
#[test]
fn branches_moving_different_parts_merge_in_plain_git() {
    if Command::new("git").arg("--version").output().is_err() {
        eprintln!("git not installed; skipped");
        return;
    }
    let dir = scratch("merge");
    let file = dir.join("LED Board.ccprj");
    let mut s = led();
    s.run("project.save", json!({"path": file})).unwrap();
    s.run("vcs.commit", json!({"message": "LED board"})).unwrap();
    let st = git(&dir, &["status", "--porcelain"]);
    assert!(st.status.success() && st.stdout.is_empty(), "git agrees nothing changed: {}", String::from_utf8_lossy(&st.stdout));
    let (c1, r1) = (x_of(&s, "C1"), x_of(&s, "R1"));
    let base = String::from_utf8(git(&dir, &["rev-parse", "--abbrev-ref", "HEAD"]).stdout).unwrap().trim().to_string();

    assert!(git(&dir, &["checkout", "-q", "-b", "move-c1"]).status.success());
    let mut a = open(&file);
    nudge(&mut a, "C1", 3);
    a.run("vcs.commit", json!({"message": "Move C1"})).unwrap();

    assert!(git(&dir, &["checkout", "-q", &base]).status.success());
    let mut b = open(&file);
    assert_eq!(x_of(&b, "C1"), c1);
    nudge(&mut b, "R1", -4);
    b.run("vcs.commit", json!({"message": "Move R1"})).unwrap();

    let m = git(&dir, &["merge", "--no-edit", "move-c1"]);
    assert!(m.status.success(), "merge: {}{}", String::from_utf8_lossy(&m.stdout), String::from_utf8_lossy(&m.stderr));
    let mut merged = open(&file);
    assert_eq!((x_of(&merged, "C1"), x_of(&merged, "R1")), (c1 + 3_000_000, r1 - 4_000_000));
    let d = summaries(&merged.run("vcs.diff", json!({"from": "HEAD~2", "to": "HEAD"})).unwrap());
    assert!(d.iter().any(|s| s == "C1 moved 3.0 mm") && d.iter().any(|s| s == "R1 moved 4.0 mm"), "{d:?}");
    let _ = std::fs::remove_dir_all(&dir);
}


#[test]
fn net_renames_and_track_widths_read_plainly() {
    let dir = scratch("nets");
    let mut s = led();
    s.run("project.save", json!({"path": dir.join("LED Board.ccprj")})).unwrap();
    s.run("pcb.place.line", json!({"board": 0, "layer": 0, "points": [["10mm", "10mm"], ["20mm", "10mm"]], "width": "0.25mm", "net": "GND"})).unwrap();
    s.run("vcs.commit", json!({"message": "track"})).unwrap();
    let b = &mut s.project.boards[0];
    let gnd = b.nets.iter().position(|n| n.name == "GND").unwrap();
    b.nets[gnd].name = "0V".into();
    if let Some(coppercraft_model::pcb::Kind::Track { width, .. }) = b.items.last_mut().map(|i| &mut i.kind) {
        *width = 400_000;
    }
    let d = summaries(&s.run("vcs.diff", json!({})).unwrap());
    assert_eq!(d, ["net GND renamed to 0V", "GND track on Top Layer width 0.25 to 0.4 mm"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// What git would merge `path` with: "coppercraft" once the driver is set up for it.
fn merge_attr(dir: &Path, path: &str) -> String {
    let o = git(dir, &["check-attr", "merge", "--", path]);
    String::from_utf8_lossy(&o.stdout).trim().rsplit(": ").next().unwrap_or_default().to_string()
}

/// Issue 679.4: a project saved into a folder of a repository that already exists gets the
/// object merge too, not git's line merge, and the rest of the repository is left alone.
#[test]
fn a_project_saved_inside_an_existing_repository_gets_the_merge_driver() {
    if Command::new("git").arg("--version").output().is_err() {
        eprintln!("git not installed; skipped");
        return;
    }
    let dir = scratch("existing-repo");
    assert!(git(&dir, &["init", "-q"]).status.success());
    std::fs::write(dir.join("README.md"), "firmware and hardware\n").unwrap();
    assert!(git(&dir, &["add", "."]).status.success() && git(&dir, &["commit", "-q", "-m", "start"]).status.success());
    let file = dir.join("hw/LED Board.ccprj");
    let mut s = led();
    let saved = s.run("project.save", json!({"path": file})).unwrap();
    assert!(saved["new_repository"].is_null(), "no repository inside a repository: {saved}");
    assert!(!dir.join("hw/.git").exists());
    for doc in ["hw/LED Board.ccprj", "hw/LED Board.ccpcb", "hw/Main.ccsch"] {
        assert_eq!(merge_attr(&dir, doc), "coppercraft", "{doc}");
    }
    assert_eq!(merge_attr(&dir, "README.md"), "unspecified");
    let driver = String::from_utf8_lossy(&git(&dir, &["config", "merge.coppercraft.driver"]).stdout).to_string();
    assert!(driver.contains("merge-driver %O %A %B"), "{driver}");
    assert!(std::fs::read_to_string(dir.join("hw/.gitattributes")).unwrap().contains("*.ccpcb merge=coppercraft"), "committed with the project, so other clones know");
    assert!(!dir.join(".gitattributes").exists(), "only the project's folder");
    s.run("vcs.commit", json!({"message": "LED board"})).unwrap();

    // A clone made by an older version, or with plain git, has neither: the next save or
    // revision sets it up, without leaving a file for the pull to trip over.
    let clone = scratch("existing-clone");
    assert!(git(&clone, &["clone", "-q", &dir.to_string_lossy(), "."]).status.success());
    assert!(String::from_utf8_lossy(&git(&clone, &["config", "merge.coppercraft.driver"]).stdout).trim().is_empty());
    std::fs::remove_file(clone.join("hw/.gitattributes")).unwrap();
    assert!(git(&clone, &["commit", "-q", "-am", "as an older version left it"]).status.success());
    let mut c = open(&clone.join("hw/LED Board.ccprj"));
    nudge(&mut c, "R1", 1);
    c.run("project.save", json!({})).unwrap();
    assert_eq!(merge_attr(&clone, "hw/LED Board.ccpcb"), "coppercraft");
    assert!(String::from_utf8_lossy(&git(&clone, &["config", "merge.coppercraft.driver"]).stdout).contains("merge-driver"));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&clone);
}
