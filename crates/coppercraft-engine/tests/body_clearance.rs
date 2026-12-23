//! Component Clearance in 3D: pcb.drc checks the bodies the 3D view shows against each other and
//! the board edge. The example boards stay clean; parts pushed together or over the edge do not.

use coppercraft_engine::Session;
use serde_json::{Value, json};

fn built(script: &str) -> Session {
    let steps: Value = serde_json::from_str(script).unwrap();
    let steps = steps.as_array().unwrap();
    let end = steps.iter().position(|c| c["command"] == "project.save").unwrap_or(steps.len());
    let mut s = coppercraft_engine::session();
    s.run_script(&Value::Array(steps[..end].to_vec())).unwrap();
    s
}

fn bodies(s: &mut Session) -> Vec<(String, String)> {
    let drc = s.run("pcb.drc", json!({"board": 0})).unwrap();
    drc["violations"].as_array().unwrap().iter().filter(|v| v["message"].as_str().unwrap_or("").contains("3D bod")).map(|v| (v["kind"].as_str().unwrap_or("").to_string(), v["message"].as_str().unwrap().to_string())).collect()
}

#[test]
fn the_example_boards_have_no_body_clashes() {
    for script in [include_str!("../../../examples/usb_led_board.json"), include_str!("../../../examples/usb-4layer/design.json")] {
        let mut s = built(script);
        assert_eq!(bodies(&mut s), vec![]);
    }
}

#[test]
fn bodies_that_clash_are_reported_once() {
    let mut s = built(include_str!("../../../examples/usb_led_board.json"));
    let at = |s: &Session, d: &str| s.project.boards[0].components.iter().find(|c| c.designator == d).unwrap().placement.at;
    // R2 on the bottom under the middle of the tact switch, between its legs: nothing touches.
    let sw = s.project.boards[0].components.iter().find(|c| c.designator == "SW1").unwrap();
    let leg = sw.footprint.items.iter().find_map(|i| match &i.kind {
        coppercraft_model::pcb::Kind::Pad(p) if p.hole.is_some() => Some(sw.placement.xf().apply(p.at)),
        _ => None,
    }).unwrap();
    let mid = at(&s, "SW1");
    s.run("pcb.component.place", json!({"board": 0, "designator": "R2", "at": [mid.x, mid.y], "rotation": 0, "bottom": true})).unwrap();
    assert_eq!(bodies(&mut s), vec![]);
    // Under one of its legs: no courtyard check sees it (they are on opposite sides), but the
    // leg pokes through the board into R2's body.
    s.run("pcb.component.place", json!({"board": 0, "designator": "R2", "at": [leg.x, leg.y], "rotation": 0, "bottom": true})).unwrap();
    let found = bodies(&mut s);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, "component_clearance");
    assert!(found[0].1.contains("SW1") && found[0].1.contains("R2"), "{}", found[0].1);
    // R2 back on top, half on R1: the courtyard check reports that pair, and the bodies are not
    // reported again.
    let r1 = at(&s, "R1");
    s.run("pcb.component.place", json!({"board": 0, "designator": "R2", "at": [r1.x + 600_000, r1.y], "rotation": 0, "bottom": false})).unwrap();
    assert_eq!(bodies(&mut s), vec![]);
    let drc = s.run("pcb.drc", json!({"board": 0})).unwrap();
    let pairs = drc["violations"].as_array().unwrap().iter().filter(|v| v["kind"] == "component_clearance").count();
    assert_eq!(pairs, 1, "{drc:#}");
}
