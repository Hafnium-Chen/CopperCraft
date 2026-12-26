use super::super::popout::fake;
use super::*;

type Seen = Vec<(String, Rect)>;

fn frame(ctx: &egui::Context, s: &mut Shell, events: Vec<egui::Event>) -> Seen {
    fake::pass(ctx, events, |ui| s.whats_new_window(ui.ctx())).0
}

fn press(ctx: &egui::Context, s: &mut Shell, key: Key) {
    frame(ctx, s, vec![egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
}

fn click(ctx: &egui::Context, s: &mut Shell, text: &str) {
    frame(ctx, s, vec![]);
    let seen = frame(ctx, s, vec![]);
    let at = seen.iter().find(|t| t.0 == text).unwrap_or_else(|| panic!("no {text} in {seen:?}")).1.center();
    for events in fake::click(at) {
        frame(ctx, s, events);
    }
}

fn step(s: &Shell) -> Option<usize> {
    s.whats_new.open.map(|o| o.1)
}

fn release(version: &str) -> &'static Release {
    release_notes::all().iter().find(|r| r.version == version).unwrap()
}

#[test]
fn every_picture_exists_decodes_and_is_small() {
    let named: Vec<_> = release_notes::all().iter().flat_map(|r| &r.items).filter_map(|i| i.picture.as_ref()).collect();
    for (name, about) in &named {
        let png = PICTURES.iter().find(|p| p.0 == name).unwrap_or_else(|| panic!("{name} is not in PICTURES")).1;
        let pic = image::load_from_memory(png).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!((pic.width(), pic.height()), (2000, 800), "{name}");
        assert!(png.len() < 150 * 1024, "{name} is {} KB, aim under 150", png.len() / 1024);
        assert!(about.len() > 20, "{name} needs a description of what it shows");
    }
    for (name, _) in PICTURES {
        assert!(named.iter().any(|n| n.0 == name), "no entry shows {name}: take it out of the app");
    }
}

/// Next, Back, the arrow keys and Enter go through the steps; Esc, Skip, Done and the cross close it.
#[test]
fn the_steps_go_on_and_back_with_the_mouse_and_the_keys() {
    let (ctx, r) = (fake::context(), release("0.2.0"));
    let mut s = Shell::new(&ctx, None);
    s.whats_new.open = Some((r, 0));
    let last = steps(r) - 1;
    assert_eq!(last, 4);
    click(&ctx, &mut s, "Next");
    assert_eq!(step(&s), Some(1));
    click(&ctx, &mut s, "Back");
    press(&ctx, &mut s, Key::ArrowLeft);
    assert_eq!(step(&s), Some(0), "there is nothing before the first");
    press(&ctx, &mut s, Key::ArrowRight);
    press(&ctx, &mut s, Key::Enter);
    press(&ctx, &mut s, Key::ArrowRight);
    assert_eq!(step(&s), Some(3));
    click(&ctx, &mut s, "Next: 20 Things to Check");
    press(&ctx, &mut s, Key::ArrowRight);
    assert_eq!(step(&s), Some(last), "an arrow never closes it");
    press(&ctx, &mut s, Key::Enter);
    assert_eq!(step(&s), None);
    for (at, how) in [(0, "Skip"), (2, "\u{d7}"), (last, "Done")] {
        s.whats_new.open = Some((r, at));
        click(&ctx, &mut s, how);
        assert_eq!(step(&s), None, "{how}");
    }
    s.whats_new.open = Some((r, 1));
    frame(&ctx, &mut s, vec![]);
    press(&ctx, &mut s, Key::Escape);
    assert_eq!(step(&s), None);
}

/// The title starts as far under the picture's band as it does under the edge without one.
#[test]
fn the_title_is_clear_of_the_picture() {
    let ctx = fake::context();
    let item = release("0.2.0").headlines()[0];
    let picture = State::default().picture(&ctx, item);
    assert!(picture.is_some());
    let mut w = 0.0;
    let mut top = |p: Option<&TextureHandle>| {
        let seen = fake::pass(&ctx, vec![], |ui| {
            w = ui.available_width();
            headline(ui, item, p);
        });
        seen.0.iter().find(|t| t.0 == item.title).unwrap().1.top()
    };
    let moved = top(picture.as_ref()) - top(None);
    assert!((moved - w / SHAPE).abs() < 1.0, "{moved} for a band of {}", w / SHAPE);
}

/// Every check is in the last step in full, and in the list that is copied.
#[test]
fn the_last_step_has_every_check_in_full() {
    let (ctx, r) = (fake::context(), release("0.2.0"));
    let checks: Vec<&Item> = r.items.iter().filter(|i| i.check).collect();
    assert_eq!((checks.len(), r.features().count()), (20, 14));
    let seen = fake::pass(&ctx, vec![], |ui| to_check(ui, r)).0;
    for i in checks {
        assert!(seen.iter().any(|t| t.0 == i.title) && seen.iter().any(|t| t.0 == i.about), "{}", i.title);
        assert!(list(r).contains(&format!("- {}: {}\n", i.title, i.about)));
    }
}

/// A release without pictures is one page with everything on it.
#[test]
fn a_small_release_is_one_plain_page() {
    let (ctx, r) = (fake::context(), release("0.1.3"));
    let mut s = Shell::new(&ctx, None);
    assert_eq!(steps(r), 1);
    s.whats_new.open = Some((r, 0));
    frame(&ctx, &mut s, vec![]);
    let seen = frame(&ctx, &mut s, vec![]);
    let has = |text: &str| seen.iter().any(|t| t.0 == text);
    assert!(has("What's New") && has("1 thing to check before you order") && !has("Next") && !has("Skip"), "{seen:?}");
    click(&ctx, &mut s, "Close");
    assert_eq!(step(&s), None);
}

/// It opens once after an update, waits for a question, and never opens on a new install.
#[test]
fn it_opens_once_after_an_update_and_over_no_question() {
    let ctx = fake::context();
    let mut s = Shell::new(&ctx, None);
    s.whats_new_after_update();
    s.whats_new_due(None, "0.2.0");
    s.rec.started = true;
    frame(&ctx, &mut s, vec![]);
    assert!(step(&s).is_none(), "a new install, and a run nobody watches");
    assert_eq!(prefs::get().notes_seen, "0.2.0");

    s.whats_new_due(Some("0.1.3"), "0.2.0");
    s.session.dirty = true;
    s.guard(super::super::recovery::After::Close);
    frame(&ctx, &mut s, vec![]);
    assert!(step(&s).is_none(), "not over the question about unsaved changes");
    s.guard_cancel();
    s.rec.started = false;
    frame(&ctx, &mut s, vec![]);
    assert!(step(&s).is_none(), "not before unsaved work was looked for");
    s.rec.started = true;
    prefs::set_notes_seen("").unwrap();
    s.updates.cards.updated = Some("0.2.0".into());
    frame(&ctx, &mut s, vec![]);
    assert_eq!(step(&s), Some(0));
    assert!(s.updates.cards.updated.is_none(), "the card would say it again");
    assert_eq!(prefs::get().notes_seen, release_notes::for_version(&crate::version_label()).unwrap().0.version);
    s.whats_new.open = None;
    s.whats_new_due(Some("0.2.0"), "0.2.0");
    frame(&ctx, &mut s, vec![]);
    assert!(step(&s).is_none(), "once");
}

/// Skipped, the checks are still on Home, and the amber line opens them.
#[test]
fn home_keeps_what_there_is_to_check() {
    let ctx = fake::context();
    let mut s = Shell::new(&ctx, None);
    let draw = |events| {
        let mut act = None;
        let seen = fake::pass(&ctx, events, |ui| act = card(ui, release("0.2.0"))).0;
        (seen, act)
    };
    draw(vec![]);
    let at = draw(vec![]).0.iter().find(|t| t.0 == "20 things to check before you order").unwrap().1.center();
    let acts: Vec<Act> = fake::click(at).into_iter().filter_map(|e| draw(e).1).collect();
    assert!(matches!(acts[..], [Act::News { checks: true }]));
    s.whats_new_show(true);
    let (r, at) = s.whats_new.open.unwrap();
    assert_eq!(at + 1, steps(r));
    s.dispatch("help.release_notes");
    assert_eq!(step(&s), Some(0), "Help > Release Notes opens it from the start");
}

#[test]
fn titles_read_well_inside_a_sentence() {
    assert_eq!([inside("Better dragging"), inside("PDF export")], ["better dragging", "PDF export"]);
    assert_eq!([things(1), things(2)], ["1 thing to check", "2 things to check"]);
}
