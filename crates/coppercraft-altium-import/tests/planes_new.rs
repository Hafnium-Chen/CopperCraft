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
