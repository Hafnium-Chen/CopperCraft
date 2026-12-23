//! Text and dimensions on a copper layer are copper in the Gerber, so the checker and pours see
//! them as the shapes plotted.

use coppercraft_engine::Session;
use coppercraft_model::geom::{mm, pt};
use coppercraft_model::pcb::{self, Item, Layer, Net, NetId};
use serde_json::json;

fn session() -> Session {
    let mut s = coppercraft_engine::session();
    s.run("pcb.board.add", json!({"name": "T"})).unwrap();
    s.run("pcb.outline.rect", json!({"board": 0, "a": ["-10mm", "-10mm"], "b": ["30mm", "20mm"]})).unwrap();
    s.project.boards[0].nets = ["A", "B"].iter().map(|n| Net { name: (*n).into() }).collect();
    s
}

/// A 0.2 mm track on the top layer, on net `net`, from `a` to `b` in mm.
fn track(s: &mut Session, net: u32, a: (f64, f64), b: (f64, f64)) {
    let id = s.project.new_id();
    let kind = pcb::Kind::Track { layer: Layer::Copper(0), a: pt(mm(a.0), mm(a.1)), b: pt(mm(b.0), mm(b.1)), width: mm(0.2) };
    s.project.boards[0].items.push(Item { id, origin: None, net: Some(NetId(net)), kind }.into());
}

fn clashes(s: &mut Session) -> Vec<String> {
    let v = s.run("pcb.drc", json!({"board": 0})).unwrap();
    v["violations"].as_array().unwrap().iter().filter(|v| v["kind"] == "clearance" || v["kind"] == "short").map(|v| v["message"].as_str().unwrap().to_string()).collect()
}

#[test]
fn copper_text_is_checked_by_its_strokes() {
    for font in ["stroke", "Inter"] {
        let mut s = session();
        s.run("pcb.place.text", json!({"board": 0, "text": "L", "at": [0, 0], "height": "6mm", "layer": "top", "font": font})).unwrap();
        // Inside the letter's box, well clear of the letter itself.
        track(&mut s, 0, (2.5, 4.0), (3.0, 4.0));
        assert_eq!(clashes(&mut s), Vec::<String>::new(), "{font}");
        // Two nets across the upright: the text joins them.
        track(&mut s, 0, (-1.0, 3.0), (1.0, 3.0));
        track(&mut s, 1, (-1.0, 2.0), (1.0, 2.0));
        let v = clashes(&mut s);
        assert_eq!(v.len(), 2, "{font}: {v:?}");
        assert!(v.iter().all(|m| m.contains("Text")), "{v:?}");
    }
}

#[test]
fn copper_dimensions_are_checked_and_poured_round() {
    let mut s = session();
    s.run("pcb.place.dimension", json!({"board": 0, "a": [0, 0], "b": ["10mm", 0], "offset": "3mm"})).unwrap();
    for item in s.project.boards[0].items.iter_mut() {
        if let pcb::Kind::Dimension(d) = &mut item.kind {
            d.layer = Layer::Copper(0);
        }
    }
    // Its own lines, arrowheads and value do not clash with each other.
    assert_eq!(clashes(&mut s), Vec::<String>::new());
    s.run("pcb.pour.add", json!({"board": 0, "layer": "top", "net": "A", "points": [["-5mm", "-5mm"], ["20mm", "-5mm"], ["20mm", "10mm"], ["-5mm", "10mm"]]})).unwrap();
    s.run("pcb.pour.repour", json!({"board": 0})).unwrap();
    assert_eq!(clashes(&mut s), Vec::<String>::new());
    // A track across the extension line at x = 0.
    track(&mut s, 1, (-1.0, 1.5), (1.0, 1.5));
    s.run("pcb.pour.repour", json!({"board": 0})).unwrap();
    let v = clashes(&mut s);
    assert_eq!(v.len(), 1, "{v:?}");
}
