use super::super::popout::fake;
use super::*;
use std::time::Instant;

fn found(here: Value, both: Value, can_keep: bool) -> Value {
    json!({"state": "changed", "files": ["L.PrjPcb", "sub/USB Hub.PcbDoc"], "theirs": ["U3 moved", "C12 added"], "here": here, "both": both, "can_keep": can_keep, "why": "no copy"})
}

#[test]
fn the_message_says_what_can_be_kept() {
    let w = words(&found(json!(["R5 moved"]), json!([]), true), false, true);
    assert_eq!(w.title, "USB Hub.PcbDoc and L.PrjPcb were changed in Altium");
    assert_eq!(w.text, "They were saved outside CopperCraft while you had it open. You also have changes here that are not saved.");
    assert_eq!(w.rows.clone().map(|r| r.1), ["U3 moved, C12 added", "R5 moved", "Nothing, so both sets of changes can be kept"]);
    // Nothing changed here: not saved yet is no change to lose.
    let w = words(&found(json!([]), json!([]), true), false, true);
    assert!(!w.mine && !w.text.contains("not saved") && w.rows[2].1 == "Nothing");
    let w = words(&found(json!(["R5 moved 1 mm, locked", "U1 moved"]), json!([]), true), false, true);
    assert_eq!(w.rows[1].1, "R5 moved 1 mm, locked; U1 moved");
    let w = words(&found(json!(["R5 moved"]), json!(["R5 was changed on both sides"]), false), true, false);
    assert!(w.mine && !w.can_keep && w.text.contains("after this design was imported"));
    assert_eq!(w.rows[2].1, "R5 was changed on both sides");
    // Without a copy of the originals nothing is said to be safe.
    let w = words(&found(Value::Null, json!([]), false), false, false);
    assert!(w.mine && !w.can_keep && w.rows[2].1.contains("no copy"), "{w:?}");
}

/// Save is only said to write over Altium's files when the export command does so.
#[test]
fn the_foot_goes_by_the_switch_for_saving_over_the_originals() {
    assert!(foot(true).contains("Save asks again") && !foot(true).contains("not available"));
    assert!(foot(false).contains("not available yet: your changes stay in the CopperCraft project.") && !foot(false).contains("Save asks"));
}

/// A project that does not know where its originals are asks for them: a wrong file is refused in
/// the same message, and what changed in the right ones is asked about as ever.
#[test]
fn originals_that_were_not_found_are_asked_for() {
    let root = std::env::temp_dir().join(format!("cc-altium-find-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let mut made = coppercraft_engine::session();
    for (dir, x) in [("altium", "10mm"), ("edited", "20mm")] {
        if dir == "altium" {
            made.run("project.new", json!({"name": "L"})).unwrap();
            made.run("pcb.board.add", json!({"name": "Board"})).unwrap();
            made.run("pcb.outline.rect", json!({"a": [0, 0], "b": ["60mm", "40mm"]})).unwrap();
        }
        made.run("pcb.place.via", json!({"board": 0, "at": [x, "30mm"], "diameter": "0.6mm", "hole": "0.3mm"})).unwrap();
        made.run("export.altium", json!({"dir": root.join(dir)})).unwrap();
    }
    let ctx = fake::context();
    let mut s = Shell::new(&ctx, None);
    s.session.altium_originals = Some(root.join("store"));
    s.engine("project.import_altium", json!({"path": root.join("altium/L.PrjPcb")})).unwrap();
    s.engine_now("project.save", json!({"path": root.join("cc/L.ccprj")})).unwrap();
    assert!(!s.altium_differs());
    std::fs::rename(root.join("cc"), root.join("new")).unwrap();
    std::fs::copy(root.join("edited/Board.PcbDoc"), root.join("altium/Board.PcbDoc")).unwrap();
    s.engine("project.open", json!({"path": root.join("new/L.ccprj")})).unwrap();
    assert!(s.altium_differs());

    let frame = |s: &mut Shell| fake::pass(&ctx, vec![], |ui| s.altium_window(ui.ctx())).0;
    let until = |s: &mut Shell, text: &str| {
        let start = Instant::now();
        while !frame(s).iter().any(|t| t.0.contains(text)) {
            assert!(start.elapsed() < Duration::from_secs(60), "waited too long for {text}: {:?}", s.altium.ask);
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    frame(&mut s);
    s.altium_ask();
    until(&mut s, "It is not known where the Altium original L.PrjPcb is");
    until(&mut s, "Find Originals...");
    s.altium_found_at(&root.join("none/L.PrjPcb"));
    until(&mut s, "is not the Altium original");
    until(&mut s, "Find Originals...");
    s.altium_found_at(&root.join("altium/L.PrjPcb"));
    until(&mut s, "Board.PcbDoc was changed in Altium");
    // The files are followed from now on, and the first look at them leaves the message.
    let start = Instant::now();
    while s.pn.marks.outside().is_empty() {
        assert!(start.elapsed() < Duration::from_secs(60), "waited too long for the mark");
        frame(&mut s);
        std::thread::sleep(Duration::from_millis(20));
    }
    until(&mut s, "Board.PcbDoc was changed in Altium");
    assert!(!s.session.dirty);
    let _ = std::fs::remove_dir_all(&root);
}

/// A change in Altium while the design is open is marked, asked about, and loaded with the changes
/// made here; closing the message leaves the mark.
#[test]
fn a_change_in_altium_is_marked_asked_about_and_loaded() {
    let root = std::env::temp_dir().join(format!("cc-altium-watch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let prj = root.join("altium/L.PrjPcb");
    let mut made = coppercraft_engine::session();
    let run = |s: &mut coppercraft_engine::Session, id: &str, v: Value| s.run(id, v).unwrap();
    run(&mut made, "project.new", json!({"name": "L"}));
    run(&mut made, "pcb.board.add", json!({"name": "Board"}));
    run(&mut made, "pcb.outline.rect", json!({"a": [0, 0], "b": ["60mm", "40mm"]}));
    let via = |s: &mut coppercraft_engine::Session, x: &str| drop(s.run("pcb.place.via", json!({"board": 0, "at": [x, "30mm"], "diameter": "0.6mm", "hole": "0.3mm"})).unwrap());
    via(&mut made, "10mm");
    run(&mut made, "export.altium", json!({"dir": root.join("altium")}));

    let ctx = fake::context();
    let mut s = Shell::new(&ctx, None);
    s.session.altium_originals = Some(root.join("store"));
    s.engine("project.import_altium", json!({"path": prj})).unwrap();
    let vias = |s: &Shell| s.session.project.boards[0].items.iter().filter(|i| matches!(i.kind, coppercraft_model::pcb::Kind::Via(_))).count();
    let frame = |s: &mut Shell, events| fake::pass(&ctx, events, |ui| s.altium_window(ui.ctx())).0;
    let until = |s: &mut Shell, what: &str, ok: &dyn Fn(&Shell) -> bool| {
        let start = Instant::now();
        while !ok(s) {
            assert!(start.elapsed() < Duration::from_secs(60), "waited too long: {what}. Changed {:?}, due {}, looking {}, messages {:?}", s.altium.changed, s.altium.due, s.altium.look.is_some(), s.messages.items.iter().map(|m| &m.text).collect::<Vec<_>>());
            frame(s, vec![]);
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    let press = |s: &mut Shell, text: &str| {
        frame(s, vec![]);
        let at = frame(s, vec![]).iter().find(|t| t.0 == text).unwrap_or_else(|| panic!("no {text}")).1.center();
        for events in fake::click(at) {
            let down = !events.iter().any(|e| matches!(e, egui::Event::PointerButton { pressed: false, .. })) && s.altium.ask.is_some();
            let seen = frame(s, events);
            assert!(!down || seen.iter().any(|t| t.0 == text), "the message went away under the mouse");
        }
    };
    // What the first look finds changed before the design was opened, and is only marked.
    until(&mut s, "the first look", &|s| s.altium.before);
    assert_eq!(std::fs::read_dir(root.join("store")).unwrap().count(), 1);
    assert!(s.pn.marks.outside().is_empty());
    via(&mut s.session, "20mm");

    let mut other = coppercraft_engine::session();
    run(&mut other, "project.import_altium", json!({"path": prj}));
    via(&mut other, "30mm");
    run(&mut other, "export.altium", json!({"dir": root.join("edited")}));
    std::fs::copy(root.join("edited/Board.PcbDoc"), root.join("altium/Board.PcbDoc")).unwrap();

    until(&mut s, "the message", &|s| s.altium.ask.is_some());
    assert_eq!(s.pn.marks.outside(), ["Board.PcbDoc"]);
    let text = frame(&mut s, vec![]);
    assert!(text.iter().any(|t| t.0 == "Board.PcbDoc was changed in Altium"), "{text:?}");
    let foot = foot(OVER_ORIGINALS).lines().last().unwrap();
    assert!(text.iter().any(|t| t.0.contains(foot)), "{text:?}");
    frame(&mut s, vec![egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }]);
    assert!(s.altium.ask.is_none() && !s.pn.marks.outside().is_empty() && vias(&s) == 2, "closed: nothing loaded, still marked");
    s.altium_ask();
    press(&mut s, "Load And Keep My Changes");
    until(&mut s, "the load", &|s| vias(s) == 3);
    until(&mut s, "the mark to go", &|s| s.pn.marks.outside().is_empty());
    let _ = std::fs::remove_dir_all(&root);
}
