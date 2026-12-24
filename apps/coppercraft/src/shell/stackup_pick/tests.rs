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
    assert!(p.plan().unwrap().changes[1].1.ends_with("50R stays 0.175 mm."), "{:?}", p.plan().unwrap().changes);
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

/// Every text the window paints, with where it is and its rows.
fn drawn(ctx: &egui::Context, p: &mut Picker, b: &pcb::Board) -> Vec<(String, egui::Rect, usize)> {
    fn walk(s: &egui::Shape, out: &mut Vec<(String, egui::Rect, usize)>) {
        match s {
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            egui::Shape::Text(t) => out.push((t.galley.text().into(), egui::Rect::from_min_size(t.pos, t.galley.size()), t.galley.rows.len())),
            _ => {}
        }
    }
    let mut out = vec![];
    // The first frame only measures the window.
    for _ in 0..2 {
        let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 1000.0))), ..Default::default() };
        let mut full = ctx.run_ui(input, |ui| {
            view::show(p, b, ui.ctx());
        });
        full.textures_delta.clear();
        out.clear();
        full.shapes.iter().for_each(|s| walk(&s.shape, &mut out));
    }
    out
}

/// The drawing shows the thickness and Dk of every stackup there is, however long they are, and
/// the filters stand on one line.
#[test]
fn everything_said_about_a_stackup_fits() {
    let s = board();
    let ctx = egui::Context::default();
    let mut bad = vec![];
    for x in offered(&Filter::default()) {
        let mut p = picker(x.fab.unwrap_or(ANY));
        p.choose(x);
        p.plan_for(&s.project.boards[0], (s.edits, 0));
        let texts = drawn(&ctx, &mut p, &s.project.boards[0]);
        // Copper says its weight; every dielectric with a label says its Dk.
        let dk = x.dielectrics().filter_map(|r| if let cat::Row::Dielectric { dk, .. } = r { Some(format!("Dk {dk:.2}")) } else { None });
        let few = x.copper() <= 8;
        if !texts.iter().any(|t| t.0.contains("oz (") && t.0.ends_with("mm)")) || few && dk.into_iter().any(|dk| !texts.iter().any(|t| t.0.contains(&dk))) {
            bad.push(x.id);
        }
        if x.copper() <= 6 {
            let gap = texts.iter().find(|t| t.0.starts_with("Pair gap")).unwrap();
            assert_eq!(gap.2, 1, "{}: {gap:?}", x.id);
        }
        let middle = |text: &str| texts.iter().find(|t| t.0 == text).unwrap_or_else(|| panic!("no {text}")).1.center().y;
        assert!((middle("Fab") - middle("Copper layers")).abs() < 1.0, "{} {}", middle("Fab"), middle("Copper layers"));
    }
    assert!(bad.is_empty(), "{} drawings without thicknesses: {bad:?}", bad.len());
}
