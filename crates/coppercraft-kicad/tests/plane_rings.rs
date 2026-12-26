//! Our planes clear each hole from its edge and have no pads on them. KiCad must get no pad on a
//! plane its hole does not join, nor where the ring reaches over the edge of its split: it could
//! touch the plane.

mod common;
use common::*;
use coppercraft_kicad::sexpr::{self, Node};
use coppercraft_model::geom::{BoardPlacement, Placement, Point, mm, pt};
use coppercraft_model::pcb::{self, Board, Edge, Footprint, Hole, Kind, Layer, Net, NetId, Pad, PadShape, Pour, PourConnect, StackKind, StackLayer, Via};
use coppercraft_model::{Id, Project};

const TOP: Layer = Layer::Copper(0);
const INNER: Layer = Layer::Copper(1);
const BOTTOM: Layer = Layer::Copper(2);
const GND: Option<NetId> = Some(NetId(0));
const SIG: Option<NetId> = Some(NetId(1));
const V3: Option<NetId> = Some(NetId(2));

fn item(id: u64, net: Option<NetId>, kind: Kind) -> pcb::Item {
    pcb::Item { id: Id(id), origin: None, net, kind }
}

fn square(x: f64, y: f64, w: f64, h: f64) -> Vec<Point> {
    [(x, y), (x + w, y), (x + w, y + h), (x, y + h)].map(|(x, y)| pt(mm(x), mm(y))).to_vec()
}

fn pad(id: u64, name: &str, net: Option<NetId>, x: f64, y: f64, ring: f64) -> pcb::Item {
    let hole = Some(Hole { diameter: mm(1.0), slot: None, plated: true });
    let size = mm(1.0 + 2.0 * ring);
    item(id, None, Kind::Pad(Pad { name: name.into(), at: pt(mm(x), mm(y)), angle: 0.0, layer: Layer::MultiLayer, shape: PadShape::Round, size: pt(size, size), bottom: None, mid: None, expansion: Default::default(), hole, net }))
}

fn via(id: u64, net: Option<NetId>, x: f64, y: f64, from: Layer, to: Layer) -> pcb::Item {
    item(id, net, Kind::Via(Via { at: pt(mm(x), mm(y)), diameter: mm(1.0), hole: mm(0.4), from, to, mask: Default::default() }))
}

fn pour(id: u64, name: &str, layer: Layer, net: Option<NetId>, outline: Vec<Point>, gap: Option<f64>, joins: Option<PourConnect>) -> pcb::Item {
    let settings = pcb::PourSettings { clearance: gap.map(mm), pads: joins, vias: joins, ..Default::default() };
    item(id, None, Kind::Pour(Pour { name: name.into(), layer, outline, net, order: id as u32, remove_islands: false, settings, fill: Default::default(), poured: 0 }))
}

/// Top, a GND plane that clears holes by 0.2 mm and has a 3V3 split, a signal layer with a GND
/// pour, a GND plane that clears them by the default 20 mil, and the bottom. Without `planes` the
/// two are signal layers.
fn board(planes: bool) -> Board {
    let (p1, p2, kind) = if planes { (Layer::Plane(1), Layer::Plane(2), StackKind::Plane) } else { (Layer::Copper(3), Layer::Copper(4), StackKind::Signal) };
    let layer = |l, name: &str, kind| StackLayer { layer: Some(l), name: name.into(), kind, thickness: mm(0.035), material: String::new(), dielectric_constant: None, ply: None, altium: None };
    let mut b = Board { id: Id(50), name: "Main".into(), ..Default::default() };
    b.stack.layers = vec![layer(TOP, "Top", StackKind::Signal), layer(p1, "P1", kind), layer(INNER, "In", StackKind::Signal), layer(p2, "P2", kind), layer(BOTTOM, "Bottom", StackKind::Signal)];
    b.nets = ["GND", "SIG", "3V3"].map(|n| Net { name: n.into() }).to_vec();
    let edge = square(0.0, 0.0, 60.0, 40.0);
    b.outline = (0..4).map(|k| Edge::Line { a: edge[k], b: edge[(k + 1) % 4] }).collect();
    let inside = || square(1.0, 1.0, 58.0, 38.0);
    b.items = [
        pour(200, "p1", p1, GND, inside(), Some(0.2), None),
        pour(201, "split", p1, V3, square(35.0, 5.0, 20.0, 30.0), Some(0.2), None),
        pour(202, "p2", p2, GND, inside(), None, None),
        pour(203, "in", INNER, GND, inside(), Some(0.2), None),
        // Free pads: another net with a small ring and a big one, no net, the plane's net, and each
        // of the two nets in the split.
        pad(1, "1", SIG, 5.0, 10.0, 0.3),
        pad(2, "1", SIG, 10.0, 10.0, 1.0),
        pad(3, "1", None, 15.0, 10.0, 0.3),
        pad(4, "1", GND, 20.0, 10.0, 0.3),
        pad(5, "1", V3, 40.0, 10.0, 0.3),
        pad(6, "1", GND, 45.0, 10.0, 0.3),
        via(7, SIG, 5.0, 20.0, TOP, BOTTOM),
        via(8, GND, 10.0, 20.0, TOP, BOTTOM),
        via(9, V3, 40.0, 20.0, TOP, BOTTOM),
        via(10, SIG, 15.0, 20.0, TOP, INNER),
        // In the split, but its ring reaches over the split's edge.
        pad(11, "1", V3, 35.8, 25.0, 0.6),
    ].map(Into::into).to_vec();
    // Two pads of one name, on nets of their own.
    let footprint = Footprint { name: "T".into(), description: String::new(), items: vec![pad(0, "S", SIG, 0.0, 0.0, 0.3), pad(0, "S", GND, 4.0, 0.0, 0.3)], bodies: vec![] };
    let placement = BoardPlacement::from_xf(Placement { at: pt(mm(10.0), mm(30.0)), rotation: 90.0, mirror: true });
    b.components.push(pcb::Component { id: Id(100), origin: None, part: Default::default(), designator: "J1".into(), placement, footprint, params: vec![], unique_id: "j1".into(), locked: false }.into());
    b
}

fn write(b: Board, tag: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let mut p = Project::new("rings");
    p.boards = vec![b.into()];
    coppercraft_pour::repour_all(&mut p.boards[0]).unwrap();
    let dir = temp_dir(tag);
    let f = coppercraft_kicad::write_project(&p, &dir, "rings").unwrap();
    (dir, f.boards[0].clone())
}

/// The inner layers each pad and via keeps its ring on, `None` for all of them, in board order.
fn rings(b: Board) -> Vec<Option<Vec<String>>> {
    let (dir, file) = write(b, "rings");
    let root = sexpr::parse(&std::fs::read_to_string(file).unwrap()).unwrap();
    std::fs::remove_dir_all(dir).ok();
    let kept = |n: &Node| n.find("zone_layer_connections").map(|k| (0..).map_while(|i| k.arg(i)).map(String::from).collect());
    let pads = root.find_all("footprint").flat_map(|f| f.find_all("pad").map(kept).collect::<Vec<_>>());
    pads.chain(root.find_all("via").map(kept)).collect()
}

#[test]
fn a_pad_or_via_has_no_ring_on_a_plane_it_does_not_join() {
    let on = |l: &[&str]| Some(l.iter().map(|l| l.to_string()).collect::<Vec<_>>());
    let all = || on(&["In1.Cu", "In2.Cu", "In3.Cu"]);
    let want = [
        on(&["In2.Cu"]), all(), // the part's
        on(&["In2.Cu"]), on(&["In2.Cu"]), on(&["In2.Cu"]), all(), on(&["In1.Cu", "In2.Cu"]), on(&["In2.Cu", "In3.Cu"]), on(&["In2.Cu"]),
        on(&["In2.Cu"]), None, on(&["In1.Cu", "In2.Cu"]), on(&["In2.Cu", "In3.Cu"]),
    ];
    assert_eq!(rings(board(true)), want);
    assert!(rings(board(false)).iter().all(Option::is_none), "a board without planes changed");
}

#[test]
fn a_ring_goes_where_the_plane_is_told_not_to_join() {
    let mut b = board(true);
    b.items[2] = pour(202, "p2", Layer::Plane(2), GND, square(1.0, 1.0, 58.0, 38.0), None, Some(PourConnect::None)).into();
    // All but the last: that via stops above the plane.
    let kept = rings(b);
    assert!(kept[..12].iter().all(|k| k.as_ref().is_some_and(|k| !k.contains(&"In3.Cu".to_string()))), "{kept:?}");
}

/// KiCad's faults about copper that touches or does not, each its kind and the things it is between.
fn faults(cli: &std::path::Path, dir: &std::path::Path, board: &std::path::Path, refill: bool) -> Vec<(String, String)> {
    let out = dir.join("drc.json");
    let mut args = vec!["pcb", "drc", "--format", "json", "-o", out.to_str().unwrap()];
    if refill {
        args.push("--refill-zones");
    }
    args.push(board.to_str().unwrap());
    let o = run(cli, &args);
    let text = std::fs::read_to_string(&out).unwrap_or_else(|_| panic!("{}", out_text(&o)));
    let report: serde_json::Value = serde_json::from_str(&text).unwrap();
    let all = ["violations", "unconnected_items"].into_iter().flat_map(|k| report[k].as_array().unwrap());
    let between = |v: &serde_json::Value| v["items"].as_array().unwrap().iter().map(|i| i["description"].as_str().unwrap()).collect::<Vec<_>>().join(" / ");
    all.map(|v| (v["type"].as_str().unwrap().to_string(), between(v))).filter(|(t, _)| ["shorting_items", "clearance", "unconnected_items", "lib_footprint_mismatch"].contains(&t.as_str())).collect()
}

#[test]
fn kicad_finds_no_short_before_or_after_a_refill() {
    let Some(cli) = kicad_cli() else {
        eprintln!("kicad-cli not found, skipping");
        return;
    };
    let (dir, file) = write(board(true), "rings-drc");
    // The SIG pads and vias have no tracks. Until a refill KiCad does not see that the barrel of the
    // pad at the split's edge joins the split.
    for (refill, edge) in [(false, 1), (true, 0)] {
        let faults = faults(&cli, &dir, &file, refill);
        assert!(faults.iter().all(|(t, _)| t == "unconnected_items"), "refill {refill}: {faults:#?}");
        let (sig, other): (Vec<_>, Vec<_>) = faults.iter().partition(|(_, w)| w.contains("[SIG]"));
        assert_eq!((sig.len(), other.len()), (4, edge), "refill {refill}: {faults:#?}");
    }
    std::fs::remove_dir_all(dir).ok();
}
