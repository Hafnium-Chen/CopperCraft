//! Altium keeps a plane clear of holes by its own rule, so between holes close together it can be cut
//! where the pour here is not. A new Altium file says which pins and vias that leaves alone.

use serde_json::{Value, json};

/// The USB board with a via and a test pad of GND at 31, 24 mm, in a ring of 8 vias of VBUS `pitch`
/// mm apart, and the commands `more`, written as new Altium files. What the export says of planes
/// that no longer join, and how many connections of the board read back are open.
fn ringed(name: &str, pitch: f64, more: &[(&str, Value)]) -> (Vec<String>, usize) {
    let mut steps: Vec<Value> = serde_json::from_str(include_str!("../../../examples/usb-4layer/design.json")).unwrap();
    steps.retain(|s| !matches!(s["command"].as_str(), Some("project.save" | "project.add_template" | "outjob.run")));
    let pours = steps.iter().position(|s| s["command"] == "pcb.pour.add").unwrap();
    let mut new = vec![json!({"command": "pcb.place.pad", "params": {"board": 0, "at": ["31mm", "24mm"], "layer": "top", "name": "TP1", "net": "GND", "shape": "round", "size": ["0.6mm", "0.6mm"]}})];
    for (i, j) in (0..9).map(|k| (k % 3 - 1, k / 3 - 1)) {
        let at = [31.0 + f64::from(i) * pitch, 24.0 + f64::from(j) * pitch].map(|v| format!("{v}mm"));
        let net = if (i, j) == (0, 0) { "GND" } else { "VBUS" };
        new.push(json!({"command": "pcb.place.via", "params": {"board": 0, "at": at, "diameter": "0.6mm", "hole": "0.3mm", "net": net}}));
    }
    new.extend(more.iter().map(|(command, params)| json!({"command": command, "params": params})));
    steps.splice(pours..pours, new);
    let mut s = coppercraft_engine::session();
    s.run_script(&Value::Array(steps)).unwrap();
    assert_eq!(coppercraft_drc::ratsnest(&s.project.boards[0]), [], "{name}: all is joined here");

    let dir = tempfile::tempdir().unwrap();
    let out = s.run("export.altium", json!({"dir": dir.path().join(name)})).unwrap();
    let said = out["warnings"].as_array().unwrap().iter().filter_map(Value::as_str).filter(|w| w.contains("no longer joins")).map(String::from).collect();
    let project = std::fs::read_dir(dir.path().join(name)).unwrap().map(|f| f.unwrap().path()).find(|f| f.extension().is_some_and(|e| e == "PrjPcb")).unwrap();
    let back = coppercraft_altium_import::import(&project).unwrap().project;
    (said, coppercraft_drc::ratsnest(&back.boards[0]).len())
}

#[test]
fn a_via_altiums_plane_gaps_cut_off_is_named() {
    let (said, open) = ringed("cut", 1.27, &[]);
    assert_eq!(open, 1);
    assert_eq!(said.len(), 1, "{said:?}");
    for part in [".PcbDoc: ", "plane GND ", "1 place(s) to net GND", ": a via at 31.000, 24.000 mm. ", "PlaneClearance"] {
        assert!(said[0].contains(part), "no {part:?} in {said:?}");
    }
}

#[test]
fn vias_further_apart_leave_the_plane_whole() {
    assert_eq!(ringed("apart", 1.4, &[]), (vec![], 0));
}

#[test]
fn a_smaller_plane_clearance_leaves_the_plane_whole() {
    let rule = json!({"board": 0, "kind": "PlaneClearance", "name": "PlaneClearance", "scope1": "All", "values": {"CLEARANCE": "0.35mm"}});
    assert_eq!(ringed("rule", 1.27, &[("rules.set", rule)]), (vec![], 0));
}

/// A track on the bottom goes out of the ring to another via, so the net is whole without the plane.
#[test]
fn a_via_joined_on_another_layer_is_not_named() {
    let track = json!({"board": 0, "layer": 3, "net": "GND", "width": "0.2mm", "points": [["31mm", "24mm"], ["31mm", "23.365mm"], ["28.2mm", "23.365mm"]]});
    let via = json!({"board": 0, "at": ["28.2mm", "23.365mm"], "diameter": "0.6mm", "hole": "0.3mm", "net": "GND"});
    assert_eq!(ringed("other", 1.27, &[("pcb.place.line", track), ("pcb.place.via", via)]), (vec![], 0));
}
