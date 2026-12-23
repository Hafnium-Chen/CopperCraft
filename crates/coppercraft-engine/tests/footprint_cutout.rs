//! A board cutout held by a footprint is a board edge like any other.

use coppercraft_engine::Session;
use coppercraft_model::geom::{Polygon, mm, pt};
use coppercraft_model::pcb::{self, Item, Layer, RegionKind};
use serde_json::json;

#[test]
fn copper_near_a_footprints_cutout_is_an_edge_violation() {
    let mut s = coppercraft_engine::session();
    s.run("pcb.board.add", json!({"name": "T"})).unwrap();
    s.run("pcb.outline.rect", json!({"board": 0, "a": [0, 0], "b": ["30mm", "20mm"]})).unwrap();
    s.run("pcb.place.footprint", json!({"part": "RES-0603", "at": ["5mm", "10mm"], "designator": "U1"})).unwrap();
    let id = s.project.new_id();
    // A track 0.1 mm beside a 4 mm square cutout at x = 15 mm.
    let track = pcb::Kind::Track { layer: Layer::Copper(0), a: pt(mm(14.8), mm(8.0)), b: pt(mm(14.8), mm(12.0)), width: mm(0.2) };
    s.project.boards[0].items.push(Item { id, origin: None, net: None, kind: track }.into());
    let edges = |s: &mut Session| {
        let v = s.run("pcb.drc", json!({"board": 0})).unwrap();
        v["violations"].as_array().unwrap().iter().filter(|v| v["kind"] == "edge_clearance").count()
    };
    assert_eq!(edges(&mut s), 0);
    // The footprint sits at (5, 10), so the cutout is given relative to it.
    let outline = vec![pt(mm(10.0), mm(-2.0)), pt(mm(14.0), mm(-2.0)), pt(mm(14.0), mm(2.0)), pt(mm(10.0), mm(2.0))];
    let kind = pcb::Kind::Region { layer: Layer::MultiLayer, polygon: Polygon { outline, holes: vec![] }, kind: RegionKind::BoardCutout };
    let id = s.project.new_id();
    s.project.boards[0].components[0].footprint.items.push(Item { id, origin: None, net: None, kind });
    assert_eq!(edges(&mut s), 1);
}
