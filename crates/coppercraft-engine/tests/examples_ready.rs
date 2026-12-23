//! Every example that ends with a board is ready to order: ERC and DRC find nothing, nothing is
//! unrouted and design.check says ready. rp2040-min, rp2040-hierarchy, usb-4layer and usb-hub have
//! their own tests (rp2040_min.rs, usb_4layer.rs, usb_hub.rs); the two small boards are checked here.

use serde_json::{Value, json};

#[test]
fn the_small_example_boards_are_clean_and_ready() {
    let examples = [("led-board", include_str!("../../../examples/led-board/design.json")), ("usb_led_board", include_str!("../../../examples/usb_led_board.json"))];
    for (name, script) in examples {
        let script: Value = serde_json::from_str(script).unwrap();
        // Up to the save: the steps after it write fab files into the working folder.
        let steps: Vec<Value> = script.as_array().unwrap().iter().take_while(|c| c["command"] != "project.save").cloned().collect();
        let mut s = coppercraft_engine::session();
        let results = s.run_script(&Value::Array(steps.clone())).unwrap_or_else(|e| panic!("{name}: {e}"));
        // The script's own check steps found no error either.
        let found = coppercraft_engine::script_checks(&Value::Array(steps), &results);
        assert!(!found.iter().any(coppercraft_engine::check_fails), "{name}: {found:?}");
        let erc = s.run("sch.erc", json!({})).unwrap();
        assert_eq!(erc["errors"], 0, "{name}: {erc:#}");
        let drc = s.run("pcb.drc", json!({"board": 0})).unwrap();
        assert_eq!(drc["violations"].as_array().map(|v| v.len()), Some(0), "{name}: {drc:#}");
        let r = s.run("design.check", json!({"board": 0})).unwrap();
        assert_eq!(r["ready"], true, "{name}: {r:#}");
        let unrouted = r["checks"].as_array().unwrap().iter().find(|c| c["name"] == "unrouted").unwrap();
        assert_eq!(unrouted["count"], 0, "{name}: {unrouted:#}");
    }
}
