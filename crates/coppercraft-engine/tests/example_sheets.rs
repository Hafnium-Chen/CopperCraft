//! Every example schematic reads cleanly: no text, symbol or wire on top of another.

use serde_json::{Value, json};

/// The overlap checks are off until they are asked for.
fn look_for_overlaps(s: &mut coppercraft_engine::Session) {
    for kind in ["overlapping_text", "overlapping_objects"] {
        s.run("sch.erc.set_level", json!({"kind": kind, "level": "Warning"})).unwrap();
    }
}

#[test]
fn example_sheets_have_no_overlaps() {
    let examples = [
        ("led-board", include_str!("../../../examples/led-board/design.json")),
        ("rp2040-min", include_str!("../../../examples/rp2040-min/design.json")),
        ("rp2040-hierarchy", include_str!("../../../examples/rp2040-hierarchy/design.json")),
        ("usb-4layer", include_str!("../../../examples/usb-4layer/design.json")),
        ("usb-hub", include_str!("../../../examples/usb-hub/design.json")),
        ("usb_led_board", include_str!("../../../examples/usb_led_board.json")),
    ];
    let mut failed = String::new();
    for (name, script) in examples {
        let script: Value = serde_json::from_str(script).unwrap();
        let dir = std::env::temp_dir().join(format!("coppercraft-sheets-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // The schematic half of the script: the board and fab steps do not change a sheet.
        let mut steps: Vec<Value> = script.as_array().unwrap().iter().filter(|c| {
            let id = c["command"].as_str().unwrap();
            id.starts_with("sch.") || id.starts_with("part.") || id.starts_with("project.new") || id == "project.save"
        }).cloned().collect();
        for c in steps.iter_mut().filter(|c| c["command"] == "project.save") {
            c["params"]["path"] = json!(dir.join(format!("{name}.ccprj")));
        }
        let mut s = coppercraft_engine::session();
        s.run_script(&Value::Array(steps)).unwrap_or_else(|e| panic!("{name}: {e}"));
        look_for_overlaps(&mut s);
        let erc = s.run("sch.erc", json!({})).unwrap();
        for v in erc["violations"].as_array().unwrap().iter().filter(|v| v["kind"].as_str().is_some_and(|k| k.starts_with("overlapping_"))) {
            failed.push_str(&format!("{name}: {} at {}\n", v["message"].as_str().unwrap_or_default(), v["at"]));
        }
        std::fs::remove_dir_all(&dir).ok();
    }
    assert!(failed.is_empty(), "{failed}");
}

#[test]
fn a_ground_symbol_on_a_wire_and_text_on_it_are_reported() {
    let mut s = coppercraft_engine::session();
    s.run("sch.sheet.add", json!({"name": "A"})).unwrap();
    s.run("sch.place.power_port", json!({"sheet": 0, "at": ["1000mil", "1000mil"], "net": "GND", "angle": 270, "style": "power_ground"})).unwrap();
    // A wire through the ground bars, and a note on top of them.
    s.run("sch.place.wire", json!({"sheet": 0, "points": [["600mil", "880mil"], ["1400mil", "880mil"]]})).unwrap();
    s.run("sch.place.text", json!({"sheet": 0, "at": ["950mil", "850mil"], "text": "note"})).unwrap();
    look_for_overlaps(&mut s);
    let erc = s.run("sch.erc", json!({})).unwrap();
    let found = |kind: &str, what: &str| erc["violations"].as_array().unwrap().iter().any(|v| {
        v["kind"] == kind && v["message"].as_str().is_some_and(|m| m.contains(what)) && v["items"].as_array().is_some_and(|i| i.len() == 2) && !v["at"].is_null() && !v["fix"].as_str().unwrap_or_default().is_empty()
    });
    assert!(found("overlapping_objects", "a wire overlaps the symbol of power port GND on sheet A"), "{erc:#}");
    assert!(found("overlapping_text", "text note overlaps the symbol of power port GND"), "{erc:#}");
}
