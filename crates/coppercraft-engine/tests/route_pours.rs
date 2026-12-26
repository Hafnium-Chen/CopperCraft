//! A new route in place of an old one, on nets with pours: an out-of-date fill is not copper to
//! count on, and the pours the old way ran through are named or refilled too.

use super::route::{p, part, session, track};
use coppercraft_engine::Session;
use coppercraft_model::pcb::Kind;
use serde_json::{Value, json};

/// A pour on the top layer that joins its pads directly.
fn pour(s: &mut Session, net: &str, at: &[[f64; 2]]) -> Value {
    let points: Vec<_> = at.iter().map(|c| c.map(|v| format!("{v}mm"))).collect();
    s.run("pcb.pour.add", json!({"net": net, "layer": "top", "points": points, "settings": {"connect": "direct"}})).unwrap()
}

/// How many connections of net A are missing once every pour is filled again.
fn unrouted(s: &Session) -> usize {
    let mut b = s.project.boards[0].clone();
    coppercraft_pour::repour_all(&mut b).unwrap();
    coppercraft_drc::check(&b).iter().filter(|v| v.kind == coppercraft_drc::Kind::Unrouted && v.message.contains('A')).count()
}

fn has(s: &Session, id: u64) -> bool {
    s.project.boards[0].items.iter().any(|i| i.id.0 == id)
}

/// U1 is on the old track by way of a pour, whose lower half leads to the rest of the net.
fn by_way_of_a_pour() -> (Session, u64) {
    let mut s = session();
    part(&mut s, "U1", p(15.0, 9.0), 0, 1.0, false);
    part(&mut s, "U2", p(15.0, 5.0), 0, 1.0, false);
    let old = track(&mut s, 0, &[p(5.0, 10.0), p(25.0, 10.0)])[0];
    track(&mut s, 0, &[p(25.0, 10.0), p(25.0, 5.0), p(15.0, 5.0)]);
    pour(&mut s, "A", &[[12.0, 4.0], [18.0, 4.0], [18.0, 11.0], [12.0, 11.0]]);
    (s, old)
}

fn over_the_top() -> Value {
    json!({"from": "R1.1", "to": "R2.1", "through": [["15mm", "14mm"]]})
}

#[test]
fn an_out_of_date_pour_is_no_connection_to_replace_a_track_for() {
    for refill in [true, false] {
        let (mut s, old) = by_way_of_a_pour();
        s.refill_pours = refill;
        // Cuts the pour in two; its fill does not follow.
        s.run("pcb.place.line", json!({"board": 0, "layer": 0, "points": [["11mm", "7mm"], ["19mm", "7mm"]], "width": "0.25mm", "net": "B"})).unwrap();
        assert!(!coppercraft_pour::stale(&s.project.boards[0]).is_empty());
        let r = s.run("pcb.route", over_the_top()).unwrap();
        assert_eq!((&r["replaced"], &r["kept_nets"]), (&json!([]), &json!(["A"])), "refill {refill}: {r}");
        assert!(has(&s, old));
        assert_eq!(unrouted(&s), 0, "refill {refill}");
    }
}

#[test]
fn an_up_to_date_pour_still_counts() {
    let (mut s, old) = by_way_of_a_pour();
    let r = s.run("pcb.route", over_the_top()).unwrap();
    assert_eq!((&r["replaced"], &r["kept_nets"]), (&json!([old]), &json!([])), "{r}");
    assert_eq!(unrouted(&s), 0);
}

#[test]
fn an_out_of_date_pour_away_from_the_old_way_holds_nothing_up() {
    let mut s = session();
    let old = track(&mut s, 0, &[p(5.0, 10.0), p(25.0, 10.0)])[0];
    pour(&mut s, "A", &[[12.0, 2.0], [18.0, 2.0], [18.0, 6.0], [12.0, 6.0]]);
    s.refill_pours = false;
    track(&mut s, 1, &[p(11.0, 4.0), p(19.0, 4.0)]);
    let r = s.run("pcb.route", over_the_top()).unwrap();
    assert_eq!((&r["replaced"], &r["kept_nets"]), (&json!([old]), &json!([])), "{r}");
}

/// The new route pushes a track of another net into the neck of the net's pour: the old track is
/// then all that U1's side has.
#[test]
fn the_copper_after_the_shove_is_what_counts() {
    for refill in [true, false] {
        let mut s = session();
        part(&mut s, "U1", p(20.0, 8.8), 0, 1.0, false);
        part(&mut s, "U3", p(13.0, 7.6), 1, 0.3, false);
        part(&mut s, "U4", p(17.0, 7.6), 1, 0.3, false);
        let old = track(&mut s, 0, &[p(5.0, 10.0), p(25.0, 10.0)])[0];
        track(&mut s, 1, &[p(13.0, 7.6), p(17.0, 7.6)]);
        pour(&mut s, "A", &[[6.0, 6.0], [12.0, 6.0], [12.0, 8.0], [22.0, 8.0], [22.0, 11.0], [18.0, 11.0], [18.0, 8.35], [12.0, 8.35], [12.0, 11.0], [6.0, 11.0]]);
        let fills = |s: &Session| s.project.boards[0].items.iter().find_map(|i| if let Kind::Pour(p) = &i.kind { Some(p.fill.len()) } else { None });
        assert_eq!(fills(&s), Some(1), "the neck is open");
        s.refill_pours = refill;
        let r = s.run("pcb.route", json!({"from": "R1.1", "to": "R2.1", "mode": "shove", "through": [["10mm", "7.2mm"], ["15mm", "7.55mm"], ["20mm", "7.2mm"], ["25mm", "7.2mm"]]})).unwrap();
        assert!(!r["moved"].as_array().unwrap().is_empty(), "nothing was pushed: {r}");
        assert_eq!((&r["replaced"], &r["kept_nets"]), (&json!([]), &json!(["A"])), "refill {refill}: {r}");
        assert!(has(&s, old));
        assert_eq!(unrouted(&s), 0, "refill {refill}");
    }
}

#[test]
fn a_pour_the_old_way_ran_through_is_refilled_or_named() {
    for refill in [true, false] {
        let mut s = session();
        let old = track(&mut s, 0, &[p(5.0, 10.0), p(5.0, 3.0), p(25.0, 3.0), p(25.0, 10.0)]);
        // Holds its fill as an island with no pad of its net on it.
        let points = [["10mm", "1.5mm"], ["20mm", "1.5mm"], ["20mm", "5mm"], ["10mm", "5mm"]];
        s.run("pcb.pour.add", json!({"net": "B", "layer": "top", "points": points, "settings": {"remove_islands": false}})).unwrap();
        // Out of date for a reason of its own, and nowhere near either way.
        s.run("pcb.pour.add", json!({"net": "B", "layer": "top", "points": [["12mm", "16mm"], ["18mm", "16mm"], ["18mm", "19mm"], ["12mm", "19mm"]], "settings": {"remove_islands": false}})).unwrap();
        track(&mut s, 1, &[p(13.0, 17.5), p(17.0, 17.5)]);
        let through = coppercraft_pour::pour_ids(&s.project.boards[0]).into_iter().min().unwrap();
        s.refill_pours = refill;
        let r = s.run("pcb.route", json!({"from": "R1.1", "to": "R2.1"})).unwrap();
        assert_eq!(r["replaced"], json!(old), "{r}");
        let (named, not) = if refill { ("repoured", "stale_pours") } else { ("stale_pours", "repoured") };
        assert_eq!((&r[named], &r[not]), (&json!([through.0]), &json!([])), "refill {refill}: {r}");
        assert_eq!(coppercraft_pour::stale(&s.project.boards[0]).contains(&through), !refill);
    }
}
