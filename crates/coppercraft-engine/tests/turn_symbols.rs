//! Sheet symbols, harness connectors, ports and blankets turn and flip about their middle, and
//! everything on their edges goes with them.

use coppercraft_engine::Session;
use coppercraft_model::geom::{Point, Rect, pt};
use coppercraft_model::sch::{self, Kind, Side};
use serde_json::{Value, json};

pub const MIL: i64 = 25_400;

pub fn mil(x: i64, y: i64) -> Point {
    pt(x * MIL, y * MIL)
}

pub fn session() -> Session {
    let mut s = coppercraft_engine::session();
    s.run("sch.sheet.add", json!({"name": "Main"})).unwrap();
    s
}

/// Run a command on sheet 0; points may be given as they serialize.
pub fn run(s: &mut Session, id: &str, mut p: Value) -> Value {
    fn pairs(v: &mut Value) {
        match v {
            Value::Object(m) if m.len() == 2 && m.contains_key("x") => *v = json!([m["x"], m["y"]]),
            Value::Object(m) => m.values_mut().for_each(pairs),
            Value::Array(a) => a.iter_mut().for_each(pairs),
            _ => {}
        }
    }
    pairs(&mut p);
    p["sheet"] = json!(0);
    s.run(id, p).unwrap()
}

pub fn place(s: &mut Session, id: &str, p: Value) -> u64 {
    run(s, id, p)["id"].as_u64().unwrap()
}

pub fn symbol(s: &mut Session, at: Point, size: Point, entries: Value) -> u64 {
    place(s, "sch.place.sheet_symbol", json!({"name": "Power", "file": "Power.SchDoc", "at": at, "size": size, "entries": entries}))
}

pub fn four_sides() -> Value {
    json!([
        {"name": "L", "side": "left", "offset": "200mil", "io": "input"}, {"name": "R", "side": "right", "offset": "300mil", "io": "output"},
        {"name": "T", "side": "top", "offset": "500mil"}, {"name": "B", "side": "bottom", "offset": "1600mil"},
    ])
}

pub fn kind(s: &Session, id: u64) -> Kind {
    s.project.sheets[0].items.iter().find(|i| i.id.0 == id).unwrap().kind.clone()
}

pub fn the_symbol(s: &Session, id: u64) -> sch::SheetSymbol {
    let Kind::SheetSymbol(x) = kind(s, id) else { panic!("not a sheet symbol") };
    x
}

pub fn area(k: &Kind) -> Rect {
    let of = |at: Point, size: Point| Rect::new(at, at + pt(size.x, -size.y));
    match k {
        Kind::SheetSymbol(x) => of(x.at, x.size),
        Kind::HarnessConnector(x) => of(x.at, x.size),
        Kind::Port(p) => sch::port_box(p),
        Kind::Blanket(b) => b.points.iter().copied().collect(),
        _ => Rect::EMPTY,
    }
}

pub fn sel(ids: &[u64]) -> Value {
    json!(ids.iter().map(|id| json!({"in": "sheet", "sheet": 0, "id": id})).collect::<Vec<_>>())
}

/// Twice the middle, so it is exact.
fn middle(s: &Session, id: u64) -> Point {
    let r = area(&kind(s, id));
    r.min + r.max
}

pub fn sides(s: &Session, id: u64) -> Vec<(String, Side, i64)> {
    the_symbol(s, id).entries.iter().map(|e| (e.name.clone(), e.side, e.offset / MIL)).collect()
}

pub fn nets(s: &Session) -> Vec<Vec<String>> {
    let mut out: Vec<Vec<String>> = coppercraft_connect::netlist(&s.project).nets.into_iter().map(|n| {
        let mut pins: Vec<String> = n.pins.iter().map(|p| format!("{}.{}", p.designator, p.pin)).collect();
        pins.sort();
        pins
    }).filter(|n| !n.is_empty()).collect();
    out.sort();
    out
}

/// A symbol wired to a part, a port, and two harness connectors joined by a harness and wired to parts.
pub fn wired() -> (Session, Vec<u64>) {
    let mut s = session();
    symbol(&mut s, mil(2000, 5000), mil(2000, 1000), four_sides());
    let label = |s: &mut Session, at: Point, name: &str| place(s, "sch.place.net_label", json!({"at": at, "text": name}));
    let mut n = 0;
    let mut tie = |s: &mut Session, p: Point, dir: Point| {
        n += 1;
        let q = p + dir;
        place(s, "sch.place.wire", json!({"points": [p, q]}));
        let id = place(s, "sch.place.part", json!({"part": "RES-0603", "at": q, "designator": format!("R{n}")}));
        // Turn it until its other pin is further out, so the wire meets one pin only.
        let hot = loop {
            let Kind::Component(c) = kind(s, id) else { panic!() };
            let [a, b] = [0, 1].map(|i| c.placement.apply(c.symbol.pins[i].hot()));
            if (b - a).dot(dir) > 0 {
                break a;
            }
            s.run("edit.rotate", json!({"items": sel(&[id])})).unwrap();
        };
        s.run("edit.move", json!({"items": sel(&[id]), "dx": q.x - hot.x, "dy": q.y - hot.y})).unwrap();
    };
    for (p, d) in [((2000, 4800), (-300, 0)), ((4000, 4700), (500, 0)), ((2500, 5000), (0, 400)), ((3600, 4000), (0, -400))] {
        tie(&mut s, mil(p.0, p.1), mil(d.0, d.1));
    }
    let a = run(&mut s, "sch.place.harness_connector", json!({"at": mil(6000, 5000), "type": "SPI", "entries": ["SCK", "CS"], "side": "right"}));
    let b = run(&mut s, "sch.place.harness_connector", json!({"at": mil(9000, 5000), "type": "SPI", "side": "left"}));
    run(&mut s, "sch.place.signal_harness", json!({"points": [a["exit"], b["exit"]], "name": "SPI0"}));
    let points = |v: &Value| -> Vec<Point> { v["entry_points"].as_array().unwrap().iter().map(|e| serde_json::from_value(e["at"].clone()).unwrap()).collect() };
    for (c, d) in [(&a, -400), (&b, 400)] {
        for p in points(c) {
            tie(&mut s, p, mil(d, 0));
        }
    }
    let port = place(&mut s, "sch.place.port", json!({"at": mil(3000, 2000), "name": "OUT", "io": "output"}));
    let Kind::Port(p) = kind(&s, port) else { panic!() };
    label(&mut s, p.at, "A");
    tie(&mut s, p.at + pt(p.width, 0), mil(300, 0));
    tie(&mut s, p.at, mil(-300, 0));
    let ids = s.project.sheets[0].items.iter().map(|i| i.id.0).collect();
    (s, ids)
}

#[test]
fn a_sheet_symbol_turns_with_its_entries_on_the_matching_edges() {
    let mut s = session();
    let id = symbol(&mut s, mil(2000, 5000), mil(2000, 1000), four_sides());
    let (before, mid) = (the_symbol(&s, id), middle(&s, id));
    s.run("edit.rotate", json!({"items": sel(&[id])})).unwrap();
    let x = the_symbol(&s, id);
    assert_eq!((x.size, middle(&s, id)), (mil(1000, 2000), mid), "it turned about its middle");
    let want = [("L", Side::Bottom, 200), ("R", Side::Top, 300), ("T", Side::Left, 1500), ("B", Side::Right, 400)];
    assert_eq!(sides(&s, id), want.map(|(n, side, o)| (n.to_string(), side, o)));
    s.undo();
    assert_eq!(the_symbol(&s, id), before, "one undo takes back one turn");
    for _ in 0..4 {
        s.run("edit.rotate", json!({"items": sel(&[id])})).unwrap();
    }
    assert_eq!(the_symbol(&s, id), before);
}

#[test]
fn a_sheet_symbol_flips_in_place() {
    let mut s = session();
    let id = symbol(&mut s, mil(2000, 5000), mil(2000, 1000), four_sides());
    let before = the_symbol(&s, id);
    for (axis, want) in [
        ("x", [("L", Side::Right, 200), ("R", Side::Left, 300), ("T", Side::Top, 1500), ("B", Side::Bottom, 400)]),
        ("y", [("L", Side::Left, 800), ("R", Side::Right, 700), ("T", Side::Bottom, 500), ("B", Side::Top, 1600)]),
    ] {
        s.run("edit.mirror", json!({"items": sel(&[id]), "axis": axis})).unwrap();
        let x = the_symbol(&s, id);
        assert_eq!((x.at, x.size), (before.at, before.size), "{axis}: it stays where it was");
        assert_eq!(sides(&s, id), want.map(|(n, side, o)| (n.to_string(), side, o)), "{axis}");
        s.run("edit.mirror", json!({"items": sel(&[id]), "axis": axis})).unwrap();
        assert_eq!(the_symbol(&s, id), before, "{axis}: twice gives it back");
    }
}

#[test]
fn boxes_of_any_size_stay_on_the_grid_and_come_back_after_four_turns() {
    let mut s = session();
    let ids = [
        symbol(&mut s, mil(1000, 9000), mil(1100, 600), json!([])),
        symbol(&mut s, mil(1000, 8000), mil(625, 1150), json!([])),
        symbol(&mut s, mil(3000, 9000), mil(1125, 800), json!([{"name": "A", "side": "right", "offset": "225mil"}])),
        place(&mut s, "sch.place.port", json!({"at": mil(5000, 9000), "name": "OUT", "io": "output", "width": "525mil"})),
        place(&mut s, "sch.place.port", json!({"at": mil(5000, 8000), "name": "IN", "io": "input"})),
        place(&mut s, "sch.place.harness_connector", json!({"at": mil(7000, 9000), "type": "SPI", "entries": ["SCK", "CS", "MISO"], "side": "bottom"})),
        place(&mut s, "sch.place.directives.blanket", json!({"a": mil(1000, 5000), "b": mil(2100, 5300), "name": "Fast", "class": "Fast"})),
    ];
    let whole = &ids[..];
    for (n, set) in ids.iter().map(std::slice::from_ref).chain([&ids[..2], &ids[3..5], whole]).enumerate() {
        for angle in [90, 270] {
            let (before, mid) = (s.project.clone(), middle(&s, set[0]));
            for turn in 1..=4 {
                s.run("edit.rotate", json!({"items": sel(set), "angle": angle})).unwrap();
                for id in set {
                    let r = area(&kind(&s, *id));
                    let on = |v: i64| v % (25 * MIL) == 0;
                    let ok = match kind(&s, *id) {
                        Kind::Port(p) => coppercraft_connect::port_ends(&p).iter().all(|p| on(p.x) && on(p.y)),
                        Kind::Blanket(_) => true,
                        _ => on(r.min.x) && on(r.min.y),
                    };
                    assert!(ok, "set {n}, turn {turn}: {r:?} is off the grid");
                }
                if set.len() == 1 {
                    let d = middle(&s, set[0]) - mid;
                    assert!(d.x.abs() <= 50 * MIL && d.y.abs() <= 50 * MIL, "set {n}, turn {turn}: the middle moved {d:?}");
                }
            }
            assert!(s.project.sheets == before.sheets, "set {n}: four turns by {angle} come back exactly");
        }
    }
}

#[test]
fn a_wired_sheet_keeps_its_nets_turned_or_flipped() {
    let (mut s, ids) = wired();
    let (before, was) = (s.project.clone(), nets(&s));
    assert!(was.iter().any(|n| n == &["R5.1", "R7.1"]), "the harness joins the parts: {was:?}");
    for (id, p) in [("edit.rotate", json!({"angle": 90})), ("edit.rotate", json!({"angle": 180})), ("edit.mirror", json!({"axis": "x"})), ("edit.mirror", json!({"axis": "y"}))] {
        let mut p = p;
        p["items"] = sel(&ids);
        s.run(id, p.clone()).unwrap();
        assert_eq!(nets(&s), was, "{id} {p}");
        s.undo();
        assert!(s.project.sheets == before.sheets, "{id}: one undo");
    }
}

#[test]
fn text_ports_and_directives_flip_to_their_mirror_image() {
    let mut s = session();
    let port = place(&mut s, "sch.place.port", json!({"at": mil(1000, 1000), "name": "OUT", "io": "output"}));
    let label = place(&mut s, "sch.place.net_label", json!({"at": mil(1000, 1000), "text": "OUT"}));
    let gnd = place(&mut s, "sch.place.power_port", json!({"at": mil(1000, 2000), "net": "GND", "style": "power_ground"}));
    let text = place(&mut s, "sch.place.text", json!({"at": mil(1000, 3000), "text": "Power input"}));
    let set = place(&mut s, "sch.place.directives.parameter_set", json!({"at": mil(1000, 1000), "params": {"ClassName": "Power"}}));
    let blanket = place(&mut s, "sch.place.directives.blanket", json!({"a": mil(500, 500), "b": mil(4000, 3500), "name": "Fast", "class": "Fast"}));
    let round = place(&mut s, "sch.place.drawing_tools.rounded_rectangle", json!({"a": mil(500, 500), "b": mil(1000, 900), "radius": "100mil"}));
    for i in &mut s.project.sheets[0].items {
        match &mut i.kind {
            Kind::Port(p) => (p.style, p.align) = (sch::PortStyle::Right, sch::PortAlign::Left),
            Kind::Blanket(b) => b.tag = Some((mil(500, 1000), 180.0)),
            Kind::Shape(sch::Shape::RoundRect { radius, .. }) => *radius = mil(100, 50),
            _ => {}
        }
    }
    let ids = [port, label, gnd, text, set, blanket, round];
    let before = s.project.clone();
    let get = |s: &Session| ids.map(|id| kind(s, id));
    let Kind::PowerPort(was) = kind(&s, gnd) else { panic!() };
    s.run("edit.mirror", json!({"items": sel(&ids), "axis": "x", "about": [0, 0]})).unwrap();
    let [Kind::Port(p), Kind::NetLabel(l), _, Kind::Text(t), _, Kind::Blanket(b), _] = get(&s) else { panic!() };
    assert_eq!((p.at + pt(p.width, 0), p.style, p.align), (mil(-1000, 1000), sch::PortStyle::Left, sch::PortAlign::Right));
    assert_eq!((l.at, l.angle), (mil(-1000, 1000), 180.0), "the label reads away from the other side");
    assert_eq!((t.at, t.justify), (mil(-1000, 3000), sch::Justify::BottomRight));
    assert_eq!(b.tag, Some((mil(-500, 1000), 0.0)));
    s.run("edit.mirror", json!({"items": sel(&ids), "axis": "x", "about": [0, 0]})).unwrap();
    assert!(s.project.sheets == before.sheets, "twice gives it back");
    s.run("edit.mirror", json!({"items": sel(&ids), "axis": "y", "about": [0, 0]})).unwrap();
    let Kind::PowerPort(p) = kind(&s, gnd) else { panic!() };
    assert_eq!(p.angle, (360.0 - was.angle).rem_euclid(360.0), "a ground symbol points the other way");
    s.undo();
    s.run("edit.rotate", json!({"items": sel(&ids), "about": [0, 0]})).unwrap();
    let [Kind::Port(p), .., Kind::Blanket(b), Kind::Shape(sch::Shape::RoundRect { radius, .. })] = get(&s) else { panic!() };
    assert!(p.vertical && p.at == mil(-1000, 1000) && p.style == sch::PortStyle::Right, "{p:?}");
    assert_eq!((b.tag, radius), (Some((mil(-1000, 500), 270.0)), mil(50, 100)));
}
