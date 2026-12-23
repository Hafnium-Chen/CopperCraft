//! A non-plated hole's pad does not carry its net from one side of the board to the other.

use coppercraft_engine::Session;
use coppercraft_model::geom::{mm, pt};
use coppercraft_model::pcb::{self, Item, Layer, Net, NetId};
use serde_json::{Value, json};

/// Pads on net A at these x positions (mm); the hole of the one at x = 5 is not plated.
fn session(pads: &[f64]) -> Session {
    let mut s = coppercraft_engine::session();
    s.run("pcb.board.add", json!({"name": "T"})).unwrap();
    s.project.boards[0].nets = vec![Net { name: "A".into() }];
    for x in pads {
        s.run("pcb.place.pad", json!({"board": 0, "at": [format!("{x}mm"), 0], "net": "A", "size": ["2mm", "2mm"], "hole": "1mm"})).unwrap();
    }
    for item in s.project.boards[0].items.iter_mut() {
        if let pcb::Kind::Pad(p) = &mut item.kind
            && p.at.x == mm(5.0)
        {
            p.hole.as_mut().unwrap().plated = false;
        }
    }
    s
}

fn track(s: &mut Session, layer: u8, a: f64, b: f64) {
    let id = s.project.new_id();
    let kind = pcb::Kind::Track { layer: Layer::Copper(layer), a: pt(mm(a), 0), b: pt(mm(b), 0), width: mm(0.2) };
    s.project.boards[0].items.push(Item { id, origin: None, net: Some(NetId(0)), kind }.into());
}

fn unrouted(s: &mut Session) -> Vec<Value> {
    let v = s.run("pcb.drc", json!({"board": 0})).unwrap();
    v["violations"].as_array().unwrap().iter().filter(|v| v["kind"] == "unrouted").cloned().collect()
}

#[test]
fn sides_of_an_unplated_pad_are_not_joined() {
    // Routed on one side only, the bare other side is nothing to route.
    for layer in [0, 1] {
        let mut s = session(&[0.0, 5.0]);
        assert_eq!(unrouted(&mut s).len(), 1);
        track(&mut s, layer, 0.0, 5.0);
        assert_eq!(unrouted(&mut s), Vec::<Value>::new(), "layer {layer}");
    }
    // In on top and out on the bottom: the hole does not connect them.
    let mut s = session(&[0.0, 5.0, 10.0]);
    track(&mut s, 0, 0.0, 5.0);
    track(&mut s, 1, 5.0, 10.0);
    let v = unrouted(&mut s);
    assert_eq!(v.len(), 1, "{v:?}");
    assert!(v[0]["message"].as_str().unwrap().contains("not plated"), "{v:?}");
}
