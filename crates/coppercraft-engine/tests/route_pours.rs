//! A new route in place of an old one, on nets with pours: an out-of-date fill is not copper to
//! count on, and the pours the old way ran through are named or refilled too.

use super::route::{p, part, session, track};
use coppercraft_engine::Session;
use coppercraft_model::pcb::Kind;
use serde_json::{Value, json};

/// A pour on the top layer that joins its pads directly.
fn pour(s: &mut Session, net: &str, at: &[[f64; 2]]) -> Value {
    pour_as(s, net, at, "direct")
}

fn pour_as(s: &mut Session, net: &str, at: &[[f64; 2]], connect: &str) -> Value {
    let points: Vec<_> = at.iter().map(|c| c.map(|v| format!("{v}mm"))).collect();
    s.run("pcb.pour.add", json!({"net": net, "layer": "top", "points": points, "settings": {"connect": connect}})).unwrap()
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

/// An empty 30 x 20 mm board with square pads of `n` on net N and of `g` on net G.
fn two_nets(n: &[[f64; 2]], g: &[[f64; 2]]) -> Session {
    let mut s = session();
    s.project.boards[0].components.clear();
    s.project.boards[0].nets = ["N", "G", "X"].map(|n| coppercraft_model::pcb::Net { name: n.into() }).to_vec();
    for (net, at) in n.iter().map(|p| ("N", p)).chain(g.iter().map(|p| ("G", p))) {
        s.run("pcb.place.pad", json!({"at": at.map(|v| format!("{v}mm")), "layer": 0, "name": "1", "net": net, "size": ["0.6mm", "0.6mm"]})).unwrap();
    }
    s
}

fn corners(a: [f64; 2], z: [f64; 2]) -> [[f64; 2]; 4] {
    [a, [z[0], a[1]], z, [a[0], z[1]]]
}

/// Into how many pieces of copper the pads of net N fall once every pour is filled again.
fn pieces(s: &Session) -> usize {
    let mut b = s.project.boards[0].clone();
    coppercraft_pour::repour_all(&mut b).unwrap();
    coppercraft_drc::world::World::new(&b).pad_pieces(coppercraft_model::pcb::NetId(0), &Default::default())
}

fn way(s: &mut Session, by: &[&str]) -> Value {
    let points: Vec<_> = by.chunks(2).map(|c| json!(c)).collect();
    s.run("pcb.route.interactive", json!({"from": ["5mm", "10mm"], "layer": 0, "width": "0.25mm", "to_points": points})).unwrap()
}

/// The old track keeps a lane of net N open through a pour of net G, and U hangs on the copper in it.
fn in_a_lane(connect: &str) -> (Session, u64) {
    let mut s = two_nets(&[[5.0, 10.0], [25.0, 10.0], [15.0, 10.525]], &[[15.0, 8.0], [12.5, 12.2]]);
    let old = track(&mut s, 0, &[p(5.0, 10.0), p(25.0, 10.0)])[0];
    for (net, at) in [("N", corners([4.0, 8.0], [26.0, 12.0])), ("G", corners([11.0, 7.0], [19.0, 13.0]))] {
        pour_as(&mut s, net, &at, connect);
    }
    s.run("pcb.pour.repour", json!({"board": 0})).unwrap();
    assert!(coppercraft_pour::stale(&s.project.boards[0]).is_empty());
    (s, old)
}

#[test]
fn a_track_that_holds_another_nets_pour_off_stays() {
    for connect in ["direct", "relief"] {
        for refill in [true, false] {
            let (mut s, old) = in_a_lane(connect);
            s.refill_pours = refill;
            let was = pieces(&s);
            let r = way(&mut s, &["5mm", "17mm", "25mm", "17mm", "25mm", "10mm"]);
            assert_eq!(pieces(&s), was, "{connect}, refill {refill}: {r}");
            assert_eq!((&r["replaced"], &r["kept_nets"]), (&json!([]), &json!(["N"])), "{connect}, refill {refill}: {r}");
            assert!(has(&s, old));
        }
    }
}

/// The pour of net N was filled last, so it is up to date; that of net G over it is not, and takes
/// the neck of N when it is filled.
#[test]
fn a_pour_next_to_an_out_of_date_one_does_not_count() {
    for refill in [true, false] {
        let mut s = two_nets(&[[5.0, 10.0], [25.0, 10.0], [15.0, 9.0], [15.0, 5.0]], &[[11.5, 7.0], [18.5, 7.0]]);
        let old = track(&mut s, 0, &[p(5.0, 10.0), p(25.0, 10.0)])[0];
        track(&mut s, 0, &[p(25.0, 10.0), p(25.0, 5.0), p(15.0, 5.0)]);
        let own = pour(&mut s, "N", &corners([12.0, 4.0], [18.0, 11.0]))["id"].clone();
        pour(&mut s, "G", &corners([11.0, 6.5], [19.0, 7.5]));
        let x = track(&mut s, 2, &[p(15.0, 5.8), p(15.0, 8.2)])[0];
        if let Some(i) = s.project.boards[0].items.iter().position(|i| i.id.0 == x) {
            let mut item = coppercraft_model::pcb::Item::clone(&s.project.boards[0].items[i]);
            if let Kind::Track { width, .. } = &mut item.kind {
                *width = 600_000;
            }
            s.project.boards[0].items[i] = item.into();
        }
        s.run("pcb.pour.repour", json!({"board": 0})).unwrap();
        s.project.boards[0].items.retain(|i| i.id.0 != x);
        s.run("pcb.pour.repour", json!({"board": 0, "ids": [own]})).unwrap();
        s.refill_pours = refill;
        let was = pieces(&s);
        let r = way(&mut s, &["5mm", "14mm", "25mm", "14mm", "25mm", "10mm"]);
        assert_eq!(pieces(&s), was, "refill {refill}: {r}");
        assert_eq!((&r["replaced"], &r["kept_nets"]), (&json!([]), &json!(["N"])), "refill {refill}: {r}");
        assert!(has(&s, old));
    }
}

/// The route cuts through one pour only; filling that one again puts the pour beside it out of date.
#[test]
fn a_pour_the_refill_puts_out_of_date_is_named() {
    let mut s = session();
    let add = |s: &mut Session, x: [&str; 2]| {
        let points = [[x[0], "12mm"], [x[1], "12mm"], [x[1], "16mm"], [x[0], "16mm"]];
        s.run("pcb.pour.add", json!({"net": "B", "layer": "top", "points": points, "settings": {"remove_islands": false}})).unwrap()["id"].clone()
    };
    let ids = [add(&mut s, ["18mm", "24mm"]), add(&mut s, ["8mm", "20mm"])];
    s.run("pcb.pour.repour", json!({"board": 0})).unwrap();
    s.refill_pours = true;
    let r = s.run("pcb.route", json!({"from": "R1.1", "to": "R2.1", "through": [["10mm", "14mm"], ["10mm", "8mm"]]})).unwrap();
    let stale: Vec<u64> = coppercraft_pour::stale(&s.project.boards[0]).iter().map(|i| i.0).collect();
    assert_eq!(stale.len(), 1, "the refill puts nothing out of date: {r}");
    assert_eq!(r["stale_pours"], json!(stale), "{r}");
    let done = r["repoured"].as_array().unwrap();
    assert_eq!((done.as_slice(), json!(stale[0])), (&ids[1..], ids[0].clone()), "{r}");
}
