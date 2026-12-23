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
    s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["1000mil", "1000mil"], "designator": "R1"})).unwrap();
    assert_eq!(severities(&mut s, "unconnected_pin"), ["error", "error"]);
    let plain = s.project.params.clone();

    s.run("sch.erc.set_level", json!({"kind": "unconnected_pin", "level": "Warning"})).unwrap();
    assert_eq!(severities(&mut s, "unconnected_pin"), ["warning", "warning"]);
    s.run("sch.erc.set_matrix", json!({"a": "Passive", "b": "Passive", "level": "Error"})).unwrap();
    let dir = std::env::temp_dir().join(format!("coppercraft-erc-options-{}", std::process::id()));
    s.run("project.save", json!({"path": dir.join("e.ccprj")})).unwrap();
    let mut again = coppercraft_engine::session();
    again.run("project.open", json!({"path": dir.join("e.ccprj")})).unwrap();
    assert_eq!(level(&mut again, "unconnected_pin"), "Warning");
    assert_eq!(again.run("sch.erc.options", json!({})).unwrap()["matrix"][4].as_str().unwrap().chars().nth(4), Some('E'));
    std::fs::remove_dir_all(dir).ok();

    // One section at a time, and each reset is one undo step.
    s.run("sch.erc.reset", json!({"section": "error_reporting"})).unwrap();
    assert_eq!(severities(&mut s, "unconnected_pin"), ["error", "error"]);
    assert_eq!(s.run("sch.erc.options", json!({})).unwrap()["matrix"][4].as_str().unwrap().chars().nth(4), Some('E'));
    s.undo();
    assert_eq!(level(&mut s, "unconnected_pin"), "Warning");
    s.run("sch.erc.reset", json!({})).unwrap();
    assert_eq!(s.project.params, plain);

    // Default stores nothing.
    s.run("sch.erc.set_level", json!({"kind": "unconnected_pin", "level": "No Report"})).unwrap();
    assert!(severities(&mut s, "unconnected_pin").is_empty());
    s.run("sch.erc.set_level", json!({"kind": "unconnected_pin", "level": "Default"})).unwrap();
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
