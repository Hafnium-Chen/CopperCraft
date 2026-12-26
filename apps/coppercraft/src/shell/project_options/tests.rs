use super::*;

fn draft(setup: &[(&str, Value)]) -> (egui::Context, Shell, Draft) {
    let ctx = egui::Context::default();
    let mut s = Shell::new(&ctx, None);
    for (command, params) in setup {
        s.session.run(command, params.clone()).unwrap();
    }
    let d = Draft::new(&s.session, &ctx);
    (ctx, s, d)
}

#[test]
fn ok_sends_only_what_is_different() {
    let (_, mut s, mut d) = draft(&[("sch.erc.set_level", json!({"kind": "single_pin_net", "level": "Error"}))]);
    assert!(d.commands().is_empty());
    let (single, short) = (kind("single_pin_net").unwrap(), kind("net_short").unwrap());
    d.set(single, single.level);
    d.set(short, Some(Level::Fatal));
    d.now.set_slots(0, UNCONNECTED, Level::NoReport);
    d.scope = "Flat".into();
    d.naming[0] = true;
    let commands = d.commands();
    let matrix = json!([{"a": SLOT_NAMES[0], "b": SLOT_NAMES[UNCONNECTED], "level": "No Report"}]);
    assert_eq!(commands[0], ("sch.erc.set_options", json!({"levels": {"single_pin_net": "Default", "net_short": "Fatal Error"}, "matrix": matrix})));
    assert_eq!(commands[1], ("sch.set_net_scope", json!({"scope": "Flat"})));
    assert_eq!(commands[2], ("sch.set_net_naming", json!({"sheet_numbers": true})));
    assert_eq!(d.summary(), "1 check and 1 square of the matrix changed from the defaults.");
    for (command, params) in commands {
        s.session.run(command, params).unwrap();
    }
    assert_eq!(ErcOptions::from_params(&s.session.project.params), d.now);
    assert!(Draft::new(&s.session, s.jobs.ctx()).commands().is_empty());
}

#[test]
fn chips_and_search_list_the_checks_they_name() {
    let (_, s, mut d) = draft(&[("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": [0, 0], "designator": "R1"}))]);
    d.counts = Some(count(s.session.clone()));
    assert_eq!(d.listed(Filter::All).count(), KINDS.len());
    // The two open pins are not reported, and are counted all the same.
    assert_eq!((d.found("unconnected_pin"), d.counts.as_ref().unwrap().pairs[&(slot(PinType::Passive), UNCONNECTED)]), (2, 2));
    assert!(d.listed(Filter::Found).any(|k| k.id == "unconnected_pin"));
    assert_eq!(d.listed(Filter::Changed).count(), 0);
    d.set(kind("net_short").unwrap(), Some(Level::NoReport));
    assert_eq!(d.listed(Filter::Changed).map(|k| k.id).collect::<Vec<_>>(), ["net_short"]);
    d.search = " SHORT".into();
    assert!(d.listed(Filter::All).count() < KINDS.len());
}

#[test]
fn an_allowed_pair_of_pins_is_not_a_conflict_found() {
    let part = |name: &str, x: i64| ("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": [x, 0], "designator": name}));
    let (_, s, mut d) = draft(&[part("R1", 0), part("R2", 50_800_000), ("sch.connect", json!({"from": "R1.2", "to": "R2.1"}))]);
    d.counts = Some(count(s.session.clone()));
    let passive = slot(PinType::Passive);
    assert_eq!(d.counts.as_ref().unwrap().pairs[&(passive, passive)], 1);
    assert_eq!((d.found("pin_conflict"), d.found("unconnected_pin")), (0, 2));
    assert!(!d.listed(Filter::Found).any(|k| k.id == "pin_conflict"));
    // It is one as soon as the square, or the check itself, says so.
    d.now.set_slots(passive, passive, Level::Warning);
    assert_eq!(d.found("pin_conflict"), 1);
    d.now.set_slots(passive, passive, Level::NoReport);
    d.set(kind("pin_conflict").unwrap(), Some(Level::Error));
    assert_eq!(d.found("pin_conflict"), 1);
}

#[test]
fn a_finding_opens_the_square_or_the_check_that_decides() {
    let (.., mut d) = draft(&[]);
    let pair = (slot(PinType::Input), UNCONNECTED);
    d.show(&Show { kind: "unconnected_pin".into(), types: Some(pair) });
    assert_eq!((d.tab, d.cell), (Tab::Matrix, pair));
    d.set(kind("unconnected_pin").unwrap(), Some(Level::Error));
    d.show(&Show { kind: "unconnected_pin".into(), types: Some(pair) });
    assert_eq!((d.tab, d.listed(Filter::All).any(|k| k.id == "unconnected_pin")), (Tab::Errors, true));
}

#[test]
fn every_check_has_a_group_and_every_type_a_row() {
    assert!(KINDS.iter().all(|k| GROUPS.iter().any(|(g, _)| *g == k.group)));
    let mut slots = shown_slots();
    slots.sort_unstable();
    assert_eq!(slots, std::array::from_fn(|i| i));
    let input = slot(PinType::Input);
    let output = slot(PinType::Output);
    assert_eq!(pair_in_words(input, UNCONNECTED), "An input pin with nothing connected to it.");
    assert_eq!(pair_in_words(output, output), "Two output pins on one net.");
    assert_eq!(pair_in_words(input, output), "An input pin and an output pin on one net.");
    for a in 0..SLOTS {
        for b in 0..SLOTS {
            assert!(kind(fed_by(a, b)).is_some());
        }
    }
}

#[test]
fn each_tab_draws_and_changes_nothing_by_itself() {
    let (ctx, mut s, _) = draft(&[]);
    let edits = s.session.edits;
    s.project_options_open(None);
    for tab in [Tab::Errors, Tab::Matrix, Tab::Options] {
        s.project_options.as_mut().unwrap().tab = tab;
        for _ in 0..3 {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1400.0, 900.0))), ..Default::default() };
            ctx.run_ui(input, |ui| s.project_options_window(ui.ctx())).textures_delta.clear();
        }
    }
    assert!(s.project_options.as_ref().is_some_and(|d| d.commands().is_empty()));
    assert_eq!(s.session.edits, edits);
}
