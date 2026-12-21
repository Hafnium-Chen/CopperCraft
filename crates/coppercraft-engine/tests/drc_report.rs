//! The DRC report agrees with pcb.drc: same total, same per-rule counts, every violation listed.

use coppercraft_engine::Session;
use coppercraft_model::geom::{mm, pt};
use coppercraft_model::pcb::{self, Item, Layer, Net, NetId};
use serde_json::json;

/// Three parallel tracks 0.1 mm apart (edge to edge) on three nets: clearance violations.
fn session() -> Session {
    let mut s = Session::default();
    s.run("pcb.board.add", json!({"name": "T"})).unwrap();
    let ids: Vec<_> = (0..3).map(|_| s.project.new_id()).collect();
    let b = &mut s.project.boards[0];
    b.nets = ["A", "B", "C"].iter().map(|n| Net { name: (*n).into() }).collect();
    b.items = ids.iter().enumerate().map(|(i, id)| {
        let y = mm(0.3) * i as i64;
        Item { id: *id, origin: None, net: Some(NetId(i as u32)), kind: pcb::Kind::Track { layer: Layer::Copper(0), a: pt(0, y), b: pt(mm(5.0), y), width: mm(0.2) } }
    }).collect();
    s
}

#[test]
fn the_report_counts_match_pcb_drc() {
    let mut s = session();
    let drc = s.run("pcb.drc", json!({"board": 0})).unwrap();
    let n = drc["count"].as_u64().unwrap();
    assert!(n > 0, "the fixture must have violations");
    let dir = std::env::temp_dir().join(format!("cc-drc-report-{}", std::process::id()));
    let r = s.run("pcb.drc.report", json!({"board": 0, "path": dir})).unwrap();
    assert_eq!(r["count"].as_u64().unwrap(), n);
    let per_rule: u64 = r["rules"].as_array().unwrap().iter().map(|x| x["count"].as_u64().unwrap()).sum();
    assert_eq!(per_rule, n, "the rule rows add up to the total");
    let html = std::fs::read_to_string(r["path"].as_str().unwrap()).unwrap();
    assert!(html.contains("Design Rule Verification Report"));
    assert!(html.contains(&format!("<td><b>Total</b></td><td class=\"n\"><b>{n}</b></td>")));
    assert_eq!(html.matches("<tr class=\"bad\"><td class=\"n\">").count(), n as usize, "every violation has a row");
    for v in drc["violations"].as_array().unwrap() {
        assert!(html.contains(&v["message"].as_str().unwrap().replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")), "{v}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_clean_board_says_it_passed() {
    let mut s = Session::default();
    s.run("pcb.board.add", json!({"name": "T"})).unwrap();
    let dir = std::env::temp_dir().join(format!("cc-drc-report-ok-{}", std::process::id()));
    let r = s.run("pcb.drc.report", json!({"board": 0, "path": dir})).unwrap();
    assert_eq!(r["count"], 0);
    let html = std::fs::read_to_string(r["path"].as_str().unwrap()).unwrap();
    assert!(html.contains("DRC passed:") && html.contains("0 violations"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_clean_board_lists_the_rules_it_passed_and_a_board_with_every_rule_off_never_passes() {
    let mut s = Session::default();
    s.run("pcb.board.add", json!({"name": "T"})).unwrap();
    let drc = s.run("pcb.drc", json!({"board": 0})).unwrap();
    assert_eq!(drc["count"], 0);
    let rules = drc["rules"].as_array().unwrap();
    assert!(rules.len() >= 5, "a board with no rules still checks Altium's defaults: {rules:?}");
    let dir = std::env::temp_dir().join(format!("cc-drc-clean-{}", std::process::id()));
    let r = s.run("pcb.drc.report", json!({"board": 0, "path": dir})).unwrap();
    let html = std::fs::read_to_string(r["path"].as_str().unwrap()).unwrap();
    assert!(html.contains("DRC passed:") && html.contains("rule(s) checked"), "{html}");
    assert!(html.contains("Clearance Constraint"), "clean rules are listed with 0");
    // Every checked rule switched off: nothing was verified, so it must not say passed.
    let off: Vec<_> = coppercraft_drc::Rules::default().rule_set().into_iter().chain([coppercraft_model::pcb::Rule::new(coppercraft_model::pcb::RuleKind::ComponentClearance, "CC", 1)]).map(|mut r| { r.set_enabled(false); r }).collect();
    s.project.boards[0].rules = off;
    let drc = s.run("pcb.drc", json!({"board": 0})).unwrap();
    assert!(drc["rules"].as_array().unwrap().is_empty());
    let r = s.run("pcb.drc.report", json!({"board": 0, "path": dir})).unwrap();
    let html = std::fs::read_to_string(r["path"].as_str().unwrap()).unwrap();
    assert!(html.contains("No rules were checked") && !html.contains("DRC passed"), "{html}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_board_with_no_component_clearance_rule_checks_altiums_default_and_lists_it() {
    let mut s = Session::default();
    s.run("pcb.board.add", json!({"name": "T"})).unwrap();
    s.project.boards[0].rules.retain(|r| r.kind() != coppercraft_model::pcb::RuleKind::ComponentClearance);
    let drc = s.run("pcb.drc", json!({"board": 0})).unwrap();
    let rules = drc["rules"].as_array().unwrap();
    assert!(rules.iter().any(|r| r["kind"] == "component_clearance"), "{rules:?}");
    let b = &s.project.boards[0];
    let r = coppercraft_drc::effective_rules(b).into_iter().find(|r| r.kind() == coppercraft_model::pcb::RuleKind::ComponentClearance).unwrap();
    assert_eq!(r.length("GAP").map(|l| l.0), Some(mm(0.254)));
    assert!(r.get("VERTICALGAP").is_none(), "vertical clearance is infinite by default");
}
