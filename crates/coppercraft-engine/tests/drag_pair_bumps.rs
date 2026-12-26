//! Dragging a differential pair moves its length matching bumps with it, whole (#1194).

use coppercraft_engine::Session;
use coppercraft_model::geom::{Point, pt, segment_distance};
use coppercraft_model::pcb::{Board, Kind};
use serde_json::{Value, json};

const UM: i64 = 1_000;
type Path = Vec<(i64, i64)>;

/// A pair 0.5 mm apart: up at 45 degrees, along from x = -9 to 9 mm and down again. P is the outer
/// half, at y = 0; `p` and `n` are the points (micrometres) each half has between its corners.
fn board(p: &[(i64, i64)], n: &[(i64, i64)]) -> Session {
    let mut s = coppercraft_engine::session();
    s.run("pcb.board.add", json!({"name": "B"})).unwrap();
    s.run("pcb.outline.rect", json!({"a": ["-20mm", "-20mm"], "b": ["20mm", "20mm"]})).unwrap();
    let path = |from: [(i64, i64); 2], mid: &[(i64, i64)]| -> Path {
        let back = from.iter().rev().map(|q| (-q.0, q.1));
        from.iter().copied().chain(mid.iter().copied()).chain(back).collect()
    };
    line(&mut s, "USB_P", &path([(-12000, -3000), (-9000, 0)], p));
    line(&mut s, "USB_N", &path([(-11646, -3353), (-8793, -500)], n));
    s
}

fn line(s: &mut Session, net: &str, pts: &[(i64, i64)]) {
    let pts: Vec<_> = pts.iter().map(|p| json!([p.0 * UM, p.1 * UM])).collect();
    s.run("pcb.place.line", json!({"board": 0, "layer": 0, "points": pts, "width": "0.2mm", "net": net})).unwrap();
}

/// A square bump from `x` on, 1 mm wide, out of the line at `y` to `top`.
fn bump(x: i64, y: i64, top: i64) -> Path {
    vec![(x, y), (x, top), (x + 1000, top), (x + 1000, y)]
}

/// The ends of every track and arc of `net`, with its id.
fn pieces(b: &Board, net: &str) -> Vec<(u64, Point, Point)> {
    let ends = |k: &Kind| match k {
        Kind::Track { a, b, .. } => Some((*a, *b)),
        Kind::Arc { arc, .. } => Some((arc.start_point(), arc.end_point())),
        _ => None,
    };
    b.items.iter().filter(|i| i.net == b.net(net)).filter_map(|i| ends(&i.kind).map(|(p, q)| (i.id.0, p, q))).collect()
}

/// The track of `net` with an end at `x`, `y` micrometres that runs along from there.
fn at(s: &Session, net: &str, x: i64, y: i64) -> u64 {
    let q = pt(x * UM, y * UM);
    pieces(&s.project.boards[0], net).into_iter().find(|(_, a, b)| (*a == q || *b == q) && a.y == b.y).unwrap().0
}

fn drag(s: &mut Session, id: u64, dy: i64) -> Value {
    s.run("pcb.drag", json!({"items": [{"in": "board", "board": 0, "id": id}], "dx": 0, "dy": dy * UM})).unwrap()
}

/// The ends of the net's one chain of copper: whatever only one piece ends at.
fn loose(b: &Board, net: &str) -> Vec<Point> {
    let all: Vec<Point> = pieces(b, net).into_iter().flat_map(|(_, p, q)| [p, q]).collect();
    let near = |p: Point| all.iter().filter(|q| p.distance(**q) <= 4.0).count();
    let mut ends: Vec<Point> = all.iter().copied().filter(|p| near(*p) == 1).collect();
    ends.sort_by_key(|p| (p.x, p.y));
    ends
}

fn apart(b: &Board) -> f64 {
    let (p, n) = (pieces(b, "USB_P"), pieces(b, "USB_N"));
    p.iter().flat_map(|p| n.iter().map(|n| segment_distance(p.1, p.2, n.1, n.2))).fold(f64::INFINITY, f64::min)
}

/// Drag `id` by `dy`: all of both halves between x = -`within` and `within` moves by that and keeps
/// its shape, nothing comes loose, the gap stays and one undo puts it back.
fn moves_whole(s: &mut Session, id: u64, dy: i64, within: i64) {
    let was = s.project.boards.clone();
    let r = drag(s, id, dy);
    assert_eq!(r["pair"], "USB", "{r}");
    let (old, now) = (&was[0], &s.project.boards[0]);
    let off = pt(0, dy * UM);
    for net in ["USB_P", "USB_N"] {
        assert_eq!(loose(old, net), loose(now, net), "{net} {dy}: {r}");
        let after = pieces(now, net);
        let inside = |p: &Point| p.x.abs() <= within * UM;
        for (id, a, b) in pieces(old, net) {
            let new = after.iter().find(|i| i.0 == id);
            for (q, to) in [(a, new.map(|n| n.1)), (b, new.map(|n| n.2))] {
                assert!(!inside(&q) || to == Some(q + off), "{net} {dy}: {q:?} went to {to:?}");
            }
        }
    }
    assert!((apart(now) - apart(old)).abs() < 10.0, "{dy}: {} was {}", apart(now), apart(old));
    s.undo();
    assert_eq!(s.project.boards, was, "one undo step");
}

#[test]
fn a_pair_with_one_bump_moves_whole() {
    let mut s = board(&[], &bump(-3000, -500, -1000));
    for dy in [1000, -1000, 200] {
        // Either side of the bump, or the half without one.
        for (net, x, y) in [("USB_P", -9000, 0), ("USB_N", -8793, -500), ("USB_N", 8793, -500)] {
            let id = at(&s, net, x, y);
            moves_whole(&mut s, id, dy, 3000);
        }
    }
}

#[test]
fn a_pair_with_three_bumps_moves_whole_from_any_straight_piece() {
    let n: Path = [-5000, -2000, 3000].into_iter().flat_map(|x| bump(x, -500, -1200)).collect();
    let mut s = board(&[], &n);
    // The short pieces between two bumps as well.
    for (net, x, y) in [("USB_P", 9000, 0), ("USB_N", -4000, -500), ("USB_N", 3000, -500), ("USB_N", 8793, -500)] {
        let id = at(&s, net, x, y);
        moves_whole(&mut s, id, 1500, 5000);
        moves_whole(&mut s, id, -700, 5000);
    }
}

#[test]
fn bumps_on_both_halves_move_whole() {
    // P's stand out upwards and N's down, some of them across from each other; then both halves
    // bent the same way, one inside the other.
    let p: Path = [-6000, 0].into_iter().flat_map(|x| bump(x, 0, 600)).collect();
    let n: Path = [-2000, 0].into_iter().flat_map(|x| bump(x, -500, -1200)).collect();
    let nested = ([(-3000, 0), (-3000, 900), (1000, 900), (1000, 0)], [(-2500, -500), (-2500, 400), (500, 400), (500, -500)]);
    for mut s in [board(&p, &n), board(&nested.0, &nested.1)] {
        for (net, x, y) in [("USB_P", -9000, 0), ("USB_P", 9000, 0), ("USB_N", -8793, -500), ("USB_N", 8793, -500)] {
            let id = at(&s, net, x, y);
            moves_whole(&mut s, id, 800, 6000);
            moves_whole(&mut s, id, -800, 6000);
        }
    }
}

#[test]
fn a_bump_right_at_the_corner_stays_joined_and_never_leaves_the_other_half() {
    // The corner of N is the foot of the bump.
    let mut s = board(&[], &bump(-8793, -500, -1000)[1..]);
    let id = at(&s, "USB_P", -9000, 0);
    let was = s.project.boards.clone();
    // Down, the corner moves out and there is room; up, it would run into the bump.
    moves_whole(&mut s, id, -700, 7793);
    let r = drag(&mut s, id, 700);
    assert_eq!((&r["moved"], &r["pair"]), (&json!(0), &json!("USB")), "{r}");
    assert_eq!(s.project.boards, was);
}

#[test]
fn a_drag_stops_where_the_corner_reaches_the_bump() {
    // 1.793 mm of straight track before the bump: that is as far up as the corner can go.
    let mut s = board(&[], &bump(-7000, -500, -1000));
    let id = at(&s, "USB_P", -9000, 0);
    let was = s.project.boards.clone();
    let r = drag(&mut s, id, 5000);
    assert_eq!(r["pair"], "USB", "{r}");
    let up = |net: &str| pieces(&s.project.boards[0], net).iter().map(|p| p.1.y.max(p.2.y)).max().unwrap();
    assert!((1_780_000..=1_793_100).contains(&up("USB_P")), "{}", up("USB_P"));
    assert!((up("USB_P") - up("USB_N") - 500 * UM).abs() <= 2);
    for net in ["USB_P", "USB_N"] {
        assert_eq!(loose(&was[0], net), loose(&s.project.boards[0], net));
    }
}

#[test]
fn a_rounded_bump_moves_whole() {
    let mut s = board(&[], &[]);
    let id = at(&s, "USB_N", -8793, -500);
    s.run("edit.delete", json!({"items": [{"in": "board", "board": 0, "id": id}]})).unwrap();
    // Feet and top rounded with a radius of 0.2 mm.
    line(&mut s, "USB_N", &[(-8793, -500), (-1200, -500)]);
    line(&mut s, "USB_N", &[(-1000, -700), (-1000, -1000)]);
    line(&mut s, "USB_N", &[(-800, -1200), (800, -1200)]);
    line(&mut s, "USB_N", &[(1000, -1000), (1000, -700)]);
    line(&mut s, "USB_N", &[(1200, -500), (8793, -500)]);
    for (x, y, start) in [(-1200, -700, 0.0), (-800, -1000, 180.0), (800, -1000, 270.0), (1200, -700, 90.0)] {
        s.run("pcb.place.arc", json!({"board": 0, "layer": 0, "centre": [x * UM, y * UM], "radius": 200 * UM, "start": start, "end": start + 90.0, "width": "0.2mm", "net": "USB_N"})).unwrap();
    }
    assert_eq!(loose(&s.project.boards[0], "USB_N").len(), 2);
    for (net, x, y) in [("USB_P", -9000, 0), ("USB_N", -8793, -500), ("USB_N", 8793, -500)] {
        let id = at(&s, net, x, y);
        moves_whole(&mut s, id, 1000, 1200);
        moves_whole(&mut s, id, -1000, 1200);
    }
}

#[test]
fn a_via_or_a_branch_in_the_run_stays_joined() {
    for branch in [false, true] {
        let mut s = board(&[], &[bump(-5000, -500, -1000), vec![(2000, -500)], bump(4000, -500, -1000)].concat());
        if branch {
            line(&mut s, "USB_N", &[(2000, -500), (2000, -4000)]);
        } else {
            s.run("pcb.place.via", json!({"board": 0, "at": ["2mm", "-0.5mm"], "diameter": "0.45mm", "hole": "0.2mm", "net": "USB_N"})).unwrap();
        }
        let faults = |s: &mut Session| {
            let r = s.run("pcb.drc", json!({"board": 0})).unwrap();
            r["violations"].as_array().unwrap().iter().filter(|v| v["kind"] == "unrouted" || v["kind"] == "clearance").count()
        };
        let before = faults(&mut s);
        for (net, x, y) in [("USB_P", -9000, 0), ("USB_N", -8793, -500), ("USB_N", 8793, -500)] {
            for dy in [600, -600] {
                let was = s.project.boards.clone();
                let id = at(&s, net, x, y);
                let r = drag(&mut s, id, dy);
                assert_eq!(r["pair"], "USB", "{r}");
                assert_eq!(faults(&mut s), before, "{branch} {net} {x} {dy}: {r}");
                if r["moved"] != 0 {
                    s.undo();
                }
                assert_eq!(s.project.boards, was);
            }
        }
    }
}

#[test]
fn told_to_one_half_still_moves_alone() {
    let mut s = board(&[], &bump(-3000, -500, -1000));
    let was = pieces(&s.project.boards[0], "USB_N");
    let id = at(&s, "USB_P", -9000, 0);
    let r = s.run("pcb.drag", json!({"items": [{"in": "board", "board": 0, "id": id}], "dx": 0, "dy": "0.5mm", "pair": false})).unwrap();
    assert_eq!(r["moved"], 1);
    assert_eq!(pieces(&s.project.boards[0], "USB_N"), was);
}

#[test]
fn tuned_bumps_on_a_slanted_pair_keep_their_shape() {
    for style in ["accordion", "trombone", "sawtooth"] {
        // Along, up at 45 degrees and along, 0.5 mm apart; the slanted part is tuned.
        let mut s = board(&[], &[]);
        let all: Vec<Value> = s.project.boards[0].items.iter().map(|i| json!({"in": "board", "board": 0, "id": i.id.0})).collect();
        s.run("edit.delete", json!({"items": all})).unwrap();
        line(&mut s, "USB_P", &[(-12000, -6000), (-6000, -6000), (6000, 6000), (12000, 6000)]);
        line(&mut s, "USB_N", &[(-12000, -6500), (-5793, -6500), (6207, 5500), (12000, 5500)]);
        let slanted = |s: &Session, net: &str| pieces(&s.project.boards[0], net).into_iter().find(|(_, a, b)| a.x != b.x && a.y != b.y).unwrap().0;
        let id = slanted(&s, "USB_N");
        s.run("pcb.route.tune_length", json!({"net": "USB_N", "item": id, "target": "32mm", "from": ["-3mm", "-3.7mm"], "to": ["3mm", "2.3mm"], "side": "right", "style": style})).unwrap();
        let p = slanted(&s, "USB_P");
        for by in [900, -900] {
            let was = s.project.boards.clone();
            let r = s.run("pcb.drag", json!({"items": [{"in": "board", "board": 0, "id": p}], "dx": by * UM, "dy": 0})).unwrap();
            assert_eq!(r["pair"], "USB", "{style}: {r}");
            let (old, now) = (&was[0], &s.project.boards[0]);
            assert_eq!(loose(old, "USB_N"), loose(now, "USB_N"), "{style}");
            assert!((apart(now) - apart(old)).abs() < 10.0, "{style}: {} was {}", apart(now), apart(old));
            let (from, to) = (pieces(old, "USB_N"), pieces(now, "USB_N"));
            assert!(from.len() > 5 && from.len() == to.len(), "{style}: {} and {}", from.len(), to.len());
            // Half of the way along is square to the track.
            for (a, b) in from.iter().zip(&to).filter(|(a, _)| a.1.x.abs() < 3500 * UM && a.2.x.abs() < 3500 * UM) {
                let (d, e) = (b.1 - a.1, b.2 - a.2);
                assert!(d == e && d.distance(pt(by * UM / 2, -by * UM / 2)) < 10.0, "{style}: {d:?} {e:?}");
            }
            s.undo();
        }
    }
}

#[test]
fn dragging_the_top_of_a_bump_leaves_the_line_between_bumps() {
    let n: Path = [-5000, -2000, 3000].into_iter().flat_map(|x| bump(x, -500, -1000)).collect();
    let mut s = board(&[], &n);
    let id = at(&s, "USB_N", -2000, -1000);
    let foot = at(&s, "USB_N", -4000, -500);
    let line = |s: &Session| pieces(&s.project.boards[0], "USB_N").into_iter().find(|p| p.0 == foot);
    let was = line(&s);
    drag(&mut s, id, -300);
    assert_eq!(line(&s), was);
}
