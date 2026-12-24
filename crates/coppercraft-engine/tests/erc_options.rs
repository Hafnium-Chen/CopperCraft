//! Project Options: Error Reporting and Connection Matrix, through their commands (#392).

use coppercraft_engine::Session;
use serde_json::{Value, json};

/// Every violation of `kind`'s severity in the next check.
fn severities(s: &mut Session, kind: &str) -> Vec<String> {
    let v = s.run("sch.erc", json!({})).unwrap();
    v["violations"].as_array().unwrap().iter().filter(|x| x["kind"] == kind).map(|x| x["severity"].as_str().unwrap().to_string()).collect()
}

fn level(s: &mut Session, kind: &str) -> Value {
    let v = s.run("sch.erc.options", json!({})).unwrap();
    v["kinds"].as_array().unwrap().iter().find(|k| k["kind"] == kind).unwrap()["level"].clone()
}

#[test]
fn a_level_changes_the_next_check_is_saved_and_goes_back_to_its_default() {
    let mut s = coppercraft_engine::session();
    s.run("sch.sheet.add", json!({"name": "Main"})).unwrap();
    s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["1000mil", "1000mil"]})).unwrap();
    assert_eq!(severities(&mut s, "unannotated"), ["warning"]);
    let plain = s.project.params.clone();

    s.run("sch.erc.set_level", json!({"kind": "unannotated", "level": "Error"})).unwrap();
    assert_eq!(severities(&mut s, "unannotated"), ["error"]);
    s.run("sch.erc.set_matrix", json!({"a": "Passive", "b": "Passive", "level": "Error"})).unwrap();
    let dir = std::env::temp_dir().join(format!("coppercraft-erc-options-{}", std::process::id()));
    s.run("project.save", json!({"path": dir.join("e.ccprj")})).unwrap();
    let mut again = coppercraft_engine::session();
    again.run("project.open", json!({"path": dir.join("e.ccprj")})).unwrap();
    assert_eq!(level(&mut again, "unannotated"), "Error");
    assert_eq!(again.run("sch.erc.options", json!({})).unwrap()["matrix"][4].as_str().unwrap().chars().nth(4), Some('E'));
    std::fs::remove_dir_all(dir).ok();

    // One section at a time, and each reset is one undo step.
    s.run("sch.erc.reset", json!({"section": "error_reporting"})).unwrap();
    assert_eq!(severities(&mut s, "unannotated"), ["warning"]);
    assert_eq!(s.run("sch.erc.options", json!({})).unwrap()["matrix"][4].as_str().unwrap().chars().nth(4), Some('E'));
    s.undo();
    assert_eq!(level(&mut s, "unannotated"), "Error");
    s.run("sch.erc.reset", json!({})).unwrap();
    assert_eq!(s.project.params, plain);

    // Default stores nothing.
    s.run("sch.erc.set_level", json!({"kind": "unannotated", "level": "No Report"})).unwrap();
    assert!(severities(&mut s, "unannotated").is_empty());
    s.run("sch.erc.set_level", json!({"kind": "unannotated", "level": "Default"})).unwrap();
    assert_eq!(s.project.params, plain);
}

#[test]
fn a_wrong_kind_or_section_is_refused_and_changes_nothing() {
    let mut s = coppercraft_engine::session();
    let e = s.run("sch.erc.set_level", json!({"kind": "loose_pin", "level": "Error"})).unwrap_err().to_string();
    assert!(e.contains("loose_pin") && e.contains("sch.erc.options"), "{e}");
    let e = s.run("sch.erc.reset", json!({"section": "all"})).unwrap_err().to_string();
    assert!(e.contains("connection_matrix"), "{e}");
    assert!(s.project.params.is_empty());
}

#[test]
fn several_options_are_one_undo_step_and_one_wrong_one_changes_none() {
    let mut s = coppercraft_engine::session();
    let e = s.run("sch.erc.set_options", json!({"levels": {"off_grid": "Error"}, "matrix": [{"a": "Input", "b": "Nothing", "level": "Error"}]})).unwrap_err().to_string();
    assert!(e.contains("Nothing") && e.contains("Unconnected"), "{e}");
    assert!(s.project.params.is_empty());
    s.run("sch.erc.set_options", json!({"levels": {"off_grid": "Error", "net_short": "Fatal"}, "matrix": [{"a": "Input Pin", "b": "Unconnected", "level": "Error"}]})).unwrap();
    assert_eq!((level(&mut s, "off_grid"), level(&mut s, "net_short")), (json!("Error"), json!("Fatal Error")));
    s.undo();
    assert!(s.project.params.is_empty());
}

#[test]
fn what_no_report_hides_is_listed_apart_and_changes_no_count() {
    let mut s = coppercraft_engine::session();
    s.run("sch.sheet.add", json!({"name": "Main"})).unwrap();
    s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["1000mil", "1000mil"], "designator": "R1"})).unwrap();
    let plain = s.run("sch.erc", json!({})).unwrap();
    assert!(plain.get("not_reported").is_none());
    let all = s.run("sch.erc", json!({"show_not_reported": true})).unwrap();
    assert_eq!((&all["count"], &all["violations"]), (&plain["count"], &plain["violations"]));
    let open: Vec<&Value> = all["not_reported"].as_array().unwrap().iter().filter(|v| v["kind"] == "unconnected_pin").collect();
    assert_eq!(open.len(), 2, "both ends of the resistor are open: {all}");
    assert_eq!((&open[0]["types"], &open[0]["severity"]), (&json!(["Passive Pin", "Unconnected"]), &json!("no_report")));

    // Turned on, the same two are reported, and turned off again they are listed apart.
    s.run("sch.erc.set_matrix", json!({"a": "Passive", "b": "Unconnected", "level": "Error"})).unwrap();
    assert_eq!(severities(&mut s, "unconnected_pin"), ["error", "error"]);
    s.run("sch.erc.set_level", json!({"kind": "unconnected_pin", "level": "No Report"})).unwrap();
    let all = s.run("sch.erc", json!({"show_not_reported": true})).unwrap();
    assert_eq!(all["not_reported"].as_array().unwrap().iter().filter(|v| v["kind"] == "unconnected_pin").count(), 2);
}
