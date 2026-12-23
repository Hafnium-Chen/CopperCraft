//! Autosave and crash recovery on the LED example.

use coppercraft_engine::autosave;
use serde_json::{Value, json};

#[test]
fn autosave_is_offered_back_after_a_crash() {
    let dir = std::env::temp_dir().join(format!("coppercraft-engine-recover-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("LED Board.ccprj");
    let script: Value = serde_json::from_str(include_str!("../../../examples/led-board/design.json")).unwrap();
    let mut s = coppercraft_engine::session();
    s.run_script(&script).unwrap();
    s.run("project.save", json!({"path": file})).unwrap();
    assert!(std::fs::read_to_string(dir.join(".gitignore")).unwrap().contains(".coppercraft/"));

    // Nothing to autosave while clean; the 20th change triggers one before the minute is up.
    let mut timer = autosave::Timer::default();
    timer.reset(&s);
    assert!(timer.tick(&s).is_none());
    std::thread::sleep(std::time::Duration::from_millis(20));
    for i in 0..20 {
        s.run("pcb.place.via", json!({"board": 0, "at": [i * 1_000_000, 0], "diameter": 600_000, "hole": 300_000})).unwrap();
        let wrote = timer.tick(&s);
        assert_eq!(wrote.is_some(), i == 19, "change {}", i + 1);
    }
    let edited = s.project.clone();
    assert!(dir.join(".coppercraft/autosave/LED Board/autosave.ccprj").exists());
    let repo = coppercraft_vcs::open(&dir).unwrap();
    assert_eq!(repo.root(), dir.canonicalize().unwrap(), "the save made its own repository");
    let seen = repo.status().unwrap();
    assert!(!seen.is_empty() && seen.iter().all(|f| !f.path.starts_with(".coppercraft")), "git does not see the autosave: {seen:?}");

    // "Crash": a new session opens the project and is told about the autosave.
    let mut again = coppercraft_engine::session();
    let opened = again.run("project.open", json!({"path": file})).unwrap();
    assert!(opened["recovery"]["autosave"].is_string(), "{opened}");
    again.run("project.recover", json!({})).unwrap();
    assert_eq!(again.project, edited);
    assert!(again.dirty && again.path.as_deref() == Some(file.as_path()));

    // Saving makes the files the truth again: nothing left to offer.
    again.run("project.save", json!({})).unwrap();
    assert!(again.run("project.open", json!({"path": file})).unwrap()["recovery"].is_null());
    assert!(again.run("project.recover", json!({})).unwrap_err().to_string().contains("no autosave"));

    // Discard throws it away.
    autosave::write(&s).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(10));
    assert!(autosave::pending(Some(&file)).is_some());
    again.run("project.recover", json!({"path": file, "discard": true})).unwrap();
    assert!(autosave::pending(Some(&file)).is_none());
    let _ = std::fs::remove_dir_all(&dir);
}
