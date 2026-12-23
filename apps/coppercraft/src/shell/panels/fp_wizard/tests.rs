use super::*;
use coppercraft_parts::ipc;
use egui::{Event, Pos2, Shape};
use serde_json::json;

/// One frame of the wizard, and where each text in it is.
fn frame(ctx: &egui::Context, s: &mut Shell, events: Vec<Event>) -> Vec<(String, Pos2)> {
    let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1500.0, 950.0))), focused: true, events, ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| s.fp_wizard(ui.ctx()));
    out.textures_delta.clear();
    out.shapes.iter().filter_map(|x| if let Shape::Text(t) = &x.shape { Some((t.galley.job.text.clone(), t.pos + t.galley.rect.center().to_vec2())) } else { None }).collect()
}

fn at(texts: &[(String, Pos2)], what: &str) -> Pos2 {
    texts.iter().find(|t| t.0 == what).unwrap_or_else(|| panic!("no {what:?} in {:?}", texts.iter().map(|t| &t.0).collect::<Vec<_>>())).1
}

fn click(ctx: &egui::Context, s: &mut Shell, pos: Pos2) -> Vec<(String, Pos2)> {
    frame(ctx, s, vec![Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        frame(ctx, s, vec![Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE }]);
    }
    frame(ctx, s, vec![])
}

fn shell(ctx: &egui::Context) -> Shell {
    let mut s = Shell::new(ctx, None);
    s.dispatch("app.new.library.pcb_library");
    s.dispatch("part.wizard");
    s
}

fn form(s: &Shell) -> &Form {
    s.pn.pe.wizard.as_ref().unwrap().form.as_ref().unwrap()
}

/// The mockup's QFN-16.
fn qfn16() -> Form {
    let mut f = Form::new("qfn").unwrap();
    for (k, v) in [("pins", "16"), ("pitch", "0.5"), ("body", "2.9, 3.1"), ("lead_w", "0.18, 0.30"), ("lead_len", "0.30, 0.50"), ("ep_w", "1.68"), ("ep_h", "1.68")] {
        f.set(k, v);
    }
    f
}

/// Every message shown, with its row.
fn wrong(f: &Form) -> Vec<(&'static str, String)> {
    let m = f.make();
    assert!(m.footprint.is_none() && f.params().is_none());
    m.wrong.into_iter().enumerate().filter_map(|(i, w)| Some((f.cells[i].key, w?))).collect()
}

#[test]
fn every_package_card_opens_its_numbers() {
    let ctx = egui::Context::default();
    let mut s = shell(&ctx);
    for card in fields::cards() {
        s.pn.pe.wizard = Some(Wizard::pick());
        for _ in 0..3 {
            frame(&ctx, &mut s, vec![]);
        }
        let texts = frame(&ctx, &mut s, vec![]);
        let texts = click(&ctx, &mut s, at(&texts, card.name));
        click(&ctx, &mut s, at(&texts, "Next"));
        let texts = frame(&ctx, &mut s, vec![]);
        at(&texts, &format!("{} footprint", card.name));
        assert_eq!(form(&s).kind, card.kinds[0]);
        for c in form(&s).cells.iter().filter(|c| !c.row.folded) {
            assert!(texts.iter().any(|t| t.0 == c.name()) || form(&s).kind == "usbc", "{}: no row {}", card.name, c.name());
        }
        assert!(form(&s).make().footprint.is_some(), "{}", card.name);
    }
    // Nothing the generators make is out of reach.
    let mut kinds: Vec<&str> = fields::cards().flat_map(|c| c.kinds.iter().copied()).collect();
    kinds.sort_unstable();
    let mut all: Vec<&str> = ipc::KINDS.iter().map(|k| k.0).collect();
    all.sort_unstable();
    assert_eq!(kinds, all);
}

/// Opening a package and changing nothing makes the generator's own example, and every number
/// the generator reads has a box.
#[test]
fn an_untouched_form_is_the_generators_example() {
    for (kind, _, example) in ipc::KINDS {
        let f = Form::new(kind).unwrap();
        let ours = f.make().footprint.unwrap().0;
        let theirs = ipc::generate(kind, &serde_json::from_str(example).unwrap()).unwrap().0;
        assert_eq!(ours.items, theirs.items, "{kind}");
        for key in ipc::fields(kind) {
            let has = f.cells.iter().any(|c| c.key == *key || c.row.ways.iter().any(|w| w.0 == *key) || (*key == "ep" && c.key == "ep_w"));
            assert!(has || (*kind, *key) == ("usbc", "pins"), "{kind} has no box for {key}");
        }
        assert!(f.cells.iter().all(|c| c.row.folded || !c.min.is_empty()), "{kind} opens with an empty box");
    }
}

#[test]
fn the_mockups_qfn_makes_the_generators_pads() {
    let f = qfn16();
    let theirs = ipc::generate("qfn", &json!({"pins": 16, "pitch": 0.5, "body": [2.9, 3.1], "lead_w": [0.18, 0.3], "lead_len": [0.3, 0.5], "ep": [1.68, 1.68]})).unwrap().0;
    let ours = f.make().footprint.unwrap().0;
    assert_eq!(ours, theirs);
    assert_eq!(f.title(), "QFN-16");
    assert_eq!(fields::pads_in_words(&ours, Some("17")), "16 pads of 0.825 × 0.26 mm, and exposed pad 17");
}

/// Numbers and pad size go through `part.footprint.generate` into the open footprint, which
/// stays unverified.
#[test]
fn min_max_and_pad_size_reach_the_generator() {
    let ctx = egui::Context::default();
    let mut s = shell(&ctx);
    s.pn.pe.wizard.as_mut().unwrap().open(Some(qfn16()));
    for _ in 0..3 {
        frame(&ctx, &mut s, vec![]);
    }
    let texts = frame(&ctx, &mut s, vec![]);
    let texts = click(&ctx, &mut s, at(&texts, "Larger"));
    click(&ctx, &mut s, at(&texts, "Create footprint"));
    assert!(s.pn.pe.wizard.is_none(), "the wizard closes");
    let part = s.pe_active().unwrap().0;
    let source = part.footprint_source.clone().unwrap();
    assert_eq!((&source["density"], &source["dims"]["lead_w"], &source["dims"]["lead_len"]), (&json!("A"), &json!([0.18, 0.3]), &json!([0.3, 0.5])));
    let theirs = ipc::generate_at("qfn", &qfn16().dims(), Density::Most).unwrap().0;
    let pads = |f: &pcb::Footprint| f.items.iter().filter_map(|i| if let pcb::Kind::Pad(p) = &i.kind { Some(p.clone()) } else { None }).collect::<Vec<_>>();
    assert_eq!(pads(&part.footprint), pads(&theirs));
    assert!(part.verified.is_none());
}

#[test]
fn a_bad_or_missing_number_is_refused_beside_its_box() {
    for (key, text, says) in [
        ("lead_w", "", "Type the pin width from your datasheet."),
        ("lead_w", "0.2, ", "Fill in both boxes. If the datasheet gives one number, type it twice."),
        ("lead_w", "abc", "\"abc\" is not a number. Type it in mm, such as 0.25."),
        ("lead_w", "0.3, 0.2", "Min is larger than max. Swap them."),
        ("lead_len", "0", "The pin length must be more than 0."),
        ("pitch", "", "Type the pin spacing from your datasheet."),
        ("pitch", "0.1", "Pins under 0.3 mm apart cannot be made here. Check the number."),
        ("pins", "17", "QFN pins come in fours, 8 or more."),
        ("pins", "1.5", "\"1.5\" is not a whole number."),
        ("pins", "", "Type how many pins the part has."),
        ("paste", "10", "Paste covers 30 to 100 percent of the pad."),
        ("ep_h", "", "Type this too, or empty both if there is no exposed pad."),
    ] {
        let mut f = qfn16();
        f.set(key, text);
        assert_eq!(wrong(&f), [(key, says.to_string())], "{key} = {text:?}");
    }
    let mut f = qfn16();
    f.set("pins", "32");
    assert_eq!(wrong(&f)[0], ("body", "8 pins 0.5 mm apart need 3.5 mm on each side. Check the body size and the pins.".into()));
    // What only the generator can tell still lands on a row, with no key names in it.
    let mut f = qfn16();
    f.set("ep_w", "3.2");
    let w = wrong(&f);
    assert_eq!(w[0].0, "ep_w");
    assert!(w[0].1.contains("does not fit") && !w[0].1.contains('`'), "{w:?}");
    // The message is drawn, and Create footprint does nothing.
    let ctx = egui::Context::default();
    let mut s = shell(&ctx);
    let mut f = qfn16();
    f.set("lead_w", "0.3, 0.2");
    s.pn.pe.wizard.as_mut().unwrap().open(Some(f));
    for _ in 0..3 {
        frame(&ctx, &mut s, vec![]);
    }
    let texts = frame(&ctx, &mut s, vec![]);
    let (message, row, next) = (at(&texts, "Min is larger than max. Swap them."), at(&texts, "Pin width"), at(&texts, "Pin length"));
    assert!(row.y < message.y && message.y < next.y);
    click(&ctx, &mut s, at(&texts, "Create footprint"));
    assert!(s.pn.pe.wizard.is_some() && s.pe_active().unwrap().0.footprint_source.is_none());
}

/// Clicking a letter on the drawing puts the keyboard in its box; clicking a box lights its letter.
#[test]
fn the_drawing_and_the_boxes_point_at_each_other() {
    let ctx = egui::Context::default();
    let mut s = shell(&ctx);
    s.pn.pe.wizard.as_mut().unwrap().open(Some(qfn16()));
    for _ in 0..3 {
        frame(&ctx, &mut s, vec![]);
    }
    let texts = frame(&ctx, &mut s, vec![]);
    // The drawing's own "b" is left of the badge.
    let b = texts.iter().filter(|t| t.0 == "b").map(|t| t.1).min_by(|a, b| a.x.total_cmp(&b.x)).unwrap();
    click(&ctx, &mut s, b);
    assert_eq!(s.pn.pe.wizard.as_ref().unwrap().focus, Some("lead_w"));
    frame(&ctx, &mut s, vec![Event::Text("1".into())]);
    let typed = form(&s).cell("lead_w").unwrap();
    assert!(typed.min.contains('1') && typed.min.len() == 5 && typed.touched, "{}", typed.min);
    click(&ctx, &mut s, at(&texts, "0.50"));
    assert_eq!(s.pn.pe.wizard.as_ref().unwrap().focus, Some("lead_len"));
}

#[test]
fn search_takes_datasheet_names_and_plain_words() {
    let found = |text: &str| fields::cards().find(|c| fields::matches(c, text)).map(|c| c.name);
    for (text, card) in [("VQFN-16", "QFN"), ("qfn16", "QFN"), ("LQFP-48", "QFP"), ("SOT-23-5", "SOT-23"), ("0603", "Chip"), ("MSOP-8", "TSSOP, MSOP"), ("SOD-923", "SOD"), ("crystal", "Crystal"), ("type-c", "USB-C"), ("balls", "BGA"), ("resistor", "Chip")] {
        assert_eq!(found(text), Some(card), "{text}");
    }
    assert_eq!(found("zzz"), None);
    let mut w = Wizard { search: "VQFN-32(5x5)".into(), card: fields::card_of("qfn"), ..Wizard::pick() };
    w.next();
    let f = w.form.as_ref().unwrap();
    assert_eq!((f.title(), f.cell("body").unwrap().min.as_str()), ("QFN-32".into(), "5"));
    let mut w = Wizard { search: "MSOP-10".into(), card: fields::card_of("msop"), ..Wizard::pick() };
    w.next();
    assert_eq!(w.form.as_ref().unwrap().title(), "MSOP-10");
}

#[test]
fn a_looked_up_part_opens_its_package() {
    let hits = json!({"results": [{"mpn": "TPS1", "manufacturer": "TI", "package": "VQFN-16-EP(3x3)"}, {"mpn": "ODD", "manufacturer": "X", "package": "WEIRD"}]});
    let mut w = Wizard::pick();
    w.found("tps1", Ok(hits.clone()));
    assert_eq!((w.step, w.form.as_ref().unwrap().title()), (Step::Numbers, "QFN-16".into()));
    assert!(w.note.unwrap().contains("Check the numbers"));
    for (asked, answer, says) in [("ODD", Ok(hits.clone()), "WEIRD"), ("TPS", Ok(hits), "Close ones: TPS1"), ("Q", Ok(json!({"results": []})), "No part Q"), ("Q", Err("offline".into()), "offline")] {
        let mut w = Wizard::pick();
        w.found(asked, answer);
        assert!(w.step == Step::Package && w.note.as_ref().unwrap().contains(says), "{:?}", w.note);
    }
}

/// Boxes nobody typed in follow the pins; typed ones stay.
#[test]
fn jedec_numbers_follow_the_pins_until_typed_over() {
    let mut f = Form::new("soic").unwrap();
    assert_eq!(f.cell("body_l").unwrap().min, "4.8");
    f.set("span", "5.9, 6.1");
    f.set("pins", "14");
    assert_eq!((f.cell("body_l").unwrap().min.as_str(), f.cell("span").unwrap().min.as_str()), ("8.55", "5.9"));
    assert!(f.source(f.make().footprint.as_ref().map(|m| &m.1)).unwrap().contains("JEDEC MS-012"));
}

#[test]
fn exposed_pad_axes_accept_independent_ranges_or_none() {
    let mut f = Form::new("dfn").unwrap();
    assert_eq!(f.dims()["ep"], json!([0.9, 1.6]));
    f.set("ep_w", "0.8, 1.0");
    f.set("ep_h", "1.4, 1.6");
    assert_eq!(f.dims()["ep"], json!([0.9, 1.5]));
    assert!(f.make().footprint.is_some(), "{:?}", f.make().wrong);
    f.set("ep_w", "");
    f.set("ep_h", "");
    assert!(f.dims().get("ep").is_none() && f.make().footprint.is_some());
}

/// Measuring a land drawing another way keeps the pads; two pads need no second row.
#[test]
fn a_land_drawing_can_be_measured_three_ways() {
    let mut f = Form::new("osccc").unwrap();
    let pads = f.make().footprint.unwrap().0;
    let i = f.cells.iter().position(|c| c.key == "gap_x").unwrap();
    for (key, text) in [("pitch_x", "2.2"), ("outer_x", "3.6"), ("gap_x", "0.8")] {
        f.measure(i, key);
        assert_eq!(f.cells[i].min, text);
        assert_eq!(f.make().footprint.unwrap().0, pads, "{key}");
    }
    f.set("pins", "2");
    assert!(f.make().footprint.is_some(), "{:?}", f.make().wrong);
    assert!(!f.shown(f.cell("gap_y").unwrap()));
}

fn inset(s: &mut Shell) -> &mut Inset {
    s.pn.pe.wizard.as_mut().unwrap().solid.as_mut().expect("in 3D")
}

/// Frames until the 3D view shows the numbers as they stand.
fn settle(ctx: &egui::Context, s: &mut Shell) -> std::sync::Arc<coppercraft_3d::Board3d> {
    for _ in 0..1000 {
        frame(ctx, s, vec![]);
        if let Some((scene, true)) = inset(s).on_screen() {
            return scene;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("no 3D view after 10 s");
}

/// The mockup's QFN-16 with 3D clicked, and where the texts are.
fn in_3d(ctx: &egui::Context) -> (Shell, Vec<(String, Pos2)>) {
    let mut s = shell(ctx);
    s.pn.pe.wizard.as_mut().unwrap().open(Some(qfn16()));
    for _ in 0..3 {
        frame(ctx, &mut s, vec![]);
    }
    let texts = frame(ctx, &mut s, vec![]);
    click(ctx, &mut s, at(&texts, "3D"));
    (s, texts)
}

/// A click on 3D builds the footprint in the background, and typed numbers follow while the
/// last picture stays. Nothing in the project or the open part changes.
#[test]
fn the_3d_view_follows_the_numbers() {
    let ctx = egui::Context::default();
    let (mut s, texts) = in_3d(&ctx);
    let (part, edits) = (s.pe_active().unwrap().0, s.session.edits);
    let first = settle(&ctx, &mut s);
    let before = inset(&mut s).camera().unwrap();

    s.pn.pe.wizard.as_mut().unwrap().set("body", "5.9, 6.1");
    frame(&ctx, &mut s, vec![]);
    let (still, current) = inset(&mut s).on_screen().unwrap();
    assert!(std::sync::Arc::ptr_eq(&still, &first) && !current, "the last picture stays while the next is built");
    let second = settle(&ctx, &mut s);
    assert!(!std::sync::Arc::ptr_eq(&first, &second));
    let after = inset(&mut s).camera().unwrap();
    assert!(after.distance > before.distance && after.yaw == before.yaw, "a larger part is seen from farther away");

    assert!(s.pe_active().unwrap().0.footprint == part.footprint && s.session.edits == edits);
    click(&ctx, &mut s, at(&texts, "2D"));
    assert!(s.pn.pe.wizard.as_ref().unwrap().solid.is_none());
}

#[test]
fn a_drag_turns_the_3d_view_and_the_wheel_zooms() {
    let ctx = egui::Context::default();
    let (mut s, texts) = in_3d(&ctx);
    settle(&ctx, &mut s);
    let start = inset(&mut s).camera().unwrap();
    let from = at(&texts, "3D") + vec2(-100.0, 150.0);
    let button = |pos, pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    frame(&ctx, &mut s, vec![Event::PointerMoved(from)]);
    frame(&ctx, &mut s, vec![button(from, true)]);
    for i in 1..4 {
        frame(&ctx, &mut s, vec![Event::PointerMoved(from + vec2(20.0 * i as f32, 0.0))]);
    }
    frame(&ctx, &mut s, vec![button(from + vec2(60.0, 0.0), false)]);
    let turned = inset(&mut s).camera().unwrap();
    assert!((turned.yaw - start.yaw).abs() > 1e-3);

    frame(&ctx, &mut s, vec![Event::MouseWheel { source: egui::MouseWheelSource::Wheel, unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, 80.0), phase: egui::TouchPhase::Move, modifiers: egui::Modifiers::NONE }]);
    for _ in 0..5 {
        frame(&ctx, &mut s, vec![]);
    }
    assert!(inset(&mut s).camera().unwrap().distance < turned.distance);
}

#[test]
fn a_3d_view_that_fails_says_so_and_can_be_tried_again() {
    let ctx = egui::Context::default();
    let (mut s, _) = in_3d(&ctx);
    settle(&ctx, &mut s);
    inset(&mut s).fail();
    let texts = frame(&ctx, &mut s, vec![]);
    at(&texts, "This computer could not make the 3D view.\nThe 2D view shows the same footprint.");
    let again = click(&ctx, &mut s, at(&texts, "Try again"));
    assert!(!again.iter().any(|t| t.0 == "Try again"));
}
