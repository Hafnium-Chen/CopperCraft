use crate::shell::{DocKind, docking, focus::tests::Rig, popout::fake, view3d::st};
use egui::{Event, Key, pos2};

type S = (serde_json::Value, Vec<String>, Vec<String>, Vec<(String, [i32; 2])>, usize);
fn state(r: &mut Rig) -> S {
    let (mut l, fronts, open) = r.s.panel_state();
    l.as_object_mut().map(|o| o.remove("revision"));
    let free = docking::uncovered().unwrap();
    let t: Vec<_> = fake::text(&r.shapes).into_iter().filter(|(_, b)| !free.contains(b.center())).map(|(t, b)| (t, [b.min.x as i32, b.min.y as i32])).collect();
    // The big shapes painted after the first text of a panel.
    let first = r.shapes.iter().position(|c| fake::text(std::slice::from_ref(c)).iter().any(|(t, _)| t == "View Configuration" || t == "Projects")).unwrap_or(9999);
    let over = r.shapes.iter().skip(first).filter(|c| c.shape.visual_bounding_rect().area() > 1000.0 * 800.0).count();
    (l, fronts, open, t, over)
}

#[test]
fn explore() {
    for case in ["plain", "tool", "tool-before", "float", "float-click", "options", "scroll", "fold", "click3d", "sheet-first", "in3d", "in3d-float", "select3d", "planning"] {
        let mut r = Rig::new(DocKind::Pcb);
        r.s.v3_reset();
        let steps: Vec<serde_json::Value> = serde_json::from_str(include_str!("../../../../../examples/led-board/design.json")).unwrap();
        for s in steps.iter().filter(|s| !s["command"].as_str().unwrap().starts_with("export.")) { r.s.session.run(s["command"].as_str().unwrap(), s["params"].clone()).unwrap(); }
        r.s.session.selection.clear();
        r.s.rebuild_docs();
        let k = if case == "sheet-first" { DocKind::Schematic } else { DocKind::Pcb };
        r.s.active = r.s.docs.iter().position(|d| d.kind == k).unwrap();
        for _ in 0..5 { r.frame(vec![]); }
        if case.starts_with("in3d") { r.press(Key::Num3); for _ in 0..20 { r.frame(vec![]); r.s.v3_poll(); std::thread::sleep(std::time::Duration::from_millis(5)); } }
        if case == "tool-before" { r.press(Key::P); r.press(Key::T); }
        r.s.dispatch("view.view_configuration");
        for _ in 0..3 { r.frame(vec![]); }
        if case == "tool" { r.press(Key::P); r.press(Key::T); }
        if case.contains("float") { r.s.docking.as_mut().unwrap().float_for_test("view.panel.view_configuration"); }
        if case == "options" || case == "scroll" { r.s.pn.show.tab = u8::from(case == "options"); }
        for _ in 0..3 { r.frame(vec![]); }
        if case == "scroll" {
            let right = docking::uncovered().unwrap().right();
            for _ in 0..4 { r.frame(vec![Event::PointerMoved(pos2(right + 150.0, 300.0)), Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, -60.0), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel, modifiers: egui::Modifiers::NONE }]); }
            for _ in 0..10 { r.frame(vec![]); }
        }
        if case == "fold" {
            let at = fake::text(&r.shapes).into_iter().find(|t| t.0.contains("Signal Layers") && t.1.min.x > 900.0 && t.1.min.y > 150.0);
            eprintln!("fold at {at:?}");
            if let Some(at) = at { r.click(at.1.center()); }
        }
        if case == "float-click" { r.click(r.empty_canvas()); }
        if case == "sheet-first" { r.s.active = r.s.docs.iter().position(|d| d.kind == DocKind::Pcb).unwrap(); for _ in 0..5 { r.frame(vec![]); } }
        if case == "planning" { r.press(Key::Num1); r.frame(vec![]); }
        let mut was = state(&mut r);
        eprintln!("== {case}: fronts {:?} open {:?} tool {} over {} texts {}", was.1, was.2, r.s.tool.name(), was.4, was.3.len());
        for key in [Key::Num3, Key::Num2, Key::Num3, Key::Num2] {
            r.press(key);
            for _ in 0..25 { r.frame(vec![]); r.s.v3_poll(); std::thread::sleep(std::time::Duration::from_millis(5)); }
            if case == "click3d" { r.click(r.empty_canvas()); }
            if case == "select3d" { let c = docking::uncovered().unwrap().center(); r.click(c); r.click(r.empty_canvas()); }
            let now = state(&mut r);
            eprintln!("  {} on {} tool {} sel {}: layout {} fronts {} open {} text {} over {}", key.name(), r.s.v3_on(), r.s.tool.name(), r.s.session.selection.len(), now.0 == was.0, now.1 == was.1, now.2 == was.2, now.3 == was.3, now.4);
            if now.1 != was.1 || now.2 != was.2 { eprintln!("   now {:?} {:?}", now.1, now.2); }
            if now.3 != was.3 { let d: Vec<_> = now.3.iter().filter(|x| !was.3.contains(x)).take(6).collect(); let g: Vec<_> = was.3.iter().filter(|x| !now.3.contains(x)).take(6).collect(); eprintln!("   new {d:?}\n   gone {g:?}"); }
            was = now;
        }
        st().on.clear();
    }
}
