//! Hierarchical schematics built through commands: a sheet symbol's entries join the ports on its
//! sheet in the netlist, Synchronize Sheet Entries and Ports fills in what is missing, and Break
//! Wire cuts a net in two.

use coppercraft_engine::Session;
use serde_json::{Value, json};

/// The pins ("R1.1") on the net that has `pin`.
fn net_of(s: &mut Session, pin: &str) -> Vec<String> {
    let nl = s.run("design.netlist", json!({})).unwrap();
    let pins = |n: &Value| n["pins"].as_array().unwrap().iter().map(|p| format!("{}.{}", p["designator"].as_str().unwrap(), p["pin"].as_str().unwrap())).collect::<Vec<_>>();
    nl["nets"].as_array().unwrap().iter().map(pins).find(|ps| ps.iter().any(|p| p == pin)).unwrap_or_default()
}

/// Main holds R2, the Child sheet holds R1 wired to a port SIG.
fn two_sheets() -> Session {
    let mut s = coppercraft_engine::session();
    s.run("sch.sheet.add", json!({"name": "Main"})).unwrap();
    s.run("sch.sheet.add", json!({"name": "Child"})).unwrap();
    s.run("sch.place.part", json!({"sheet": 1, "part": "RES-0603", "at": ["2000mil", "2000mil"], "designator": "R1"})).unwrap();
    s.run("sch.place.port", json!({"sheet": 1, "at": ["500mil", "3000mil"], "name": "SIG", "width": "600mil"})).unwrap();
    s.run("sch.connect", json!({"from": "R1.1", "to": ["1100mil", "3000mil"]})).unwrap();
    s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["1000mil", "2000mil"], "designator": "R2"})).unwrap();
    s
}

#[test]
fn a_sheet_symbol_joins_its_sheet_in_the_netlist() {
    let mut s = two_sheets();
    assert!(!net_of(&mut s, "R1.1").contains(&"R2.1".to_string()), "nothing joins the sheets yet");
    let r = s.run("sch.place.sheet_symbol", json!({"sheet": 0, "at": ["3000mil", "3000mil"], "child_sheet": "Child"})).unwrap();
    assert_eq!(r["entries"], 1);
    // SIG is an unspecified port, so its entry is on the left, 200 mil down from the top.
    s.run("sch.connect", json!({"from": "R2.1", "to": ["3000mil", "2800mil"]})).unwrap();
    let net = net_of(&mut s, "R1.1");
    assert!(net.contains(&"R2.1".to_string()), "{net:?}");
}

#[test]
fn synchronize_adds_missing_entries_and_ports() {
    let mut s = two_sheets();
    let id = s.run("sch.place.sheet_symbol", json!({"sheet": 0, "at": ["3000mil", "3000mil"], "child_sheet": "Child"})).unwrap()["id"].as_u64().unwrap();
    s.run("sch.place.port", json!({"sheet": 1, "at": ["500mil", "2500mil"], "name": "EN", "io": "output"})).unwrap();
    s.run("sch.place.sheet_entry", json!({"sheet": 0, "id": id, "name": "CLK", "side": "left", "offset": "400mil", "io": "input"})).unwrap();

    let rep = s.run("sch.design.synchronize_sheet_entries_and_ports", json!({"report_only": true})).unwrap();
    assert_eq!(rep["unmatched"].as_array().unwrap().len(), 2, "{rep}");
    let r = s.run("sch.design.synchronize_sheet_entries_and_ports", json!({})).unwrap();
    assert_eq!(r["entries_added"][0]["name"], "EN", "{r}");
    assert_eq!(r["ports_added"][0]["name"], "CLK", "{r}");
    assert_eq!(r["unmatched"].as_array().unwrap().len(), 0);
    // A second run has nothing to do.
    let r = s.run("sch.design.synchronize_sheet_entries_and_ports", json!({"report_only": true})).unwrap();
    assert!(r["unmatched"].as_array().unwrap().is_empty(), "{r}");

    // Only one way: an entry with no port stays unmatched when only entries are added.
    s.run("sch.place.sheet_entry", json!({"sheet": 0, "id": id, "name": "RST", "side": "left", "offset": "800mil"})).unwrap();
    let r = s.run("sch.design.synchronize_sheet_entries_and_ports", json!({"direction": "entries"})).unwrap();
    assert_eq!(r["unmatched"][0]["name"], "RST", "{r}");
    assert!(s.run("sch.design.synchronize_sheet_entries_and_ports", json!({"direction": "sideways"})).is_err());
}

#[test]
fn synchronize_updates_every_symbol_for_a_shared_child_in_one_run() {
    let mut s = coppercraft_engine::session();
    for name in ["Main", "Child"] {
        s.run("sch.sheet.add", json!({"name": name})).unwrap();
    }
    let ids: Vec<_> = [("1000mil", "CLK", "input"), ("4000mil", "READY", "output")].into_iter().map(|(x, name, io)| {
        s.run("sch.place.sheet_symbol", json!({
            "sheet": 0, "at": [x, "3000mil"], "child_sheet": "Child",
            "entries": [{"name": name, "offset": "200mil", "io": io}],
        })).unwrap()["id"].clone()
    }).collect();

    let command = "sch.design.synchronize_sheet_entries_and_ports";
    let result = s.run(command, json!({})).unwrap();
    assert_eq!(result["ports_added"].as_array().unwrap().len(), 2, "{result}");
    assert_eq!(result["entries_added"], json!([
        {"sheet": 0, "id": ids[0], "name": "READY"},
        {"sheet": 0, "id": ids[1], "name": "CLK"},
    ]));
    let report = s.run(command, json!({"report_only": true})).unwrap();
    assert_eq!(report["unmatched"], json!([]), "{report}");
    let repeat = s.run(command, json!({})).unwrap();
    assert_eq!(repeat, json!({"ports_added": [], "entries_added": [], "unmatched": []}));
}

#[test]
fn break_wire_cuts_a_net_in_two() {
    let mut s = coppercraft_engine::session();
    s.run("sch.sheet.add", json!({"name": "Main"})).unwrap();
    s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["1000mil", "2000mil"], "designator": "R1"})).unwrap();
    s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["3000mil", "2000mil"], "designator": "R2"})).unwrap();
    s.run("sch.connect", json!({"from": "R1.2", "to": "R2.1"})).unwrap();
    assert!(net_of(&mut s, "R1.2").contains(&"R2.1".to_string()));
    // The wire's points, to break it in the middle of its longest segment.
    let pts = s.project.sheets[0].items.iter().find_map(|i| if let coppercraft_model::sch::Kind::Wire { points, .. } = &i.kind { Some(points.clone()) } else { None }).unwrap();
    let (a, b) = pts.windows(2).map(|w| (w[0], w[1])).max_by_key(|(a, b)| (a.x - b.x).abs() + (a.y - b.y).abs()).unwrap();
    let mid = json!([(a.x + b.x) / 2, (a.y + b.y) / 2]);
    let r = s.run("edit.break_wire", json!({"sheet": 0, "at": mid, "gap": "100mil"})).unwrap();
    assert_eq!(r["ids"].as_array().unwrap().len(), 2, "{r}");
    assert!(!net_of(&mut s, "R1.2").contains(&"R2.1".to_string()), "the gap splits the net");
    let e = s.run("edit.break_wire", json!({"sheet": 0, "at": ["9000mil", "9000mil"]})).unwrap_err().to_string();
    assert!(e.contains("no wire"), "{e}");
}

#[test]
fn bring_to_front_and_send_to_back_reorder_the_sheet() {
    let mut s = coppercraft_engine::session();
    s.run("sch.sheet.add", json!({"name": "Main"})).unwrap();
    let a = s.run("sch.place.text", json!({"sheet": 0, "at": ["1000mil", "1000mil"], "text": "A"})).unwrap()["id"].as_u64().unwrap();
    let b = s.run("sch.place.text", json!({"sheet": 0, "at": ["1000mil", "1200mil"], "text": "B"})).unwrap()["id"].as_u64().unwrap();
    let order = |s: &Session| s.project.sheets[0].items.iter().map(|i| i.id.0).collect::<Vec<_>>();
    assert_eq!(order(&s), [a, b]);
    s.run("edit.move.bring_to_front", json!({"items": [{"in": "sheet", "sheet": 0, "id": a}]})).unwrap();
    assert_eq!(order(&s), [b, a]);
    s.run("edit.move.send_to_back", json!({"items": [{"in": "sheet", "sheet": 0, "id": a}]})).unwrap();
    assert_eq!(order(&s), [a, b]);
    assert!(s.run("edit.move.send_to_back", json!({})).is_err(), "nothing selected");
}
