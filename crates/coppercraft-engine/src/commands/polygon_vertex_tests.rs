use crate::Session;
use coppercraft_model::geom::{Coord, Point, mm, pt};
use coppercraft_model::{Id, pcb};
use serde_json::{Value, json};

/// A 60 by 40 mm board with a 20 by 10 mm GND pour from (10, 10), poured, and the pour's id.
fn board() -> (Session, u64) {
    let mut s = crate::session();
    s.run("pcb.board.add", json!({"name": "B"})).unwrap();
    s.run("pcb.outline.rect", json!({"board": 0, "a": [0, 0], "b": ["60mm", "40mm"]})).unwrap();
    s.run("pcb.place.via", json!({"board": 0, "at": ["12mm", "12mm"], "diameter": "0.6mm", "hole": "0.3mm", "net": "GND"})).unwrap();
    let id = s.run("pcb.pour.add", json!({"board": 0, "layer": 0, "net": "GND", "points": [["10mm", "10mm"], ["30mm", "10mm"], ["30mm", "20mm"], ["10mm", "20mm"]]})).unwrap()["id"].as_u64().unwrap();
    assert!(stale(&s).is_empty());
    s.undo.clear();
    (s, id)
}

fn stale(s: &Session) -> Vec<u64> {
    coppercraft_pour::stale(&s.project.boards[0]).iter().map(|i| i.0).collect()
}

fn ring(s: &Session, id: u64) -> Vec<Point> {
    match &s.project.boards[0].items.iter().find(|i| i.id == Id(id)).unwrap().kind {
        pcb::Kind::Pour(p) => p.outline.clone(),
        pcb::Kind::Region { polygon, .. } => polygon.outline.clone(),
        _ => panic!("not a polygon"),
    }
}

fn mms(points: &[(f64, f64)]) -> Vec<Point> {
    points.iter().map(|(x, y)| pt((x * 1e6) as Coord, (y * 1e6) as Coord)).collect()
}

fn run(s: &mut Session, v: Value) -> Result<Value, String> {
    s.run("pcb.polygon.vertex", v).map_err(|e| e.to_string())
}

fn add(s: &mut Session, points: &[(f64, f64)], extra: Value) -> u64 {
    let mut v = json!({"board": 0, "points": mms(points).iter().map(|p| [p.x, p.y]).collect::<Vec<_>>()});
    v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    s.run("pcb.place.region", v).unwrap()["id"].as_u64().unwrap()
}

#[test]
fn an_edge_slides_and_a_corner_moves_in_one_undo_each_and_nothing_is_repoured() {
    let (mut s, id) = board();
    let before = s.project.boards[0].clone();
    let fills = coppercraft_pour::fills_poured();
    assert_eq!(run(&mut s, json!({"board": 0, "id": id})).unwrap()["corners"].as_array().unwrap().len(), 4);
    let out = run(&mut s, json!({"board": 0, "id": id, "index": 1, "slide": "2.75mm"})).unwrap();
    assert_eq!(ring(&s, id), mms(&[(10.0, 10.0), (32.75, 10.0), (32.75, 20.0), (10.0, 20.0)]));
    assert_eq!((out["stale_pours"].clone(), stale(&s)), (json!([id]), vec![id]));
    assert_eq!(s.undo.len(), 1);
    run(&mut s, json!({"board": 0, "id": id, "at": ["10.2mm", "19.9mm"], "to": ["8mm", "25mm"]})).unwrap();
    assert_eq!(ring(&s, id), mms(&[(10.0, 10.0), (32.75, 10.0), (32.75, 20.0), (8.0, 25.0)]));
    assert_eq!(s.undo.len(), 2);
    assert_eq!(coppercraft_pour::fills_poured(), fills, "a drag never repours, in a script either");
    s.undo();
    s.undo();
    assert_eq!(s.project.boards[0].items, before.items);
    assert!(stale(&s).is_empty());
}

#[test]
fn a_pour_it_comes_to_touch_goes_out_of_date_too() {
    let (mut s, id) = board();
    let next = s.run("pcb.pour.add", json!({"board": 0, "layer": 0, "net": "VCC", "points": [["31mm", "10mm"], ["50mm", "10mm"], ["50mm", "20mm"], ["31mm", "20mm"]], "settings": {"remove_islands": false}})).unwrap()["id"].as_u64().unwrap();
    s.run("pcb.pour.reorder", json!({"board": 0, "ids": [next, id]})).unwrap();
    s.run("pcb.pour.repour", json!({"board": 0})).unwrap();
    assert!(stale(&s).is_empty());
    // The first pour grows into the second, which keeps clear of it.
    run(&mut s, json!({"board": 0, "id": next, "index": 3, "slide": "5mm"})).unwrap();
    let mut now = stale(&s);
    now.sort_unstable();
    assert_eq!(now, [id, next]);
    s.run("pcb.pour.repour", json!({"board": 0})).unwrap();
    assert!(stale(&s).is_empty());
    // Its far side is nowhere near the other one.
    run(&mut s, json!({"board": 0, "id": next, "index": 1, "slide": "2mm"})).unwrap();
    assert_eq!(stale(&s), [next]);
}

#[test]
fn an_edge_slides_until_it_runs_through_a_point() {
    let (mut s, id) = board();
    run(&mut s, json!({"id": id, "index": 1, "slide": ["32.5mm", "3mm"]})).unwrap();
    assert_eq!(ring(&s, id), mms(&[(10.0, 10.0), (32.5, 10.0), (32.5, 20.0), (10.0, 20.0)]));
    // A 45 degree edge lands on the point exactly, with no rounding from a length.
    let id = add(&mut s, &[(0.0, 0.0), (10.0, 0.0), (0.0, 10.0)], json!({}));
    run(&mut s, json!({"id": id, "index": 1, "slide": ["7mm", "5mm"]})).unwrap();
    assert_eq!(ring(&s, id), mms(&[(0.0, 0.0), (12.0, 0.0), (0.0, 12.0)]));
    let e = run(&mut s, json!({"id": id, "index": 1, "slide": true})).unwrap_err();
    assert!(e.contains("a length such as"), "{e}");
}

#[test]
fn neighbours_of_an_edge_keep_their_angle() {
    let (mut s, _) = board();
    // A trapezium: the sides lean, so the top gets longer as it comes down.
    let id = add(&mut s, &[(0.0, 0.0), (20.0, 0.0), (15.0, 10.0), (5.0, 10.0)], json!({}));
    run(&mut s, json!({"id": id, "index": 2, "slide": "-2mm"})).unwrap();
    assert_eq!(ring(&s, id), mms(&[(0.0, 0.0), (20.0, 0.0), (16.0, 8.0), (4.0, 8.0)]));
    // An L: the edge beside runs on in the same line, so the corner stays and a step is added.
    let id = add(&mut s, &[(0.0, 0.0), (10.0, 0.0), (20.0, 0.0), (20.0, 10.0), (0.0, 10.0)], json!({}));
    run(&mut s, json!({"id": id, "index": 1, "slide": "3mm"})).unwrap();
    assert_eq!(ring(&s, id), mms(&[(0.0, 0.0), (10.0, 0.0), (10.0, -3.0), (20.0, -3.0), (20.0, 10.0), (0.0, 10.0)]));
}

#[test]
fn an_arc_beside_an_edge_moves_along_whole() {
    let (mut s, _) = board();
    // A 20 by 20 mm square whose top right corner is rounded to 5 mm in 12 pieces.
    let mut pts = vec![(0.0, 0.0), (20.0, 0.0)];
    pts.extend((0..=12).map(|i| (f64::from(i) * 7.5).to_radians()).map(|a| (15.0 + 5.0 * a.cos(), 15.0 + 5.0 * a.sin())));
    pts.push((0.0, 20.0));
    let id = add(&mut s, &pts, json!({}));
    let was = ring(&s, id);
    // The right side: its lower end follows the bottom, its upper end carries the arc.
    run(&mut s, json!({"id": id, "index": 1, "slide": "4mm"})).unwrap();
    let now = ring(&s, id);
    assert_eq!(now.len(), was.len());
    assert_eq!(now[1], pt(mm(24.0), 0));
    for i in 2..=14 {
        assert_eq!(now[i], was[i] + pt(mm(4.0), 0), "corner {i}");
    }
    assert_eq!((now[0], now[15]), (was[0], was[15]));
}

#[test]
fn a_shape_that_cannot_be_is_refused_with_the_reason_and_left_alone() {
    let (mut s, id) = board();
    let was = ring(&s, id);
    let mut says = |v: Value, words: &str| {
        let mut v = v;
        v["id"] = v.get("id").cloned().unwrap_or(json!(id));
        let e = run(&mut s, v).unwrap_err();
        assert!(e.contains(words), "{e}");
    };
    says(json!({"index": 0, "to": ["35mm", "15mm"]}), "cross");
    says(json!({"index": 1, "slide": "-20mm"}), "nothing left");
    says(json!({"index": 1, "slide": "-25mm"}), "nothing left");
    says(json!({"index": 9, "slide": "1mm"}), "corners 0 to 3");
    says(json!({"index": 0, "to": ["30mm", "10mm"]}), "already");
    says(json!({"index": 0}), "slide");
    says(json!({"index": 0, "slide": "1mm", "delete": true}), "one");
    says(json!({"index": 0, "bogus": true}), "bogus");
    says(json!({"id": 99999, "index": 0, "delete": true}), "99999");
    assert_eq!((ring(&s, id), s.undo.len()), (was, 0));
}

#[test]
fn corners_are_added_and_removed() {
    let (mut s, id) = board();
    run(&mut s, json!({"id": id, "index": 0, "split": true, "to": ["20mm", "5mm"]})).unwrap();
    assert_eq!(ring(&s, id), mms(&[(10.0, 10.0), (20.0, 5.0), (30.0, 10.0), (30.0, 20.0), (10.0, 20.0)]));
    for _ in 0..2 {
        run(&mut s, json!({"id": id, "index": 1, "delete": true})).unwrap();
    }
    assert_eq!(ring(&s, id), mms(&[(10.0, 10.0), (30.0, 20.0), (10.0, 20.0)]));
    assert!(run(&mut s, json!({"id": id, "index": 1, "delete": true})).unwrap_err().contains("three corners"));
}

#[test]
fn regions_cutouts_and_keepouts_take_it_too() {
    let (mut s, _) = board();
    let square = [(20.0, 20.0), (30.0, 20.0), (30.0, 30.0), (20.0, 30.0)];
    for kind in ["copper", "pour_cutout", "board_cutout", "keepout"] {
        let id = add(&mut s, &square, json!({"kind": kind}));
        run(&mut s, json!({"id": id, "index": 1, "slide": "1mm"})).unwrap();
        assert_eq!(ring(&s, id)[1], pt(mm(31.0), mm(20.0)), "{kind}");
    }
    let id = add(&mut s, &square, json!({"kind": "board_cutout"}));
    let e = run(&mut s, json!({"id": id, "index": 1, "slide": "35mm"})).unwrap_err();
    assert!(e.contains("outside the board"), "{e}");
    let track = s.run("pcb.place.line", json!({"board": 0, "layer": 0, "points": [[0, 0], ["5mm", 0]], "width": "0.2mm"})).unwrap()["ids"][0].clone();
    assert!(run(&mut s, json!({"id": track, "index": 0, "delete": true})).unwrap_err().contains("not a pour"));
}

#[test]
fn an_edge_does_not_pass_a_hole_in_a_region() {
    let (mut s, _) = board();
    let id = add(&mut s, &[(0.0, 0.0), (20.0, 0.0), (20.0, 20.0), (0.0, 20.0)], json!({}));
    for i in s.project.boards[0].items.iter_mut().filter(|i| i.id == Id(id)) {
        if let pcb::Kind::Region { polygon, .. } = &mut i.kind {
            polygon.holes = vec![mms(&[(12.0, 8.0), (12.0, 12.0), (16.0, 12.0), (16.0, 8.0)])];
        }
    }
    for by in ["-6mm", "-10mm"] {
        let e = run(&mut s, json!({"id": id, "index": 1, "slide": by})).unwrap_err();
        assert!(e.contains("hole"), "{e}");
    }
    run(&mut s, json!({"id": id, "index": 1, "slide": "-3mm"})).unwrap();
}
