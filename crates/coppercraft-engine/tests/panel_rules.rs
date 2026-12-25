//! Rules scoped to a net, a class or a part hold on a panel as they do on the board it copies.

use coppercraft_engine::Session;
use serde_json::{Value, json};

/// The clearance violations of board `board` that the rule `rule` found.
fn clearance(s: &mut Session, board: usize, rule: &str) -> usize {
    let v = s.run("pcb.drc", json!({"board": board, "limit": 0})).unwrap();
    v["violations"].as_array().unwrap().iter().filter(|v| v["kind"] == "clearance" && v["message"].as_str().unwrap().contains(rule)).count()
}

fn panel(s: &mut Session) -> usize {
    s.run("pcb.panel.new", json!({"board": 0, "cols": 2})).unwrap()["board"].as_u64().unwrap() as usize
}

/// Tracks of the nets USB_P and USB_N 0.15 mm apart, in the class Fine and the pair USB.
fn two_tracks() -> Session {
    let mut s = coppercraft_engine::session();
    s.run("pcb.board.add", json!({"name": "R"})).unwrap();
    s.run("pcb.outline.rect", json!({"a": [0, 0], "b": ["30mm", "20mm"]})).unwrap();
    for (y, net) in [("10mm", "USB_P"), ("10.35mm", "USB_N")] {
        s.run("pcb.place.line", json!({"board": 0, "layer": 0, "points": [["5mm", y], ["10mm", y]], "width": "0.2mm", "net": net})).unwrap();
    }
    s.run("pcb.class.set", json!({"name": "Fine", "nets": ["USB_P", "USB_N"]})).unwrap();
    s
}

fn rule(s: &mut Session, name: &str, scope: &str, gap: &str) {
    s.run("rules.set", json!({"name": name, "kind": "Clearance", "scope1": scope, "scope2": "All", "values": {"GAP": gap}})).unwrap();
}

const NET_SCOPES: [&str; 6] = ["InNet('USB_P')", "Net = 'usb_p'", "Net Like '*_P'", "InNetClass('Fine')", "InDifferentialPair('USB')", "InNet('USB_P') and not InNet('USB_N')"];

#[test]
fn a_smaller_gap_for_a_net_holds_on_a_panel() {
    for scope in NET_SCOPES {
        let mut s = two_tracks();
        rule(&mut s, "Clearance", "All", "0.2mm");
        let before = panel(&mut s);
        assert_eq!((clearance(&mut s, 0, ""), clearance(&mut s, before, "")), (1, 2), "without the rule");
        rule(&mut s, "Close", scope, "0.1mm");
        let pi = panel(&mut s);
        assert_eq!((clearance(&mut s, 0, ""), clearance(&mut s, pi, "")), (0, 0), "{scope}");
    }
}

#[test]
fn a_wider_gap_for_a_net_is_checked_on_a_panel() {
    for scope in NET_SCOPES {
        let mut s = two_tracks();
        rule(&mut s, "Clearance", "All", "0.1mm");
        rule(&mut s, "Wide", scope, "0.3mm");
        let pi = panel(&mut s);
        assert_eq!((clearance(&mut s, 0, "Wide"), clearance(&mut s, pi, "Wide")), (1, 2), "{scope}");
    }
}

#[test]
fn a_scope_that_leaves_a_net_out_leaves_it_out_on_a_panel() {
    for scope in ["Net <> 'USB_P' and Net <> 'USB_N'", "not InNet('USB_P') and not InNet('USB_N')", "not InNetClass('Fine')"] {
        let mut s = two_tracks();
        rule(&mut s, "Clearance", "All", "0.1mm");
        rule(&mut s, "Wide", scope, "0.3mm");
        let pi = panel(&mut s);
        assert_eq!((clearance(&mut s, 0, "Wide"), clearance(&mut s, pi, "Wide")), (0, 0), "{scope}");
    }
}

#[test]
fn a_gap_for_a_part_is_checked_on_a_panel() {
    let script: Value = serde_json::from_str(include_str!("../../../examples/led-board/design.json")).unwrap();
    for scope in ["InComponent('R1')", "Designator = 'R1'", "InComponentClass('Grp')", "Name = 'R1-1'"] {
        let mut s = coppercraft_engine::session();
        s.run_script(&script).unwrap();
        s.run("pcb.component_class.set", json!({"name": "Grp", "components": ["R1"]})).unwrap();
        rule(&mut s, "Wide", scope, "1mm");
        let pi = panel(&mut s);
        let one = clearance(&mut s, 0, "Wide");
        assert!(one > 0, "{scope}: nothing on the board to find");
        assert_eq!(clearance(&mut s, pi, "Wide"), 2 * one, "{scope}");
    }
}

/// A net of the board named like a copy's (`SPI_1`) is not taken for a copy of `SPI`.
#[test]
fn a_net_that_only_looks_like_a_copy_is_not_one() {
    let mut s = two_tracks();
    s.run("pcb.place.line", json!({"board": 0, "layer": 0, "points": [["5mm", "5mm"], ["10mm", "5mm"]], "width": "0.2mm", "net": "SPI_1"})).unwrap();
    s.run("pcb.place.line", json!({"board": 0, "layer": 0, "points": [["5mm", "5.35mm"], ["10mm", "5.35mm"]], "width": "0.2mm", "net": "SPI"})).unwrap();
    rule(&mut s, "Clearance", "All", "0.1mm");
    rule(&mut s, "Wide", "InNet('SPI_1') and not InNet('SPI')", "0.3mm");
    let pi = panel(&mut s);
    assert_eq!((clearance(&mut s, 0, "Wide"), clearance(&mut s, pi, "Wide")), (1, 2));
}
