//! Fab files of a board with connections still to route are made, and say which nets are open.

use serde_json::json;

#[test]
fn fab_exports_say_which_nets_are_open_and_still_make_the_files() {
    let mut s = coppercraft_engine::session();
    s.run_script(&serde_json::from_str(include_str!("../../../examples/led-board/design.json")).unwrap()).unwrap();
    let dir = std::env::temp_dir().join(format!("cc-open-nets-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let exports = [
        ("export.gerbers", json!({"dir": dir.join("g")})),
        ("export.nc_drill", json!({"dir": dir.join("d")})),
        ("export.ipc2581", json!({"path": dir.join("t.xml")})),
        ("outjob.run", json!({"dir": dir.join("job"), "export_anyway": true})),
    ];
    let said = |r: &serde_json::Value| r["warnings"].as_array().unwrap().iter().filter_map(|w| w.as_str()).filter(|w| w.contains("not fully connected")).map(str::to_string).collect::<Vec<_>>();
    for (cmd, args) in &exports {
        assert!(said(&s.run(cmd, args.clone()).unwrap()).is_empty(), "{cmd}: a routed board");
    }
    std::fs::remove_dir_all(&dir).unwrap();

    let b = &mut s.project.boards[0];
    b.items.retain(|i| !matches!(i.kind, coppercraft_model::pcb::Kind::Track { .. }));
    let mut open: Vec<_> = coppercraft_drc::ratsnest(b).iter().map(|r| r.net).collect();
    open.dedup();
    assert!(!open.is_empty());
    let name = b.net_name(open[0]).unwrap().to_string();
    for (cmd, args) in &exports {
        let w = said(&s.run(cmd, args.clone()).unwrap());
        assert_eq!(w.len(), 1, "{cmd}: {w:?}");
        assert!(w[0].starts_with(&format!("{} net(s)", open.len())) && w[0].contains(&name) && w[0].contains("pcb.drc"), "{cmd}: {}", w[0]);
    }
    assert!(dir.join("g").read_dir().unwrap().count() > 5 && dir.join("t.xml").exists());
    std::fs::remove_dir_all(&dir).ok();
}
