//! With `Session::refill_pours` off, as in the app, no edit changes a fill: the commands that would
//! have refilled a pour name it in `stale_pours`, and only a repour brings it up to date. (Only an
//! internal plane follows its splits at once: the tests of commands/pour.rs.)

use coppercraft_engine::Session;
use coppercraft_model::Id;
use coppercraft_model::pcb::Kind;
use serde_json::{Value, json};

/// examples/usb-4layer up to its save: routed, poured and clean.
fn board() -> Session {
    let script: Value = serde_json::from_str(include_str!("../../../examples/usb-4layer/design.json")).unwrap();
    let steps = script.as_array().unwrap();
    let at = steps.iter().position(|c| c["command"] == "project.save").unwrap();
    let mut s = coppercraft_engine::session();
    s.run_script(&Value::Array(steps[..at].to_vec())).unwrap();
    s.run("pcb.pour.repour", json!({"board": 0})).unwrap();
    s
}

fn fills(s: &Session) -> Vec<(Id, String)> {
    s.project.boards[0].items.iter().filter_map(|i| match &i.kind {
        Kind::Pour(p) => Some((i.id, serde_json::to_string(&p.fill).unwrap())),
        _ => None,
    }).collect()
}

fn stale(s: &Session) -> Vec<u64> {
    coppercraft_pour::stale(&s.project.boards[0]).iter().map(|i| i.0).collect()
}

/// Two parts to route between, with another net's pour in the way.
fn crossed() -> Session {
    let mut s = super::route::session();
    s.run("pcb.pour.add", json!({"net": "B", "layer": "top", "points": [["8mm", "6mm"], ["22mm", "6mm"], ["22mm", "14mm"], ["8mm", "14mm"]], "settings": {"remove_islands": false}})).unwrap();
    s
}

#[test]
fn deleting_a_track_leaves_every_fill_and_repour_modified_catches_up() {
    let mut s = crossed();
    let id = s.run("pcb.route", json!({"from": "R1.1", "to": "R2.1"})).unwrap()["ids"][0].clone();
    s.refill_pours = false;
    let before = fills(&s);
    s.run("edit.delete", json!({"items": [{"in": "board", "board": 0, "id": id}]})).unwrap();
    assert!(fills(&s) == before);
    let old = stale(&s);
    assert!(!old.is_empty());
    let r = s.run("pcb.tools.polygon_pours.repour_modified", json!({"board": 0})).unwrap();
    assert!(old.iter().all(|i| r["repoured"].as_array().unwrap().contains(&json!(i))), "{r}");
    assert!(stale(&s).is_empty() && fills(&s) != before);
    s.undo();
    assert!(fills(&s) == before && !stale(&s).is_empty(), "undoing the repour brings the old fill back");
    s.undo();
    assert!(fills(&s) == before && stale(&s).is_empty(), "undoing the edit changes no fill");
}

#[test]
fn dragging_a_track_leaves_every_fill() {
    let mut s = crossed();
    let id = s.run("pcb.route", json!({"from": "R1.1", "to": "R2.1"})).unwrap()["ids"][0].as_u64().unwrap();
    let before = fills(&s);
    s.selection = vec![coppercraft_engine::Sel::Board { board: 0, id }];
    // On in scripts too: a drag refills nothing either way.
    s.run("pcb.drag", json!({"dx": 0, "dy": "0.5mm"})).unwrap();
    assert!(fills(&s) == before && !stale(&s).is_empty());
}

#[test]
fn no_command_that_adds_copper_changes_a_fill() {
    let clean = board();
    let b = &clean.project.boards[0];
    let pour = b.items.iter().find(|i| matches!(i.kind, Kind::Pour(_))).unwrap().id.0;
    let at = b.items.iter().find_map(|i| match &i.kind {
        Kind::Pour(p) if b.net_name(p.net?) == Some("GND") => Some(p.outline.iter().copied().collect::<coppercraft_model::geom::Rect>().centre()),
        _ => None,
    }).unwrap();
    for (id, params) in [
        ("pcb.place.via", json!({"board": 0, "at": [at.x, at.y], "diameter": "0.6mm", "hole": "0.3mm", "net": "SIG"})),
        ("pcb.route.unroute", json!({"board": 0, "net": "GND"})),
        ("pcb.teardrops", json!({"board": 0})),
        ("pcb.via_stitch", json!({"board": 0, "net": "GND", "grid": "3mm"})),
        ("pcb.via_shield", json!({"board": 0, "net": "GND", "nets": ["USB_D+", "USB_D-"], "pitch": "1.5mm"})),
        ("project.add_template", json!({"kind": "rules", "name": "PCBWay 2-layer", "board": 0})),
        ("pcb.pour.set", json!({"board": 0, "id": pour, "settings": {"clearance": "0.6mm"}})),
    ] {
        let mut s = clean.clone();
        s.refill_pours = false;
        let before = fills(&s);
        let r = s.run(id, params.clone()).unwrap();
        assert!(fills(&s) == before, "{id} changed a fill");
        if id != "pcb.route.unroute" {
            let said: Vec<u64> = serde_json::from_value(r["stale_pours"].clone()).unwrap_or_else(|e| panic!("{id}: {e} in {r}"));
            assert_eq!(said, stale(&s), "{id}");
            assert!(r["repoured"].as_array().is_none_or(|v| v.is_empty()), "{id}: {r}");
        }
        // The same copper as a script gets, whose pours follow.
        let mut script = clean.clone();
        let other = script.run(id, params).unwrap();
        for k in ["added", "ids", "dropped_by_drc", "blocked"] {
            assert_eq!(other[k], r[k], "{id} {k}");
        }
        if id != "pcb.route.unroute" {
            assert_eq!(other["stale_pours"], json!([]), "{id}: {other}");
            assert_eq!(stale(&script), Vec::<u64>::new(), "{id}");
        }
    }
}

#[test]
fn moving_or_deleting_a_track_a_via_or_a_part_refills_nothing() {
    let clean = board();
    let b = &clean.project.boards[0];
    let first = |is: fn(&Kind) -> bool| b.items.iter().find(|i| is(&i.kind)).unwrap().id.0;
    let edited = [("track", first(|k| matches!(k, Kind::Track { .. }))), ("via", first(|k| matches!(k, Kind::Via(_)))), ("part", b.components[0].id.0)];
    for (what, id) in edited {
        let items = json!([{"in": "board", "board": 0, "id": id}]);
        for (cmd, params) in [("edit.move", json!({"items": items, "dx": "0.5mm", "dy": "0.5mm"})), ("edit.delete", json!({"items": items}))] {
            let mut s = clean.clone();
            s.refill_pours = false;
            let (before, poured) = (fills(&s), coppercraft_pour::fills_poured());
            s.run(cmd, params).unwrap_or_else(|e| panic!("{cmd} {what}: {e}"));
            assert!(s.project != clean.project, "{cmd} {what} changed nothing");
            assert_eq!(coppercraft_pour::fills_poured(), poured, "{cmd} {what} filled a pour");
            assert!(fills(&s) == before, "{cmd} {what} changed a fill");
        }
    }
}

#[test]
fn routing_and_fan_out_leave_the_fills_to_the_user() {
    let mut s = super::stale_export::session();
    s.refill_pours = false;
    let before = fills(&s);
    let r = s.run("pcb.fanout", json!({"net": "SIG"})).unwrap();
    assert!(fills(&s) == before);
    assert_eq!((&r["repoured"], &r["stale_pours"]), (&json!([]), &json!(stale(&s))), "{r}");
    assert!(!stale(&s).is_empty());
    assert!(s.run("export.gerbers", json!({"dir": "/nowhere"})).unwrap_err().to_string().contains("out-of-date pour"));

    let mut s = crossed();
    s.refill_pours = false;
    let before = fills(&s);
    let r = s.run("pcb.route", json!({"from": "R1.1", "to": "R2.1"})).unwrap();
    assert!(fills(&s) == before);
    assert_eq!((&r["repoured"], &r["stale_pours"]), (&json!([]), &json!(stale(&s))), "{r}");
    assert!(!stale(&s).is_empty());
}

/// A board saved by 0.1.3 opens with its fills as good as they were, non-plated holes and all, and
/// one of those holes moved or added still puts them out of date.
#[test]
fn fills_saved_by_0_1_3_round_unplated_holes_are_current_until_a_hole_changes() {
    let saved = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/saved/usb-4layer-0.1.3.ccpcb");
    let mut s = coppercraft_engine::session();
    s.run("project.open", json!({"path": saved})).unwrap();
    s.refill_pours = false;
    let before = fills(&s);
    assert_eq!((before.len(), stale(&s)), (2, vec![]));
    // The pours are right, not only taken as right.
    let mut again = coppercraft_engine::session_with(s.project.clone());
    again.run("pcb.pour.repour", json!({"board": 0})).unwrap();
    assert!(fills(&again) == before && stale(&again).is_empty());

    let unplated = |s: &Session| s.project.boards[0].items.iter().position(|i| matches!(&i.kind, Kind::Pad(p) if p.hole.as_ref().is_some_and(|h| !h.plated))).unwrap();
    let mut moved = coppercraft_engine::session_with(s.project.clone());
    let i = unplated(&moved);
    if let Kind::Pad(p) = &mut moved.project.boards[0].items[i].kind {
        p.at.x += 500_000;
    }
    assert_eq!(stale(&moved).len(), 2);
    let mut added = coppercraft_engine::session_with(s.project.clone());
    let mut hole = added.project.boards[0].items[i].clone();
    hole.id = added.project.new_id();
    if let Kind::Pad(p) = &mut hole.kind {
        p.at.x += 5_000_000;
    }
    added.project.boards[0].items.push(hole);
    assert_eq!(stale(&added).len(), 2);
}
