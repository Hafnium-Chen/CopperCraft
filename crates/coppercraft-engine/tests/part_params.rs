//! Parameters an agent sets while drawing the schematic: the MPN at placement, any parameter by
//! designator, and the net label's angle spelled out in its help.

use coppercraft_engine::Session;
use coppercraft_model::sch;
use serde_json::json;

fn params(s: &Session, des: &str) -> Vec<(String, String)> {
    s.project.sheets.iter().flat_map(|sh| &sh.items).filter_map(|i| match &i.kind {
        sch::Kind::Component(c) if c.designator == des => Some(c.params.iter().map(|p| (p.name.clone(), p.value.clone())).collect::<Vec<_>>()),
        _ => None,
    }).flatten().collect()
}

fn param(s: &Session, des: &str, name: &str) -> Option<String> {
    params(s, des).into_iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v)
}

#[test]
fn place_part_takes_mpn_manufacturer_and_params_over_the_library() {
    let mut s = coppercraft_engine::session();
    s.run("sch.sheet.add", json!({"name": "Main"})).unwrap();
    s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["1000mil", "1000mil"], "designator": "R1", "value": "12k 1%", "mpn": "RC0603FR-0712KL", "manufacturer": "Yageo", "params": [{"name": "Tolerance", "value": "1%"}]})).unwrap();
    assert_eq!(param(&s, "R1", "MPN").as_deref(), Some("RC0603FR-0712KL"));
    assert_eq!(param(&s, "R1", "Manufacturer").as_deref(), Some("Yageo"));
    assert_eq!(param(&s, "R1", "Tolerance").as_deref(), Some("1%"));
    // `params` naming the MPN also wins over the library's.
    s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["2000mil", "1000mil"], "designator": "R2", "params": [{"name": "MPN", "value": "ERJ-3EKF1002V"}]})).unwrap();
    assert_eq!(param(&s, "R2", "MPN").as_deref(), Some("ERJ-3EKF1002V"));
}

#[test]
fn set_param_finds_the_component_by_designator() {
    let mut s = coppercraft_engine::session();
    s.run("sch.sheet.add", json!({"name": "Main"})).unwrap();
    s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["1000mil", "1000mil"], "designator": "R1"})).unwrap();
    s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["2000mil", "1000mil"], "designator": "R2"})).unwrap();
    s.run("sch.set_param", json!({"designator": "R2", "name": "MPN", "value": "CRCW060310K0FKEA"})).unwrap();
    assert_eq!(param(&s, "R2", "MPN").as_deref(), Some("CRCW060310K0FKEA"));
    assert_ne!(param(&s, "R1", "MPN").as_deref(), Some("CRCW060310K0FKEA"));
    // Renaming by designator works too.
    s.run("sch.set_param", json!({"designator": "R2", "name": "Designator", "value": "R7"})).unwrap();
    assert_eq!(param(&s, "R7", "MPN").as_deref(), Some("CRCW060310K0FKEA"));
    let e = s.run("sch.set_param", json!({"designator": "R9", "name": "MPN", "value": "x"})).unwrap_err().to_string();
    assert!(e.contains("R9") && e.contains("find_component"), "{e}");
    let e = s.run("sch.set_param", json!({"name": "MPN", "value": "x"})).unwrap_err().to_string();
    assert!(e.contains("designator"), "{e}");
}

#[test]
fn net_label_help_and_example_give_the_angle() {
    let s = coppercraft_engine::session();
    let c = s.command("sch.place.net_label").unwrap();
    assert!(c.help.contains("`angle`") && c.help.contains("180"), "{}", c.help);
    assert!((c.example)().get("angle").is_some());
}
