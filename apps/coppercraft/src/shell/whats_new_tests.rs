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
    s.whats_new.open.as_ref().map(|o| o.1)
}

fn release(version: &str) -> &'static Release {
    release_notes::all().iter().find(|r| r.version == version).unwrap()
}

/// The notes of `version` on a new install.
fn news(version: &str) -> News {
    News::new(release_notes::all(), release(version), None, version)
}

/// Our releases up to 0.2.0 and a made-up 0.2.1 with one check, and with a step of its own or not.
fn with_0_2_1(headline: bool) -> &'static [Release] {
    let step = if headline { "headline = \"H\"\npicture = \"dragging\"\npicture_text = \"P\"\n" } else { "" };
    let new = format!("[[release]]\nversion = \"0.2.1\"\ndate = \"\"\ntitle = \"Fixes\"\n[[release.item]]\ntitle = \"New\"\nabout = \"A\"\ntopic = \"Schematic\"\n{step}[[release.item]]\ntitle = \"Look at this\"\nabout = \"C\"\ntopic = \"{IMPORTED}\"\nkind = \"check\"\n");
    let mut all = release_notes::parse(&new).unwrap();
    all.extend(release_notes::parse(release_notes::TEXT).unwrap().into_iter().skip_while(|r| r.version != "0.2.0"));
    Box::leak(all.into_boxed_slice())
}

fn titles(news: &News) -> Vec<&'static str> {
    news.checks.iter().map(|i| i.title.as_str()).collect()
}

/// The checks of our own releases `versions`, in order.
fn checks_of(versions: &[&str]) -> Vec<&'static str> {
    versions.iter().flat_map(|v| &release(v).items).filter(|i| i.check).map(|i| i.title.as_str()).collect()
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
    let (ctx, r) = (fake::context(), news("0.2.0"));
    let mut s = Shell::new(&ctx, None);
    s.whats_new.open = Some((r.clone(), 0));
    let last = r.steps() - 1;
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
        s.whats_new.open = Some((r.clone(), at));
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
    let (ctx, r) = (fake::context(), news("0.2.0"));
    let checks: Vec<&Item> = r.release.items.iter().filter(|i| i.check).collect();
    assert_eq!((checks.len(), r.release.features().count()), (20, 14));
    let seen = fake::pass(&ctx, vec![], |ui| to_check(ui, &r)).0;
    for i in checks {
        assert!(seen.iter().any(|t| t.0 == i.title) && seen.iter().any(|t| t.0 == i.about), "{}", i.title);
        assert!(list(&r).contains(&format!("- {}: {}\n", i.title, i.about)));
    }
}

/// A release without pictures is one page with everything on it.
#[test]
fn a_small_release_is_one_plain_page() {
    let (ctx, r) = (fake::context(), news("0.1.3"));
    let mut s = Shell::new(&ctx, None);
    assert_eq!(r.steps(), 1);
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
    s.whats_new_due(release_notes::all(), None, "0.2.0");
    s.rec.started = true;
    frame(&ctx, &mut s, vec![]);
    assert!(step(&s).is_none(), "a new install, and a run nobody watches");
    assert_eq!(prefs::get().notes_seen, "0.2.0");

    s.whats_new_due(release_notes::all(), Some("0.1.3"), "0.2.0");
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
    s.whats_new_due(release_notes::all(), Some("0.2.0"), "0.2.0");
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
        let seen = fake::pass(&ctx, events, |ui| act = card(ui, &news("0.2.0"))).0;
        (seen, act)
    };
    draw(vec![]);
    let at = draw(vec![]).0.iter().find(|t| t.0 == "20 things to check before you order").unwrap().1.center();
    let acts: Vec<Act> = fake::click(at).into_iter().filter_map(|e| draw(e).1).collect();
    assert!(matches!(acts[..], [Act::News { checks: true }]));
    s.whats_new_show(true);
    let (r, at) = s.whats_new.open.clone().unwrap();
    assert_eq!(at + 1, r.steps());
    s.dispatch("help.release_notes");
    assert_eq!(step(&s), Some(0), "Help > Release Notes opens it from the start");
}

/// From 0.1.3 straight to 0.2.1 the last step has what to check of 0.2.0 too, whether 0.2.1 has
/// steps of its own or not, and it still has when the window was seen.
#[test]
fn a_skipped_release_keeps_its_checks() {
    for (headline, shown) in [(true, "0.2.1"), (false, "0.2.0")] {
        let (ctx, all) = (fake::context(), with_0_2_1(headline));
        let mut s = Shell::new(&ctx, None);
        prefs::set_notes_seen("").unwrap();
        s.whats_new_due(all, Some("0.1.3"), "0.2.1");
        s.rec.started = true;
        frame(&ctx, &mut s, vec![]);
        let (n, at) = s.whats_new.open.clone().unwrap();
        assert_eq!((n.release.version.as_str(), n.running, at), (shown, "0.2.1", 0));
        let want = [vec!["Look at this"], checks_of(&["0.2.0"])].concat();
        assert_eq!((titles(&n), want.len()), (want.clone(), 21));
        s.whats_new.open = Some((n.clone(), n.steps() - 1));
        frame(&ctx, &mut s, vec![]);
        let seen = frame(&ctx, &mut s, vec![]);
        assert!(want.iter().all(|w| seen.iter().any(|t| t.0 == *w)) && seen.iter().any(|t| t.0 == "21 things to check before you order"), "{seen:?}");
        assert!(list(&n).starts_with("CopperCraft 0.2.1: 21 things"));

        // The next start of 0.2.1: nothing opens, and Home still has them all.
        prefs::set_notes_seen("0.2.1").unwrap();
        s.whats_new_due(all, last_ran(&prefs::get(), Some("0.2.1"), true).as_deref(), "0.2.1");
        assert!(s.whats_new.due.is_none());
        let home = News::new(all, &all[0], prefs::get().notes_from.as_deref(), "0.2.1");
        assert_eq!(titles(&home), want);
        let seen = fake::pass(&ctx, vec![], |ui| _ = card(ui, &home)).0;
        assert!(seen.iter().any(|t| t.0 == "21 things to check before you order"), "{seen:?}");
    }
}

/// From 0.2.0 only the checks of 0.2.1 are new, also for someone who came to 0.2.0 from 0.1.3.
#[test]
fn checks_seen_before_are_not_new_again() {
    for headline in [true, false] {
        let (ctx, all) = (fake::context(), with_0_2_1(headline));
        let mut s = Shell::new(&ctx, None);
        prefs::set_notes_from("0.1.3").unwrap();
        prefs::set_notes_seen("0.2.0").unwrap();
        s.whats_new_due(all, last_ran(&prefs::get(), Some("0.2.0"), true).as_deref(), "0.2.1");
        assert_eq!(s.whats_new.due.as_ref().map(titles), headline.then(|| vec!["Look at this"]));
        assert_eq!(titles(&News::new(all, &all[0], prefs::get().notes_from.as_deref(), "0.2.1")), ["Look at this"], "Home and Help");
    }
}

/// Closed before the window could open, it opens at the next start, also when that is a newer version.
#[test]
fn a_window_that_never_opened_opens_at_the_next_start() {
    let (ctx, all) = (fake::context(), with_0_2_1(true));
    // Versions before 0.2.0 left nothing but recent projects.
    for (ran, from) in [(None, ""), (Some("0.1.3\n"), "0.1.3")] {
        let mut s = Shell::new(&ctx, None);
        let clean = prefs::Prefs::default();
        let last = last_ran(&clean, ran, true);
        assert_eq!(last.as_deref(), Some(from));
        s.whats_new_due(all, last.as_deref(), "0.2.0");
        assert!(s.whats_new.due.is_some() && prefs::get().notes_seen.is_empty(), "not shown yet");
        for version in ["0.2.0", "0.2.1"] {
            let mut s = Shell::new(&ctx, None);
            s.whats_new_due(all, last_ran(&prefs::get(), Some("0.2.0"), true).as_deref(), version);
            let due = s.whats_new.due.as_ref().unwrap();
            assert_eq!(due.release.version, version);
            assert!(checks_of(&["0.2.0"]).iter().all(|c| titles(due).contains(c)), "{version}");
        }
        prefs::set_notes_seen("").unwrap();
    }
    assert_eq!(last_ran(&prefs::Prefs::default(), None, false), None, "a new install");
}

/// Someone from 0.1.x who cleared the recent projects still has settings and gets the wrong-board
/// checks; on a new install nothing opens and there is no version before.
#[test]
fn old_settings_without_recent_projects_are_no_new_install() {
    let (ctx, all) = (fake::context(), with_0_2_1(true));
    let dir = std::env::temp_dir().join(format!("cc-used-before-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    // The new install first: the preferences of a test last as long as its thread.
    for file in [None, Some("prefs.json"), Some("layout.json")] {
        std::fs::create_dir_all(&dir).unwrap();
        if let Some(file) = file {
            std::fs::write(dir.join(file), "{}").unwrap();
        }
        let used = super::super::home::has_settings(Some(&dir));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(used, file.is_some(), "{file:?}");

        let mut s = Shell::new(&ctx, None);
        prefs::set_notes_seen("").unwrap();
        s.whats_new_due(all, last_ran(&prefs::Prefs::default(), None, used).as_deref(), "0.2.1");
        match &s.whats_new.due {
            Some(due) => assert!(used && checks_of(&["0.2.0", "0.1.3"]).iter().all(|c| titles(due).contains(c))),
            None => assert!(!used && !prefs::get().notes_seen.is_empty()),
        }
        assert_eq!(prefs::get().notes_from.is_some(), used, "{file:?}");
    }
    assert!(!super::super::home::has_settings(None));
}

/// Help > Release Notes and the amber line on Home open the checks since the version before.
#[test]
fn help_has_the_checks_since_the_version_before() {
    let ctx = fake::context();
    let mut s = Shell::new(&ctx, None);
    s.whats_new_show(true);
    let own = titles(&s.whats_new.open.clone().unwrap().0).len();
    prefs::set_notes_from("0.1.2").unwrap();
    s.dispatch("help.release_notes");
    let all = titles(&s.whats_new.open.clone().unwrap().0);
    assert!(all.len() > own && checks_of(&["0.2.0", "0.1.3"]).iter().all(|c| all.contains(c)) && !all.contains(&checks_of(&["0.1.2"])[0]), "{all:?}");
}

#[test]
fn titles_read_well_inside_a_sentence() {
    assert_eq!([inside("Better dragging"), inside("PDF export")], ["better dragging", "PDF export"]);
    assert_eq!([things(1), things(2)], ["1 thing to check", "2 things to check"]);
}
