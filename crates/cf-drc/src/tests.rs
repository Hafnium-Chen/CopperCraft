use super::*;
use cf_model::pcb;
use cf_geom::mm;

fn board() -> Board {
    Board { nets: vec![Net { name: "A".into() }, Net { name: "B".into() }], ..Default::default() }
}

fn n(i: u32) -> Option<NetId> {
    Some(NetId(i))
}

fn track(id: u64, net: Option<NetId>, a: (f64, f64), b: (f64, f64), w: f64) -> Item {
    Item { id: Id(id), origin: None, net, kind: pcb::Kind::Track { layer: Layer::Copper(0), a: pt(mm(a.0), mm(a.1)), b: pt(mm(b.0), mm(b.1)), width: mm(w) } }
}

fn pad(id: u64, name: &str, net: Option<NetId>, at: (f64, f64)) -> Item {
    Item {
        id: Id(id),
        origin: None,
        net: None,
        kind: pcb::Kind::Pad(Pad { name: name.into(), at: pt(mm(at.0), mm(at.1)), angle: 0.0, layer: Layer::Copper(0), shape: PadShape::Round, size: pt(mm(1.0), mm(1.0)), bottom: None, hole: None, net }),
    }
}

fn kinds(v: &[Violation]) -> Vec<Kind> {
    v.iter().map(|v| v.kind).collect()
}

fn run(b: &Board) -> Vec<Violation> {
    check(b, &Rules::default())
}

#[test]
fn close_tracks_violate_clearance() {
    let mut b = board();
    b.items = vec![track(1, n(0), (0.0, 0.0), (5.0, 0.0), 0.2), track(2, n(1), (0.0, 0.3), (5.0, 0.3), 0.2)];
    assert_eq!(kinds(&run(&b)), vec![Kind::Clearance]);
}

#[test]
fn touching_tracks_short() {
    let mut b = board();
    b.items = vec![track(1, n(0), (0.0, 0.0), (5.0, 0.0), 0.2), track(2, n(1), (2.0, -1.0), (2.0, 1.0), 0.2)];
    assert_eq!(kinds(&run(&b)), vec![Kind::Short]);
}

#[test]
fn same_net_touching_is_fine() {
    let mut b = board();
    b.items = vec![track(1, n(0), (0.0, 0.0), (5.0, 0.0), 0.2), track(2, n(0), (2.0, -1.0), (2.0, 1.0), 0.2)];
    assert!(run(&b).is_empty());
}

#[test]
fn narrow_track() {
    let mut b = board();
    b.items = vec![track(1, n(0), (0.0, 0.0), (5.0, 0.0), 0.1)];
    assert_eq!(kinds(&run(&b)), vec![Kind::Width]);
}

#[test]
fn thin_via_ring_and_small_hole() {
    let mut b = board();
    let via = |id, d: f64, h: f64| Item { id: Id(id), origin: None, net: n(0), kind: pcb::Kind::Via(Via { at: pt(mm(id as f64 * 5.0), 0), diameter: mm(d), hole: mm(h), from: Layer::Copper(0), to: Layer::Copper(1) }) };
    b.items = vec![via(1, 0.5, 0.4), via(2, 0.6, 0.2)];
    let v = run(&b);
    assert_eq!(kinds(&v), vec![Kind::AnnularRing, Kind::Hole]);
    assert_eq!(v[0].items, vec![ItemRef::Item(Id(1))]);
}

#[test]
fn track_near_edge() {
    let mut b = board();
    let (a, c) = (pt(0, 0), pt(mm(10.0), 0));
    let d = pt(mm(10.0), mm(10.0));
    let e = pt(0, mm(10.0));
    b.outline = vec![Edge::Line { a, b: c }, Edge::Line { a: c, b: d }, Edge::Line { a: d, b: e }, Edge::Line { a: e, b: a }];
    b.items = vec![track(1, n(0), (2.0, 0.3), (8.0, 0.3), 0.2), track(2, n(0), (2.0, 5.0), (8.0, 5.0), 0.2)];
    let v = run(&b);
    assert_eq!(kinds(&v), vec![Kind::EdgeClearance]);
    assert_eq!(v[0].items, vec![ItemRef::Item(Id(1))]);
}

#[test]
fn unrouted_then_routed() {
    let mut b = board();
    b.items = vec![pad(1, "1", n(0), (0.0, 0.0)), pad(2, "2", n(0), (5.0, 0.0))];
    let v = run(&b);
    assert_eq!(kinds(&v), vec![Kind::Unrouted]);
    b.items.push(track(3, n(0), (0.0, 0.0), (5.0, 0.0), 0.25));
    assert!(run(&b).is_empty());
}

#[test]
fn through_pad_joins_layers() {
    let mut b = board();
    let mut th = pad(1, "1", n(0), (0.0, 0.0));
    if let pcb::Kind::Pad(p) = &mut th.kind {
        p.layer = Layer::MultiLayer;
        p.hole = Some(Hole { diameter: mm(0.5), slot: None, plated: true });
    }
    let mut bottom = track(3, n(0), (0.0, 0.0), (5.0, 0.0), 0.25);
    if let pcb::Kind::Track { layer, .. } = &mut bottom.kind {
        *layer = Layer::Copper(1);
    }
    b.items = vec![th, pad(2, "2", n(0), (5.0, 0.0)), bottom];
    // pad 2 is on the top layer only, so the bottom track does not reach it
    assert_eq!(kinds(&run(&b)), vec![Kind::Unrouted]);
}

#[test]
fn led_example_is_clean() {
    let mut s = cf_engine::Session::default();
    s.run_script(&serde_json::from_str(include_str!("../../../examples/led-board/design.json")).unwrap()).unwrap();
    let b = &s.project.boards[0];
    assert!(b.components.len() >= 4 && !b.items.is_empty(), "board should be populated");
    let v = check(b, &Rules::default());
    assert!(v.is_empty(), "{:#?}", v.iter().map(|v| (v.kind, &v.message)).collect::<Vec<_>>());
}
