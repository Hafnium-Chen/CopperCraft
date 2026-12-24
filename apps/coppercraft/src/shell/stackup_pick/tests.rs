use super::*;
use coppercraft_engine::Session;

/// A 4-layer board with a pour on each inner layer and a 50 ohm profile.
fn board() -> Session {
    let mut s = coppercraft_engine::session();
    s.run("pcb.board.add", json!({"name": "Board"})).unwrap();
    s.run("pcb.stackup", json!({"board": 0, "layers": ["Top Layer", {"name": "GND", "kind": "plane"}, {"name": "PWR", "kind": "plane"}, "Bottom Layer"]})).unwrap();
    for (net, layer) in [("GND", 1), ("VCC", 2)] {
        s.run("pcb.pour.add", json!({"net": net, "layer": layer, "points": [[0, 0], ["10mm", 0], ["10mm", "10mm"]], "settings": {"remove_islands": false}})).unwrap();
    }
    s.run("pcb.impedance.profile", json!({"board": 0, "name": "50R", "target": 50})).unwrap();
    s
}

fn picker(fab: &str) -> Picker {
    let mut p = Picker { open: true, filter: Filter { fab: Some(fab.into()), ..Default::default() }, ..Default::default() };
    p.refresh();
    p
}

fn id(p: &Picker) -> &'static str {
    p.chosen.as_ref().map_or("", |c| c.stackup.id)
}

#[test]
fn filters_keep_the_choice_in_the_list() {
    let mut p = picker(ANY);
    assert_eq!((p.rows.len(), id(&p)), (7, p.rows[0].id));
    p.choose(cat::find("everyday").unwrap());
    p.filter.layers = Some((4, 4));
    p.refresh();
    assert_eq!(id(&p), "portable-4l-1.6", "still listed, so still chosen");
    p.filter.layers = Some((8, 8));
    p.refresh();
    assert_eq!((p.rows.len(), id(&p)), (1, p.rows[0].id), "gone from the list: the first one instead");
    // The arrows stop at both ends.
    let mut p = picker("JLCPCB");
    p.step(-1);
    assert_eq!(id(&p), p.rows[0].id);
    p.step(1);
    assert_eq!(id(&p), p.rows[1].id);
    p.step(10_000);
    assert_eq!(id(&p), p.rows.last().unwrap().id);
}

#[test]
fn an_empty_list_says_who_does_have_one() {
    let mut p = picker("OSH Park");
    p.filter.layers = Some((10, usize::MAX));
    p.refresh();
    assert!(p.rows.is_empty() && p.chosen.is_none() && !p.can_apply());
    assert!(!p.elsewhere.is_empty() && p.elsewhere.iter().all(|(f, n)| *f != "OSH Park" && *n > 0));
    p.filter.search = "nothing has this name".into();
    p.refresh();
    assert!(p.elsewhere.is_empty());
}

/// "On this board" is what the command says it will do and then does.
#[test]
fn the_plan_shown_is_the_commands_own() {
    let mut s = board();
    let mut p = picker("JLCPCB");
    for name in ["jlcpcb-jlc06161h-2116", "jlcpcb-jlc04161h-3313"] {
        p.choose(cat::find(name).unwrap());
        p.plan_for(&s.project.boards[0], (s.edits, 0));
        let shown: Vec<String> = p.plan().unwrap().changes.iter().map(|c| c.1.clone()).collect();
        let v = s.run("pcb.stackup.preview", json!({"board": 0, "stackup": name})).unwrap();
        assert_eq!(json!(shown), v["changes"], "{name}");
        assert!(p.can_apply());
    }
    let stack = p.plan().unwrap().stack.clone();
    s.run("pcb.stackup.apply", json!({"board": 0, "stackup": id(&p)})).unwrap();
    assert_eq!(s.project.boards[0].stack, stack, "the drawing showed the stack the board got");
    // The board changed, so the plan is made again.
    p.plan_for(&s.project.boards[0], (s.edits, 0));
    assert!(p.plan().unwrap().changes[1].1.ends_with("50R stays 0.186 mm."), "{:?}", p.plan().unwrap().changes);
}

#[test]
fn what_is_in_the_way_is_counted_once_and_stops_it() {
    let s = board();
    let mut p = picker(ANY);
    p.choose(p.rows[0]);
    p.plan_for(&s.project.boards[0], (s.edits, 0));
    let (ids, what) = in_the_way(p.plan().unwrap());
    assert_eq!((ids.len(), what.as_str(), p.can_apply()), (2, "2 polygons", false));
}

/// Opening the window and typing in its search stay well inside a frame.
#[test]
#[ignore = "prints times: run it with --ignored --nocapture"]
fn speed() {
    let s = board();
    let time = |what: &str, f: &mut dyn FnMut()| {
        let t = std::time::Instant::now();
        f();
        println!("{what}: {:.2} ms", t.elapsed().as_secs_f64() * 1e3);
    };
    time("read the stackups", &mut || assert!(!cat::catalogue().fabs.is_empty()));
    let mut p = Picker::default();
    time("open on every fab", &mut || p = Picker { open: true, ..Default::default() });
    time("list all", &mut || p.refresh());
    time("plan", &mut || p.plan_for(&s.project.boards[0], (s.edits, 0)));
    for text in ["7", "76", "762", "7628"] {
        time(&format!("type {text}"), &mut || {
            p.filter.search = text.into();
            p.refresh();
            p.plan_for(&s.project.boards[0], (s.edits, 0));
            for s in p.rows.clone().into_iter().take(20) {
                p.width(s);
            }
        });
    }
}
