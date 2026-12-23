//! A drilled hole is in copper's way even where its pad does not cover it.

use coppercraft_engine::Session;
use coppercraft_model::geom::{mm, pt};
use coppercraft_model::pcb::{self, Item, Layer, Net, NetId};
use serde_json::json;

/// One 2 mm pad with a 1 mm hole on net A, edited by `edit`, and a net B track on the bottom
/// layer `y` mm above its centre. Returns the DRC messages for copper too close.
fn clashes(y: f64, edit: impl Fn(&mut pcb::Pad)) -> Vec<String> {
    let mut s = Session::default();
    s.run("pcb.board.add", json!({"name": "T"})).unwrap();
    s.project.boards[0].nets = ["A", "B"].iter().map(|n| Net { name: (*n).into() }).collect();
    s.run("pcb.place.pad", json!({"board": 0, "at": [0, 0], "net": "A", "size": ["2mm", "2mm"], "hole": "1mm"})).unwrap();
    for item in s.project.boards[0].items.iter_mut() {
        if let pcb::Kind::Pad(p) = &mut item.kind {
            edit(p);
        }
    }
    let id = s.project.new_id();
    let kind = pcb::Kind::Track { layer: Layer::Copper(1), a: pt(mm(-5.0), mm(y)), b: pt(mm(5.0), mm(y)), width: mm(0.2) };
    s.project.boards[0].items.push(Item { id, origin: None, net: Some(NetId(1)), kind }.into());
    let v = s.run("pcb.drc", json!({"board": 0})).unwrap();
    v["violations"].as_array().unwrap().iter().filter(|v| v["kind"] == "clearance" || v["kind"] == "short").map(|v| v["message"].as_str().unwrap().to_string()).collect()
}

#[test]
fn holes_keep_copper_out() {
    // A non-plated hole with no pad left, or one smaller than the drill.
    for size in [0.0, 0.5] {
        let edit = |p: &mut pcb::Pad| {
            p.hole.as_mut().unwrap().plated = false;
            p.size = pt(mm(size), mm(size));
        };
        assert_eq!(clashes(0.4, edit).len(), 1, "through the drill, pad {size}");
        assert_eq!(clashes(1.5, edit), Vec::<String>::new(), "clear of it, pad {size}");
    }
    // A plated slot longer than its pad is copper all along, turned on end here.
    let slot = |p: &mut pcb::Pad| {
        p.hole.as_mut().unwrap().slot = Some(mm(6.0));
        p.angle = 90.0;
    };
    assert_eq!(clashes(2.8, slot).len(), 1);
    assert_eq!(clashes(4.0, slot), Vec::<String>::new());
}
