use super::*;
use coppercraft_geom::{pt, segment_distance};
use coppercraft_model::pcb::{Item, NetId, Pour};
use crate::flat::Geo;

fn led() -> Board {
    let mut s = coppercraft_engine::Session::default();
    s.run_script(&serde_json::from_str(include_str!("../../../examples/led-board/design.json")).unwrap()).unwrap();
    s.project.boards[0].clone()
}

fn next_id(b: &Board) -> Id {
    Id(b.items.iter().map(|i| i.id.0).chain(b.components.iter().map(|c| c.id.0)).max().unwrap_or(0) + 1)
}

fn add_pour(b: &mut Board, layer: Layer, net: Option<NetId>, a: Point, c: Point) -> Id {
    let id = next_id(b);
    let outline = vec![a, pt(c.x, a.y), c, pt(a.x, c.y)];
    b.items.push(Item { id, origin: None, net: None, kind: Kind::Pour(Pour { name: "P".into(), layer, outline, net, order: 0, remove_islands: true, settings: Default::default(), fill: vec![], poured: 0 }) });
    id
}

fn track(b: &mut Board, layer: Layer, net: Option<NetId>, a: Point, c: Point, width: Coord) {
    let id = next_id(b);
    b.items.push(Item { id, origin: None, net, kind: Kind::Track { layer, a, b: c, width } });
}

fn fill_of(b: &Board, id: Id) -> &[Polygon] {
    match &b.items.iter().find(|i| i.id == id).unwrap().kind {
        Kind::Pour(p) => &p.fill,
        _ => unreachable!(),
    }
}

fn inside(fill: &[Polygon], p: Point) -> bool {
    fill.iter().any(|g| g.contains(p))
}

fn edges(fill: &[Polygon]) -> Vec<(Point, Point)> {
    let mut v = vec![];
    for g in fill {
        for r in std::iter::once(&g.outline).chain(&g.holes) {
            for i in 0..r.len() {
                v.push((r[i], r[(i + 1) % r.len()]));
            }
        }
    }
    v
}

/// Edge-to-edge gap between the fill and a copper object, or a negative value when they overlap.
fn gap(fill: &[Polygon], c: &Cu) -> f64 {
    let fe = edges(fill);
    let (segs, r, probe): (Vec<(Point, Point)>, f64, Point) = match &c.geo {
        Geo::Cap(a, b, r) => (vec![(*a, *b)], *r, *a),
        Geo::Poly(rings) => {
            let o = &rings[0];
            ((0..o.len()).map(|i| (o[i], o[(i + 1) % o.len()])).collect(), 0.0, o[0])
        }
    };
    if inside(fill, probe) {
        return -1.0;
    }
    let mut best = f64::INFINITY;
    for &(a, b) in &segs {
        for &(c, d) in &fe {
            best = best.min(segment_distance(a, b, c, d));
        }
    }
    best - r
}

fn area(fill: &[Polygon]) -> f64 {
    fill.iter().map(Polygon::area).sum()
}

#[test]
fn gnd_pour_on_led_board() {
    let mut b = led();
    let gnd = b.net("GND").unwrap();
    let vin = b.net("VIN").unwrap();
    let layers = flat::copper_layers(&b);
    let bottom = *layers.last().unwrap();
    let id = add_pour(&mut b, bottom, Some(gnd), pt(mm(-1.0), mm(-1.0)), pt(mm(26.0), mm(16.0)));
    // A VIN ring on the bottom fences in a patch of fill with no GND copper: an island.
    let (x0, y0, x1, y1) = (mm(14.0), mm(11.0), mm(18.0), mm(14.0));
    let corners = [pt(x0, y0), pt(x1, y0), pt(x1, y1), pt(x0, y1)];
    for i in 0..4 {
        track(&mut b, bottom, Some(vin), corners[i], corners[(i + 1) % 4], mm(0.3));
    }
    let island = pt(mm(16.0), mm(12.5));

    let s = Settings::from_board(&b);
    repour_all_with(&mut b, &s).unwrap();
    let fill = fill_of(&b, id).to_vec();
    assert!(!fill.is_empty());
    assert!(!inside(&fill, island), "the fenced-in island is removed");

    // No fill within clearance of other-net copper, and none outside the board edge clearance.
    let pos = layers.len() - 1;
    let cu: Vec<Cu> = flat::flatten(&b, s.tolerance).into_iter().filter(|c| c.layer == pos && !matches!(b.items.get(c.item.unwrap_or(usize::MAX)).map(|i| &i.kind), Some(Kind::Pour(_)))).collect();
    let mut others = 0;
    for c in cu.iter().filter(|c| c.net != Some(gnd) || matches!(c.role, Role::Hole(false))) {
        others += 1;
        let g = gap(&fill, c);
        assert!(g >= s.clearance as f64 - 1.0, "fill {g} nm from other-net copper");
    }
    assert!(others >= 4, "VIN ring and J1's other pad are obstacles");
    for (a, c) in edges(&fill) {
        for p in [a, c] {
            assert!(p.x >= s.edge_clearance - 1 && p.x <= mm(25.0) - s.edge_clearance + 1, "{p:?}");
            assert!(p.y >= s.edge_clearance - 1 && p.y <= mm(15.0) - s.edge_clearance + 1, "{p:?}");
        }
    }

    // GND pads on the bottom get spokes across an air gap; the diagonals stay clear.
    let Connect::Relief { air_gap, .. } = s.pads else { panic!("default is relief") };
    let pads: Vec<&Cu> = cu.iter().filter(|c| c.role == Role::Pad && c.net == Some(gnd)).collect();
    assert!(!pads.is_empty(), "the LED board has a GND through-hole pad");
    for p in &pads {
        let mut spokes = 0;
        for k in 0..4 {
            let a = (p.angle + 90.0 * k as f64).to_radians();
            let d = (a.cos(), a.sin());
            let at = p.geo.reach(p.at, d) + air_gap as f64 / 2.0;
            if inside(&fill, pt(p.at.x + (d.0 * at) as Coord, p.at.y + (d.1 * at) as Coord)) {
                spokes += 1;
            }
            let a = a + std::f64::consts::FRAC_PI_4;
            let d = (a.cos(), a.sin());
            let at = p.geo.reach(p.at, d) + air_gap as f64 / 2.0;
            assert!(!inside(&fill, pt(p.at.x + (d.0 * at) as Coord, p.at.y + (d.1 * at) as Coord)), "air gap on the diagonal");
        }
        assert!(spokes >= 2, "pad at {:?} has {spokes} spokes", p.at);
    }

    // Roughly the board less its obstacles.
    let board_area = to_mm2(mm(25.0) as f64 * mm(15.0) as f64);
    let a = to_mm2(area(&fill));
    assert!(a > 0.75 * board_area && a < board_area, "fill {a:.1} mm2 of {board_area:.1} mm2");

    // The board still passes DRC with the fill in place.
    let v = coppercraft_drc::check(&b);
    let bad: Vec<_> = v.iter().filter(|v| matches!(v.kind, coppercraft_drc::Kind::Clearance | coppercraft_drc::Kind::Short | coppercraft_drc::Kind::EdgeClearance)).map(|v| &v.message).collect();
    assert!(bad.is_empty(), "{bad:#?}");

    // The gerber copper carries the fill as regions.
    let files = coppercraft_gerber::render(&b, &coppercraft_gerber::Options::default());
    let bcu = files.iter().find(|f| f.0.ends_with("B_Cu.gbr")).unwrap();
    assert!(bcu.1.contains("G36"));

    // With island removal off, the fenced patch is filled.
    let mut b2 = b.clone();
    let keep = Settings { remove_islands: false, ..s.clone() };
    repour(&mut b2, id, &keep).unwrap();
    assert!(inside(fill_of(&b2, id), island));
}

fn to_mm2(nm2: f64) -> f64 {
    nm2 / 1e12
}

fn plain() -> Board {
    Board { nets: vec![coppercraft_model::pcb::Net { name: "A".into() }, coppercraft_model::pcb::Net { name: "B".into() }], ..Default::default() }
}

#[test]
fn narrow_sliver_is_removed() {
    // A pour 10 x 10 mm on net A with a B track running 0.4 mm inside its top edge: the strip
    // left above the track's clearance is 0.4 - 0.1 - 0.254 = 0.046 mm, under the minimum width.
    let mut b = plain();
    let id = add_pour(&mut b, Layer::Copper(0), Some(NetId(0)), pt(0, 0), pt(mm(10.0), mm(10.0)));
    track(&mut b, Layer::Copper(0), Some(NetId(1)), pt(mm(-1.0), mm(9.6)), pt(mm(11.0), mm(9.6)), mm(0.2));
    track(&mut b, Layer::Copper(0), Some(NetId(0)), pt(mm(5.0), mm(2.0)), pt(mm(5.0), mm(3.0)), mm(0.2));
    let s = Settings::default();
    let fill = pour(&b, id, &s).unwrap();
    assert_eq!(fill.len(), 1, "only the main body is left");
    assert!(!inside(&fill, pt(mm(5.0), mm(9.98))));
    assert!(inside(&fill, pt(mm(5.0), mm(5.0))));
    let raw = pour(&b, id, &Settings { min_width: 0, remove_islands: false, ..s }).unwrap();
    assert!(inside(&raw, pt(mm(5.0), mm(9.98))), "without neck removal the sliver stays");
}

#[test]
fn earlier_pour_is_an_obstacle_and_errors_name_the_fix() {
    let mut b = plain();
    let first = add_pour(&mut b, Layer::Copper(0), Some(NetId(1)), pt(0, 0), pt(mm(5.0), mm(5.0)));
    let second = add_pour(&mut b, Layer::Copper(0), Some(NetId(0)), pt(0, 0), pt(mm(10.0), mm(10.0)));
    if let Kind::Pour(p) = &mut b.items[1].kind {
        p.order = 1;
        p.remove_islands = false;
    }
    if let Kind::Pour(p) = &mut b.items[0].kind {
        p.remove_islands = false;
    }
    repour_all(&mut b).unwrap();
    let (f1, f2) = (fill_of(&b, first).to_vec(), fill_of(&b, second).to_vec());
    assert!(inside(&f1, pt(mm(2.0), mm(2.0))) && !inside(&f2, pt(mm(2.0), mm(2.0))));
    assert!(inside(&f2, pt(mm(8.0), mm(8.0))));
    assert!(!inside(&f2, pt(mm(5.1), mm(2.0))), "clearance around the first pour");
    assert_eq!(pour(&b, Id(999), &Settings::default()), Err(Error::NoPour(Id(999))));
}

/// Set `COPPERCRAFT_POUR_SVG=path` to draw the LED board's bottom GND pour for a visual check.
#[test]
fn svg_dump() {
    let Ok(path) = std::env::var("COPPERCRAFT_POUR_SVG") else { return };
    let mut b = led();
    let gnd = b.net("GND");
    let bottom = *flat::copper_layers(&b).last().unwrap();
    let id = add_pour(&mut b, bottom, gnd, pt(mm(-1.0), mm(-1.0)), pt(mm(26.0), mm(16.0)));
    repour_all(&mut b).unwrap();
    let cu = flat::flatten(&b, 5000);
    let y = |v: Coord| (mm(15.0) - v) as f64 / 1e4;
    let mut svg = String::from("<svg xmlns='http://www.w3.org/2000/svg' viewBox='-10 -10 2520 1520' width='1260' height='760'><rect x='-10' y='-10' width='2520' height='1520' fill='#111'/>");
    for g in fill_of(&b, id) {
        svg += "<path fill='#3a6' fill-rule='evenodd' d='";
        for r in std::iter::once(&g.outline).chain(&g.holes) {
            for (i, p) in r.iter().enumerate() {
                svg += &format!("{}{:.1},{:.1} ", if i == 0 { "M" } else { "L" }, p.x as f64 / 1e4, y(p.y));
            }
            svg += "Z ";
        }
        svg += "'/>";
    }
    for c in cu.iter().filter(|c| c.layer == 1 && c.item.is_none_or(|i| !matches!(b.items[i].kind, Kind::Pour(_)))) {
        let col = if c.net == gnd { "#fc4" } else { "#e44" };
        match &c.geo {
            Geo::Cap(a, e, r) => svg += &format!("<line x1='{:.1}' y1='{:.1}' x2='{:.1}' y2='{:.1}' stroke='{col}' stroke-width='{:.1}' stroke-linecap='round' opacity='0.8'/>", a.x as f64 / 1e4, y(a.y), e.x as f64 / 1e4, y(e.y), 2.0 * r / 1e4),
            Geo::Poly(rs) => svg += &format!("<polygon fill='{col}' opacity='0.8' points='{}'/>", rs[0].iter().map(|p| format!("{:.1},{:.1}", p.x as f64 / 1e4, y(p.y))).collect::<Vec<_>>().join(" ")),
        }
    }
    svg += "</svg>";
    std::fs::write(path, svg).unwrap();
}

/// A plane has no pads: a via of another net clears an antipad of the hole plus the clearance on
/// each side, with no copper ring left inside it, and a via of the plane's net joins through a
/// thermal relief whose air gap starts 20 mil from the hole. The board has no PlaneClearance or
/// PlaneConnect rules, so this is also Altium's fallback: 20 mil expansion, 10 mil air gap.
#[test]
fn a_plane_clears_whole_antipads_and_relieves_its_own_holes() {
    use coppercraft_model::pcb::{LayerStack, StackKind, StackLayer, Via};
    let sl = |layer, kind| StackLayer { layer: Some(layer), name: format!("{layer:?}"), kind, thickness: 35_000, material: String::new(), dielectric_constant: None };
    let mut b = plain();
    b.stack = LayerStack { layers: vec![sl(Layer::Copper(0), StackKind::Signal), sl(Layer::Plane(0), StackKind::Plane), sl(Layer::Copper(2), StackKind::Signal)] };
    let id = add_pour(&mut b, Layer::Plane(0), Some(NetId(0)), pt(0, 0), pt(mm(10.0), mm(10.0)));
    if let Kind::Pour(p) = &mut b.items[0].kind {
        p.remove_islands = false;
    }
    for (at, net) in [(pt(mm(3.0), mm(5.0)), 1), (pt(mm(7.0), mm(5.0)), 0)] {
        let id = next_id(&b);
        let v = Via { at, diameter: mm(0.6), hole: mm(0.3), from: Layer::Copper(0), to: Layer::Copper(2) };
        b.items.push(Item { id, origin: None, net: Some(NetId(net)), kind: Kind::Via(v) });
    }
    let s = Settings { min_width: 0, ..Settings::default() };
    let fill = pour(&b, id, &s).unwrap();
    // Antipad radius 0.15 + 0.254 = 0.404 mm: no via ring at 0.2 mm, copper again at 0.45 mm.
    assert!(!inside(&fill, pt(mm(3.0), mm(5.0))) && !inside(&fill, pt(mm(3.2), mm(5.0))), "no pad ring on a plane");
    assert!(!inside(&fill, pt(mm(3.38), mm(5.0))));
    assert!(inside(&fill, pt(mm(3.45), mm(5.0))), "the antipad is measured from the hole");
    // Relief: copper to 0.15 + 0.508 = 0.658 mm, then a 0.254 mm air gap, spokes at 45 degrees.
    assert!(inside(&fill, pt(mm(7.0) + mm(0.5), mm(5.0))), "the hole's own copper stays");
    assert!(!inside(&fill, pt(mm(7.0) + mm(0.78), mm(5.0))), "the air gap");
    assert!(inside(&fill, pt(mm(7.0) + mm(0.55), mm(5.0) + mm(0.55))), "a spoke");
    assert!(inside(&fill, pt(mm(7.0) + mm(1.0), mm(5.0))));
}

/// Two reliefs close together: each one's air gap cuts through the other's copper, as Altium's
/// negative plane images them.
#[test]
fn a_relief_gap_cuts_a_neighbouring_relief() {
    use coppercraft_model::pcb::{LayerStack, StackKind, StackLayer, Via};
    let sl = |layer, kind| StackLayer { layer: Some(layer), name: format!("{layer:?}"), kind, thickness: 35_000, material: String::new(), dielectric_constant: None };
    let mut b = plain();
    b.stack = LayerStack { layers: vec![sl(Layer::Copper(0), StackKind::Signal), sl(Layer::Plane(0), StackKind::Plane), sl(Layer::Copper(2), StackKind::Signal)] };
    let id = add_pour(&mut b, Layer::Plane(0), Some(NetId(0)), pt(0, 0), pt(mm(10.0), mm(10.0)));
    for x in [mm(4.0), mm(5.0)] {
        let id = next_id(&b);
        let v = Via { at: pt(x, mm(5.0)), diameter: mm(0.6), hole: mm(0.3), from: Layer::Copper(0), to: Layer::Copper(2) };
        b.items.push(Item { id, origin: None, net: Some(NetId(0)), kind: Kind::Via(v) });
    }
    let fill = pour(&b, id, &Settings { min_width: 0, ..Settings::default() }).unwrap();
    // 0.85 mm from the first via is in its air gap (0.658 to 0.912 mm), and 0.15 mm from the second.
    assert!(!inside(&fill, pt(mm(4.85), mm(5.0))), "the first via's gap clears the second's copper");
    assert!(inside(&fill, pt(mm(5.0) + mm(0.5), mm(5.0))), "the second via keeps its own copper away from the first");
}

/// Altium splits a plane with polygons on its layer: a hole in a split joins by the split's net,
/// even when the plane itself has none.
#[test]
fn a_hole_in_a_split_of_a_plane_joins_by_the_split_net() {
    use coppercraft_model::pcb::{LayerStack, StackKind, StackLayer, Via};
    let sl = |layer, kind| StackLayer { layer: Some(layer), name: format!("{layer:?}"), kind, thickness: 35_000, material: String::new(), dielectric_constant: None };
    let mut b = plain();
    b.stack = LayerStack { layers: vec![sl(Layer::Copper(0), StackKind::Signal), sl(Layer::Plane(0), StackKind::Plane), sl(Layer::Copper(2), StackKind::Signal)] };
    let id = add_pour(&mut b, Layer::Plane(0), None, pt(0, 0), pt(mm(10.0), mm(10.0)));
    add_pour(&mut b, Layer::Plane(0), Some(NetId(0)), pt(mm(5.0), 0), pt(mm(10.0), mm(10.0)));
    for (at, net) in [(pt(mm(3.0), mm(5.0)), 0), (pt(mm(7.0), mm(5.0)), 0)] {
        let id = next_id(&b);
        let v = Via { at, diameter: mm(0.6), hole: mm(0.3), from: Layer::Copper(0), to: Layer::Copper(2) };
        b.items.push(Item { id, origin: None, net: Some(NetId(net)), kind: Kind::Via(v) });
    }
    let fill = pour(&b, id, &Settings { min_width: 0, ..Settings::default() }).unwrap();
    assert!(!inside(&fill, pt(mm(3.0) + mm(0.5), mm(5.0))), "outside the split the netless plane clears the via");
    assert!(inside(&fill, pt(mm(7.0) + mm(0.5), mm(5.0))) && !inside(&fill, pt(mm(7.0) + mm(0.78), mm(5.0))), "inside it the via is relieved");
}
