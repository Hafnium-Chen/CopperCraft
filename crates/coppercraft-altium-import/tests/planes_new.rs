//! A new Altium file has its internal planes as planes, with their nets, splits, voids and pullback
//! (#1064). Hand-made boards, and the corpus when there is one.

use coppercraft_altium::ole::Compound;
use coppercraft_altium::pcb::{Layer as AL, OutlineVertex, PcbDoc, Primitive, PropRecord, Track, build, nm_to_units};
use coppercraft_altium_import::import;
use coppercraft_altium_import::writeback::render_new;
use coppercraft_model::geom::{Coord, Point, pt};
use coppercraft_model::pcb::{Board, Item, Kind, Layer, Pour, RegionKind, StackKind};
use coppercraft_model::{Id, Project};
use std::path::{Path, PathBuf};

const MIL: i32 = 10_000;
type At = (i32, i32);

/// Altium's mil to nanometres.
fn nm(mil: i32) -> i64 {
    i64::from(mil) * 25_400
}

fn rect(x1: i32, y1: i32, x2: i32, y2: i32) -> Vec<At> {
    vec![(x1, y1), (x2, y1), (x2, y2), (x1, y2)]
}

/// An area of plane `k` as Altium stores it, its first corner again at the end.
fn area(k: u8, net: &str, corners: &[At]) -> PropRecord {
    let mut kv: Vec<(String, String)> = [("LAYER", format!("PLANE{k}").as_str()), ("POLYGONTYPE", "Split Plane"), ("NET", net)].map(|(k, v)| (k.into(), v.into())).to_vec();
    for (n, (x, y)) in corners.iter().chain(corners.first()).enumerate() {
        kv.extend([(format!("KIND{n}"), "0".into()), (format!("VX{n}"), format!("{x}mil")), (format!("VY{n}"), format!("{y}mil"))]);
    }
    PropRecord::from_pairs(&kv.iter().map(|(k, v)| (k.as_str(), v.clone())).collect::<Vec<_>>())
}

fn line(k: u8, a: At, b: At, width: i32) -> Track {
    let mut t = build::track();
    t.set_layer(AL::Plane(k));
    t.set_x1(a.0 * MIL);
    t.set_y1(a.1 * MIL);
    t.set_x2(b.0 * MIL);
    t.set_y2(b.1 * MIL);
    t.set_width(width * MIL);
    t
}

/// Top, plane 3 on GND, a signal layer, plane 1 split between GND and an island of VCC, Bottom. On
/// plane 3 a fill, an arc, a line and a region cut the copper. Each plane has its own pullback.
fn original() -> PcbDoc {
    let mut doc = PcbDoc::from_compound(Compound::default());
    let mut board: Vec<(String, String)> = [
        ("LAYER1NEXT", "41"),
        ("LAYER41NEXT", "5"),
        ("LAYER5NEXT", "39"),
        ("LAYER39NEXT", "32"),
        ("LAYER32NEXT", "0"),
        ("LAYER41NAME", "Ground"),
        ("LAYER39NAME", "Power"),
        ("PLANE3NETNAME", "GND"),
        ("PLANE1NETNAME", "(Multiple Nets)"),
        ("PLANE1PULLBACK", "20mil"),
        ("PLANE1PULLBACK.LAYER", "PLANE3"),
        ("PLANE2PULLBACK", "30mil"),
        ("PLANE2PULLBACK.LAYER", "PLANE1"),
    ]
    .map(|(k, v)| (k.into(), v.into()))
    .to_vec();
    for (n, (x, y)) in rect(0, 0, 3000, 3000).into_iter().chain([(0, 0)]).enumerate() {
        board.extend([(format!("KIND{n}"), "0".into()), (format!("VX{n}"), format!("{x}mil")), (format!("VY{n}"), format!("{y}mil"))]);
    }
    doc.board_records_mut().push(PropRecord::from_pairs(&board.iter().map(|(k, v)| (k.as_str(), v.clone())).collect::<Vec<_>>()));
    for net in ["GND", "VCC"] {
        doc.nets_mut().push(PropRecord::from_pairs(&[("NAME", net)]));
    }
    doc.polygons_mut().push(area(3, "0", &rect(20, 20, 2980, 2980)));
    doc.polygons_mut().push(area(1, "0", &rect(30, 30, 2970, 2970)));
    doc.polygons_mut().push(area(1, "1", &rect(410, 410, 1190, 1190)));
    let corners = rect(400, 400, 1200, 1200);
    for (n, a) in corners.iter().enumerate() {
        doc.tracks_mut().push(line(1, *a, corners[(n + 1) % 4], 20));
    }
    for (k, w) in [(3, 40), (1, 60)] {
        for (a, b) in [((0, 0), (3000, 0)), ((3000, 0), (3000, 3000)), ((3000, 3000), (0, 3000)), ((0, 3000), (0, 0))] {
            let mut t = line(k, a, b, w);
            t.patch(5, &0xFFFEu16.to_le_bytes());
            doc.tracks_mut().push(t);
        }
    }
    doc.tracks_mut().push(line(3, (1500, 500), (1900, 700), 10));
    let mut a = build::arc();
    a.set_layer(AL::Plane(3));
    a.set_cx(2200 * MIL);
    a.set_cy(600 * MIL);
    a.set_radius(100 * MIL);
    a.set_start_angle(0.0);
    a.set_end_angle(90.0);
    a.set_width(10 * MIL);
    doc.arcs_mut().push(a);
    let mut f = build::fill();
    f.set_layer(AL::Plane(3));
    f.set_x1(900 * MIL);
    f.set_y1(950 * MIL);
    f.set_x2(1500 * MIL);
    f.set_y2(1050 * MIL);
    f.set_rotation(30.0);
    doc.fills_mut().push(f);
    let ring: Vec<OutlineVertex> = rect(900, 1950, 1500, 2050).into_iter().map(|(x, y)| OutlineVertex { x: x * MIL, y: y * MIL, arc: None }).collect();
    doc.regions_mut().push(build::region(41, &PropRecord::from_pairs(&[("V7_LAYER", "PLANE3"), ("KIND", "1")]), &ring, false));
    for (net, x, y) in [(0, 600, 600), (1, 600, 800), (0, 2000, 2000), (1, 2000, 2200)] {
        let mut v = build::via();
        v.set_x(x * MIL);
        v.set_y(y * MIL);
        v.set_diameter(50 * MIL);
        v.set_hole(25 * MIL);
        v.set_layers(1, 32);
        v.set_net(Some(net));
        doc.vias_mut().push(v);
    }
    doc
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("coppercraft-planes-new-{}", std::process::id())).join(name);
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn read(dir: &Path, doc: &PcbDoc) -> Project {
    let src = dir.join("Board.PcbDoc");
    doc.to_compound().write(&src).unwrap();
    import(&src).unwrap().project
}

/// `p` as a new Altium file has its first board, what is said about it, and the board read again.
fn there_and_back(name: &str, p: &Project) -> (PcbDoc, Vec<String>, Project) {
    let (files, report) = render_new(p).unwrap();
    let doc = PcbDoc::from_bytes(&files.iter().find(|f| f.0.ends_with(".PcbDoc")).unwrap().1).unwrap();
    let back = read(&folder(name), &doc);
    (doc, report.warnings, back)
}

/// One plane: its name, Altium's number for it, its areas (the net, the corners of the box round
/// them and the pullback) and how many shapes cut it.
type Plane = (String, Option<u8>, Vec<(Option<String>, [Coord; 4])>, usize);

fn planes(b: &Board) -> Vec<Plane> {
    let on = |l: Layer| b.items.iter().filter(move |i| i.kind.layers()[0] == Some(l));
    let of = |l: Layer| {
        let pours: Vec<(&Item, &Pour)> = on(l).filter_map(|i| if let Kind::Pour(p) = &i.kind { Some((&**i, p)) } else { None }).collect();
        // The areas, where the file has them. An import that does not read them keeps them too,
        // without copper, beside a pour for all of the plane.
        let split = pours.iter().any(|(i, _)| i.origin.as_ref().is_some_and(|o| o.stream == "Polygons6"));
        let mut areas: Vec<_> = pours
            .iter()
            .filter(|(i, _)| !split || i.origin.as_ref().is_some_and(|o| o.stream == "Polygons6"))
            .map(|(_, p)| {
                let bx = coppercraft_model::geom::Polygon::new(p.outline.clone()).bbox();
                (p.net.map(|n| b.nets[n.0 as usize].name.clone()), [bx.min.x, bx.min.y, bx.max.x, bx.max.y].map(|v| i64::from(nm_to_units(v))))
            })
            .collect();
        areas.sort();
        (areas, on(l).filter(|i| matches!(i.kind, Kind::Region { kind: RegionKind::Cutout, .. })).count())
    };
    b.stack.layers.iter().filter(|l| l.kind == StackKind::Plane).map(|l| {
        let (areas, voids) = of(l.layer.unwrap());
        (l.name.clone(), l.altium, areas, voids)
    }).collect()
}

fn copper_at(b: &Board, plane: usize, p: Point) -> bool {
    let l = b.stack.layers.iter().filter(|l| l.kind == StackKind::Plane).nth(plane).unwrap().layer.unwrap();
    b.items.iter().any(|i| matches!(&i.kind, Kind::Pour(q) if q.layer == l && q.fill.iter().any(|f| f.contains(p))))
}

#[test]
fn an_internal_plane_is_a_plane_with_its_net_splits_and_voids() {
    let p = read(&folder("planes"), &original());
    let was = planes(&p.boards[0]);
    assert_eq!(was.iter().map(|p| (p.0.as_str(), p.1, p.2.len())).collect::<Vec<_>>(), [("Ground", Some(41), 1), ("Power", Some(39), 2)]);
    let (doc, said, back) = there_and_back("planes-back", &p);
    assert_eq!(planes(&back.boards[0]), was);
    assert_eq!(doc.copper_layers().iter().map(|l| l.id).collect::<Vec<_>>(), [1, 41, 5, 39, 32]);
    assert!(!said.iter().any(|w| w.contains("signal layer") || w.contains("PlaneConnect_Vias")), "{said:?}");
    let r = doc.board().unwrap();
    let key = |k: &str| r.get(k).unwrap_or_default();
    assert_eq!((key("PLANE3NETNAME"), key("PLANE1NETNAME"), key("PLANE2NETNAME")), ("GND".into(), "(Multiple Nets)".into(), "(No Net)".into()));
    assert_eq!([key("PLANE1PULLBACK.LAYER"), key("PLANE1PULLBACK"), key("PLANE2PULLBACK.LAYER"), key("PLANE2PULLBACK")], ["PLANE3", "20mil", "PLANE1", "30mil"]);
    assert!(doc.polygons().iter().all(|p| p.get("POLYGONTYPE").as_deref() == Some("Split Plane")));
    // The shapes that cut a plane are those Altium had: 4 lines round the island, one on its own, the arc.
    let free = |t: &&Track| (39..55).contains(&t.layer_id()) && t.polygon().is_none();
    assert_eq!(doc.fills().iter().filter(|f| f.layer_id() == 41).count(), 1);
    assert!(doc.tracks().iter().filter(free).count() >= 5);
    // The pullback along the edge is Altium's own, not a line someone drew.
    assert_eq!(doc.tracks().iter().filter(|t| t.main()[5..7] == [0xFE, 0xFF]).count(), 8);
    // The same copper in the same places.
    let (a, b) = (&p.boards[0], &back.boards[0]);
    for at in [(600, 300), (500, 500), (400, 700), (1200, 1000), (1700, 600), (1200, 2000), (2800, 2800), (25, 1000), (10, 10)] {
        for plane in 0..2 {
            let at = pt(nm(at.0), nm(at.1));
            assert_eq!(copper_at(a, plane, at), copper_at(b, plane, at), "plane {plane} at {at:?}");
        }
    }
    // Once more changes nothing.
    assert_eq!(planes(&there_and_back("planes-twice", &back).2.boards[0]), was);
}

/// Altium keeps the line along an edge of the board only when the outline has that edge, and the
/// last one is there only when the first vertex comes again.
#[test]
fn the_outline_of_a_new_board_is_closed() {
    let p = read(&folder("closed"), &original());
    let (doc, _, back) = there_and_back("closed-new", &p);
    let ring = doc.board_outline();
    assert_eq!(ring.len(), 5);
    assert_eq!((ring[0].x, ring[0].y), (ring[4].x, ring[4].y));
    assert_eq!(back.boards[0].outline, p.boards[0].outline);
}

/// The rows a current Altium reads the stack from say what the older keys say. Without them it
/// shows a plane of a new file with no net.
#[test]
fn the_newer_stack_keys_say_what_the_older_ones_do() {
    let dir = folder("stack-keys");
    let mut imported = read(&dir, &original());
    imported.boards[0].stack.layers.iter_mut().find(|l| l.name == "Ground").unwrap().name = "Masse \u{3a9}".into();
    let mut plain = imported.clone();
    let b = &mut plain.boards[0];
    b.items.clear();
    for (n, l) in b.stack.layers.iter_mut().filter(|l| matches!(l.kind, StackKind::Signal | StackKind::Plane)).enumerate() {
        (l.layer, l.kind, l.altium) = (Some(Layer::Copper(n as u8)), StackKind::Signal, None);
    }
    for (name, p) in [("planes", &imported), ("none", &plain)] {
        let (doc, _, back) = there_and_back(&format!("stack-{name}"), p);
        let b = doc.board().unwrap();
        let get = |k: String| b.get(&k);
        let rows: Vec<(usize, u32)> = (0..).map_while(|n| Some((n, get(format!("LAYER_V8_{n}LAYERID"))?.parse().unwrap()))).collect();
        let chain = coppercraft_altium::pcb::stack::Stack::older_copper(b);
        let copper: Vec<_> = rows.iter().filter(|r| matches!(r.1 >> 16, 0x0100 | 0x0101)).collect();
        assert_eq!(copper.iter().map(|r| AL::from_v7_id(r.1)).collect::<Vec<_>>(), chain, "{name}");
        for (i, (&&(n, _), l)) in copper.iter().zip(&chain).enumerate() {
            let old = format!("LAYER{}", l.id().unwrap());
            let mut same = vec![(n, "NAME", format!("{old}NAME")), (n, "COPTHICK", format!("{old}COPTHICK"))];
            if i + 1 < chain.len() {
                assert_eq!(rows[n + 1].1, 0x0104_0001 + i as u32, "{name}: one dielectric below each copper layer but the last");
                same.extend(["DIELTYPE", "DIELCONST", "DIELHEIGHT", "DIELMATERIAL"].map(|k| (n + 1, k, format!("{old}{k}"))));
            }
            for (n, new, old) in same {
                let v = get(format!("LAYER_V8_{n}{new}"));
                assert!(v.is_some() && v == get(old.clone()), "{name}: {new} of row {n} is {v:?}, {old} is not");
            }
            let plane = matches!(l, AL::Plane(_));
            assert_eq!((get(format!("LAYER_V8_{n}PULLBACKDISTANCE")).is_some(), get(format!("LAYER_V8_{n}COMPONENTPLACEMENT")).is_some()), (plane, !plane), "{name}");
        }
        for (id, old) in [(0x0103_000A, "TOP"), (0x0103_000B, "BOTTOM")] {
            let n = rows.iter().find(|r| r.1 == id).unwrap().0;
            for k in ["TYPE", "CONST", "HEIGHT", "MATERIAL"] {
                assert_eq!(get(format!("LAYER_V8_{n}DIEL{k}")), get(format!("{old}{k}")), "{name}");
            }
        }
        let stack = |p: &Project| p.boards[0].stack.layers.iter().filter(|l| l.kind != StackKind::Dielectric).map(|l| (l.layer, l.name.clone(), l.kind, nm_to_units(l.thickness))).collect::<Vec<_>>();
        assert_eq!(stack(&back), stack(p), "{name}");
    }
}

/// A plane of a board made here: its number is that of the layer, and its pours have no lines round
/// them. One with a track on it can only be a signal layer.
#[test]
fn a_plane_made_here_is_a_plane_unless_copper_is_drawn_on_it() {
    let mut p = read(&folder("made"), &original());
    let b = &mut p.boards[0];
    b.imported = 0;
    b.items.retain(|i| i.kind.layers()[0].is_none_or(|l| !matches!(l, Layer::Plane(_))));
    for (n, l) in (0..).zip(b.stack.layers.iter_mut().filter(|l| matches!(l.kind, StackKind::Signal | StackKind::Plane))) {
        (l.layer, l.altium) = (Some(Layer::Copper(n)), None);
    }
    let pour = |id, net, ring: Vec<At>| {
        let outline = ring.into_iter().map(|(x, y)| pt(nm(x), nm(y))).collect();
        let pour = Pour { name: format!("P{id}"), layer: Layer::Copper(3), outline, net: Some(coppercraft_model::pcb::NetId(net)), order: 0, remove_islands: false, settings: Default::default(), fill: Default::default(), poured: 0 };
        Item { id: Id(id), origin: None, net: Some(coppercraft_model::pcb::NetId(net)), kind: Kind::Pour(pour) }
    };
    b.items.push(pour(9001, 0, rect(0, 0, 3000, 3000)).into());
    b.items.push(pour(9002, 1, rect(400, 400, 1200, 1200)).into());
    let (doc, said, back) = there_and_back("made-back", &p);
    assert_eq!(doc.copper_layers().iter().map(|l| l.id).collect::<Vec<_>>(), [1, 39, 2, 40, 32]);
    let now = planes(&back.boards[0]);
    assert_eq!(now[1].2.iter().map(|a| a.0.as_deref()).collect::<Vec<_>>(), [Some("GND"), Some("VCC")]);
    assert!(doc.tracks().iter().filter(|t| t.layer_id() == 40 && t.polygon().is_none() && t.main()[5..7] != [0xFE, 0xFF]).count() >= 4, "a line round the island");
    assert!(said.iter().any(|w| w.contains("Ground") && w.contains("no pour")), "{said:?}");

    // Its vias join it directly, as they do here, by a rule before the others.
    assert!(said.iter().any(|w| w.contains("PlaneConnect_Vias")), "{said:?}");
    assert!(doc.vias().iter().all(|v| v.main()[31] == 2));
    let rule = back.boards[0].rules.iter().find(|r| r.name() == "PlaneConnect_Vias").unwrap();
    assert_eq!((rule.scope1(), rule.priority(), rule.get("PLANECONNECTSTYLE")), ("IsVia", 1, Some("Direct")));

    let track = Kind::Track { layer: Layer::Copper(3), a: pt(nm(2000), nm(100)), b: pt(nm(2500), nm(100)), width: nm(10) };
    p.boards[0].items.push(Item { id: Id(9003), origin: None, net: None, kind: track }.into());
    let (doc, said, _) = there_and_back("made-signal", &p);
    assert_eq!(doc.copper_layers().iter().map(|l| l.id).collect::<Vec<_>>(), [1, 39, 2, 3, 32]);
    assert!(said.iter().any(|w| w.contains("Power") && w.contains("signal layer") && w.contains("track")), "{said:?}");
    assert_eq!(doc.tracks().iter().filter(|t| t.layer_id() == 3).count(), 1, "the track is there");
}

/// One of each object on Altium's `layer`, all in the empty part of the board: a track, an arc, a
/// fill, a region, a text, and a track of a part.
fn drawn(doc: &mut PcbDoc, layer: AL, only: &str) {
    let has = |what: &str| only == what;
    if has("track") || has("part") {
        let mut t = line(1, (2000, 1500), (2500, 1500), 20);
        t.set_layer(layer);
        if has("part") {
            doc.components_mut().push(PropRecord::from_pairs(&[("SOURCEDESIGNATOR", "U1"), ("PATTERN", "P"), ("LAYER", "TOP"), ("X", "2000mil"), ("Y", "1500mil"), ("ROTATION", "0")]));
            t.set_component(Some(0));
        }
        doc.tracks_mut().push(t);
    }
    if has("arc") {
        let mut a = build::arc();
        a.set_layer(layer);
        a.set_cx(2200 * MIL);
        a.set_cy(1500 * MIL);
        a.set_radius(100 * MIL);
        a.set_start_angle(0.0);
        a.set_end_angle(90.0);
        a.set_width(20 * MIL);
        doc.arcs_mut().push(a);
    }
    if has("fill") {
        let mut f = build::fill();
        f.set_layer(layer);
        f.set_x1(2000 * MIL);
        f.set_y1(1450 * MIL);
        f.set_x2(2500 * MIL);
        f.set_y2(1550 * MIL);
        doc.fills_mut().push(f);
    }
    if has("region") {
        let ring: Vec<OutlineVertex> = rect(2000, 1450, 2500, 1550).into_iter().map(|(x, y)| OutlineVertex { x: x * MIL, y: y * MIL, arc: None }).collect();
        let name = if let AL::Plane(k) = layer { format!("PLANE{k}") } else { "MID4".into() };
        doc.regions_mut().push(build::region(layer.id().unwrap(), &PropRecord::from_pairs(&[("V7_LAYER", name.as_str())]), &ring, false));
    }
    if has("text") {
        let mut t = build::text("X", 0, None);
        t.set_layer(layer);
        t.set_x(2000 * MIL);
        t.set_y(1500 * MIL);
        doc.texts_mut().push(t);
    }
}

const DRAWN: [&str; 6] = ["track", "arc", "fill", "region", "text", "part"];

/// How many objects of the kind `what` file `doc` has on layer `id`, without Altium's own pullback.
fn count_on(doc: &PcbDoc, what: &str, id: u8) -> usize {
    match what {
        "arc" => doc.arcs().iter().filter(|a| a.layer_id() == id).count(),
        "fill" => doc.fills().iter().filter(|f| f.layer_id() == id).count(),
        "region" => doc.regions().iter().filter(|r| r.layer_id() == id && r.polygon().is_none()).count(),
        "text" => doc.texts().iter().filter(|t| t.layer_id() == id).count(),
        "part" => doc.tracks().iter().filter(|t| t.layer_id() == id && t.component().is_some()).count(),
        _ => doc.tracks().iter().filter(|t| t.layer_id() == id && t.polygon().is_none() && t.main()[5..7] != [0xFE, 0xFF]).count(),
    }
}

/// The signal layer of [`original`] with a `what` on it, made a plane of GND here.
fn made_plane(what: &str) -> (PathBuf, Project) {
    let mut doc = original();
    drawn(&mut doc, AL::Mid(4), what);
    let dir = folder(&format!("signal-{what}"));
    let mut p = read(&dir, &doc);
    let b = &mut p.boards[0];
    coppercraft_model::copper::set_plane(b, 2, true);
    let net = Some(coppercraft_model::pcb::NetId(0));
    let outline = rect(0, 0, 3000, 3000).into_iter().map(|(x, y)| pt(nm(x), nm(y))).collect();
    let pour = Pour { name: "GND".into(), layer: Layer::Copper(2), outline, net, order: 0, remove_islands: false, settings: Default::default(), fill: Default::default(), poured: 0 };
    b.items.push(Item { id: Id(9001), origin: None, net, kind: Kind::Pour(pour) }.into());
    (dir, p)
}

/// Copper Altium had on a signal layer stays copper when that layer is made a plane here: the layer
/// is written as a signal layer, and named.
#[test]
fn copper_from_altium_on_a_layer_made_a_plane_here_stays_copper() {
    let mut wrong = vec![];
    for what in DRAWN {
        let (_, p) = made_plane(what);
        let (doc, said, _) = there_and_back(&format!("signal-{what}-back"), &p);
        let mid = doc.copper_layers()[2].id;
        let named = said.iter().any(|w| w.contains("signal layer") && w.contains(if what == "part" { "track" } else { what }));
        if !(2..32).contains(&mid) || count_on(&doc, what, mid) != 1 || !named {
            wrong.push(format!("{what}: layer {mid}, {} there, {said:?}", count_on(&doc, what, mid)));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    // With nothing on it, it is a plane.
    let (doc, ..) = there_and_back("signal-none-back", &made_plane("none").1);
    assert!((39..55).contains(&doc.copper_layers()[2].id));
}

/// Over the originals the layer stays the signal layer it is there, with what is on it.
#[test]
fn a_layer_made_a_plane_here_stays_a_signal_layer_in_the_original() {
    for what in DRAWN {
        let (dir, p) = made_plane(what);
        let out = dir.join("out");
        let r = coppercraft_altium_import::writeback::export(&p, &dir.join("Board.PcbDoc"), &out).unwrap();
        let doc = PcbDoc::read(&out.join("Board.PcbDoc")).unwrap();
        assert_eq!(doc.copper_layers().iter().map(|l| l.id).collect::<Vec<_>>(), [1, 41, 5, 39, 32], "{what}");
        assert_eq!(count_on(&doc, what, 5), 1, "{what}");
        assert!(r.warnings.iter().any(|w| w.contains("kind (signal or plane)")), "{what}: {:?}", r.warnings);
    }
}

/// What cut a plane in Altium still does in a new file, also after the plane was a signal layer here
/// for a while. Texts and the objects of parts are drawn here as copper, which is said.
#[test]
fn voids_of_an_altium_plane_stay_voids() {
    for what in DRAWN {
        let mut doc = original();
        let was = count_on(&doc, what, 41);
        drawn(&mut doc, AL::Plane(3), what);
        let mut p = read(&folder(&format!("void-{what}")), &doc);
        for turned in [false, true] {
            if turned {
                coppercraft_model::copper::set_plane(&mut p.boards[0], 1, false);
                coppercraft_model::copper::set_plane(&mut p.boards[0], 1, true);
            }
            let (doc, said, back) = there_and_back(&format!("void-{what}-back"), &p);
            assert_eq!(doc.copper_layers().iter().map(|l| l.id).collect::<Vec<_>>(), [1, 41, 5, 39, 32], "{what}: {said:?}");
            // Lines and arcs are compared as cuts: an arc comes back as short lines.
            if matches!(what, "track" | "arc") {
                let at = if what == "arc" { pt(nm(2300), nm(1500)) } else { pt(nm(2250), nm(1500)) };
                assert!(!copper_at(&back.boards[0], 0, at) && copper_at(&back.boards[0], 0, pt(nm(2250), nm(1300))), "{what}");
            } else {
                assert_eq!(count_on(&doc, what, 41), was + 1, "{what}");
            }
            assert_eq!(said.iter().any(|w| w.contains("cut its copper in Altium")), matches!(what, "text" | "part"), "{what}: {said:?}");
        }
    }
}

/// A line moved from a signal layer onto an Altium plane is copper there, whatever file it is from.
#[test]
fn copper_moved_onto_an_altium_plane_stays_copper() {
    let mut doc = original();
    drawn(&mut doc, AL::Mid(4), "track");
    let mut p = read(&folder("moved"), &doc);
    let b = &mut p.boards[0];
    let plane = b.stack.layers.iter().find(|l| l.kind == StackKind::Plane).unwrap().layer.unwrap();
    let moved = b.items.iter_mut().find_map(|i| if let Kind::Track { layer, .. } = &mut i.kind { Some(layer) } else { None });
    *moved.unwrap() = plane;
    let (doc, said, _) = there_and_back("moved-back", &p);
    assert!((2..32).contains(&doc.copper_layers()[1].id));
    assert!(said.iter().any(|w| w.contains("Ground") && w.contains("signal layer") && w.contains("track")), "{said:?}");
}

/// An Altium plane made a signal layer here (#1093) is one in a new file: its voids are cutouts of
/// its polygon and no copper. Over the original it is refused.
#[test]
fn an_altium_plane_made_a_signal_layer_has_no_copper_in_its_voids() {
    for what in ["track", "arc", "fill", "region"] {
        let mut doc = original();
        drawn(&mut doc, AL::Plane(3), what);
        let dir = folder(&format!("reverse-{what}"));
        let mut p = read(&dir, &doc);
        coppercraft_model::copper::set_plane(&mut p.boards[0], 1, false);
        let e = coppercraft_altium_import::writeback::export(&p, &dir.join("Board.PcbDoc"), &dir.join("out")).unwrap_err().to_string();
        assert!(e.contains("Ground") && e.contains("signal layer"), "{e}");
        let (doc, _, back) = there_and_back(&format!("reverse-{what}-back"), &p);
        let mid = doc.copper_layers()[1].id;
        assert!((2..32).contains(&mid), "{what}: {mid}");
        assert_eq!(doc.tracks().iter().filter(|t| t.layer_id() == mid).count() + doc.arcs().iter().filter(|t| t.layer_id() == mid).count() + doc.fills().iter().filter(|t| t.layer_id() == mid).count(), 0, "{what}");
        let at = if what == "arc" { pt(nm(2300), nm(1500)) } else { pt(nm(2250), nm(1500)) };
        let b = &back.boards[0];
        let l = b.stack.layers.iter().find(|l| l.name == "Ground").unwrap().layer.unwrap();
        let cut = |i: &Item| matches!(&i.kind, Kind::Region { layer, polygon, kind: RegionKind::Cutout } if *layer == l && polygon.contains(at));
        assert!(b.items.iter().any(|i| cut(i)), "{what}: the void is still there");
        assert!(!b.items.iter().any(|i| matches!(&i.kind, Kind::Pour(q) if q.layer == l && q.fill.iter().any(|f| f.contains(at)))), "{what}");
    }
}

/// On real boards: the planes, their areas and voids are the same after a new file as before it.
#[test]
fn corpus_planes_come_back() {
    for (n, src) in coppercraft_altium::corpus_files(&["PcbDoc"]).into_iter().enumerate() {
        let p = import(&src).unwrap().project;
        let (_, _, back) = there_and_back(&format!("corpus{n}"), &p);
        let (was, now) = (planes(&p.boards[0]), planes(&back.boards[0]));
        let count = |p: &[Plane]| (p.len(), p.iter().map(|p| p.2.len()).sum::<usize>(), p.iter().map(|p| p.3).sum::<usize>());
        println!("  board {n}: planes, areas and voids {:?} and {:?}", count(&was), count(&now));
        assert!(was == now, "the planes of board {n} differ");
    }
}
