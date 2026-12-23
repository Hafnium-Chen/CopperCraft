//! Each new kind fires on a small sheet, names the spot, and a No ERC marker there waives it.

use super::bus::{Bus, bus};
use crate::Session;
use coppercraft_model::sch;
use serde_json::{Value, json};

const MIL: i64 = 25_400;

fn top() -> Session {
    let mut s = crate::session();
    s.run("sch.sheet.add", json!({"name": "Top"})).unwrap();
    s
}

fn violations(s: &mut Session, kind: &str) -> Vec<Value> {
    s.run("sch.erc", json!({})).unwrap()["violations"].as_array().unwrap().iter().filter(|v| v["kind"] == kind).cloned().collect()
}

fn kinds(s: &mut Session) -> Vec<String> {
    s.run("sch.erc", json!({})).unwrap()["violations"].as_array().unwrap().iter().map(|v| v["kind"].as_str().unwrap().to_string()).collect()
}

fn wire(s: &mut Session, a: (i64, i64), b: (i64, i64)) {
    s.run("sch.place.wire", json!({"sheet": 0, "points": [[a.0 * MIL, a.1 * MIL], [b.0 * MIL, b.1 * MIL]]})).unwrap();
}

fn label(s: &mut Session, at: (i64, i64), text: &str) {
    s.run("sch.place.net_label", json!({"sheet": 0, "at": [at.0 * MIL, at.1 * MIL], "text": text})).unwrap();
}

/// A wire from (1000, 1000) to (3000, 1000) mil named N, so its ends are meant.
fn named_wire(s: &mut Session) {
    wire(s, (1000, 1000), (3000, 1000));
    label(s, (1100, 1000), "N");
}

fn components(s: &mut Session, mut edit: impl FnMut(usize, &mut sch::Component)) {
    let parts = s.project.sheets[0].items.iter_mut().filter_map(|i| if let sch::Kind::Component(c) = &mut i.kind { Some(c) } else { None });
    for (i, c) in parts.enumerate() {
        edit(i, c);
    }
}

fn pin(s: &Session, pin: &str) -> (i64, i64) {
    let at = super::super::pins(&s.project)[&("R1".to_string(), pin.to_string())].at;
    (at.x, at.y)
}

/// R1 with a wire 3000 mil to the left out of pin 1, named N1: a net with a pin, so directives on
/// it land on a net. Returns pin 1; `x - k * MIL` is on the wire.
fn pin_wire(s: &mut Session) -> (i64, i64) {
    s.run("sch.place.part", json!({"sheet": 0, "at": ["5000mil", "2000mil"], "part": "RES-0603", "designator": "R1"})).unwrap();
    let p = pin(s, "1");
    s.run("sch.place.wire", json!({"sheet": 0, "points": [[p.0, p.1], [p.0 - 3000 * MIL, p.1]]})).unwrap();
    s.run("sch.place.net_label", json!({"sheet": 0, "at": [p.0 - 200 * MIL, p.1], "text": "N1"})).unwrap();
    p
}

fn set(s: &mut Session, at: (i64, i64), params: Value) {
    s.run("sch.place.directives.parameter_set", json!({"sheet": 0, "at": [at.0, at.1], "params": params})).unwrap();
}

fn pair(s: &mut Session, at: (i64, i64), name: &str, polarity: &str) {
    s.run("sch.place.directives.differential_pair", json!({"sheet": 0, "at": [at.0, at.1], "name": name, "polarity": polarity})).unwrap();
}

fn spi(s: &mut Session) -> sch::HarnessConnector {
    s.run("sch.harness.type", json!({"name": "SPI", "signals": ["SCK", "MOSI"]})).unwrap();
    s.run("sch.place.harness_connector", json!({"sheet": 0, "at": ["1000mil", "3000mil"], "type": "SPI", "side": "right"})).unwrap();
    s.project.sheets[0].items.iter().find_map(|i| if let sch::Kind::HarnessConnector(c) = &i.kind { Some(c.clone()) } else { None }).unwrap()
}

fn connectors(s: &mut Session, type_name: &str) {
    for item in &mut s.project.sheets[0].items {
        if let sch::Kind::HarnessConnector(c) = &mut item.kind {
            c.type_name = type_name.into();
        }
    }
}

/// A sheet symbol Sub on Top with entry IN, and its sheet below with port IN.
fn child(s: &mut Session) -> Value {
    let sym = s.run("sch.place.sheet_symbol", json!({"sheet": 0, "at": ["1000mil", "3000mil"], "name": "Sub", "file": "Sub.SchDoc", "entries": [{"name": "IN", "side": "left", "offset": "200mil", "io": "input"}]})).unwrap();
    s.run("sch.design.create_sheet_from_symbol", json!({"sheet": 0, "id": sym["id"]})).unwrap();
    sym
}

type Fixture = fn(&mut Session);

/// One sheet per kind a No ERC marker can waive.
fn waivable() -> Vec<(&'static str, Fixture)> {
    vec![
        ("bus_range_syntax", |s| {
            named_wire(s);
            label(s, (1500, 1000), "D[0.7]");
        }),
        ("bus_illegal_range", |s| {
            named_wire(s);
            label(s, (1500, 1000), "D[-1..3]");
        }),
        ("bus_ordering", |s| {
            named_wire(s);
            label(s, (1500, 1000), "A[0..7]");
            label(s, (2500, 1000), "A[7..0]");
        }),
        ("bus_index_out_of_range", |s| {
            s.run("sch.place.bus", json!({"sheet": 0, "points": [["1000mil", "3000mil"], ["3000mil", "3000mil"]]})).unwrap();
            label(s, (1500, 3000), "P[0..3]");
            s.run("sch.place.bus_entry", json!({"sheet": 0, "at": ["2100mil", "2900mil"], "dir": "up_left"})).unwrap();
            wire(s, (2100, 2900), (2800, 2900));
            label(s, (2500, 2900), "P9");
        }),
        ("bus_wire_mismatch", |s| {
            s.run("sch.place.bus", json!({"sheet": 0, "points": [["1000mil", "3000mil"], ["3000mil", "3000mil"]]})).unwrap();
            wire(s, (2000, 3000), (2000, 2000));
        }),
        ("floating_net_label", |s| label(s, (1500, 3000), "LOOSE")),
        ("floating_power_object", |s| {
            s.run("sch.place.power_port", json!({"sheet": 0, "at": ["1500mil", "3000mil"], "net": "VCC"})).unwrap();
        }),
        ("unconnected_wire", |s| wire(s, (1000, 1000), (3000, 1000))),
        ("floating_directive", |s| set(s, (2000 * MIL, 4000 * MIL), json!({"Width": "10mil"}))),
        ("net_parameter_no_name", |s| {
            let p = pin_wire(s);
            set(s, (p.0 - 1000 * MIL, p.1), json!({"": "5"}));
        }),
        ("net_parameter_no_value", |s| {
            let p = pin_wire(s);
            set(s, (p.0 - 1000 * MIL, p.1), json!({"Width": ""}));
        }),
        ("parameter_value_conflict", |s| {
            let p = pin_wire(s);
            set(s, (p.0 - 1000 * MIL, p.1), json!({"Width": "10mil"}));
            set(s, (p.0 - 2000 * MIL, p.1), json!({"Width": "20mil"}));
        }),
        ("diff_pair_missing_negative", |s| {
            let p = pin_wire(s);
            pair(s, (p.0 - 1000 * MIL, p.1), "USB", "positive");
        }),
        ("diff_pair_missing_positive", |s| {
            let p = pin_wire(s);
            pair(s, (p.0 - 1000 * MIL, p.1), "USB", "negative");
        }),
        ("diff_pair_multiple", |s| {
            let p = pin_wire(s);
            pair(s, (p.0 - 1000 * MIL, p.1), "USB", "positive");
            pair(s, (p.0 - 2000 * MIL, p.1), "ETH", "positive");
        }),
        ("diff_pair_polarity_inverted", |s| {
            s.run("sch.place.part", json!({"sheet": 0, "at": ["5000mil", "2000mil"], "part": "RES-0603", "designator": "R1"})).unwrap();
            components(s, |_, c| {
                c.symbol.pins[0].name = "D+".into();
                c.symbol.pins[1].name = "D-".into();
            });
            // Pin 1 (D+) gets the negative net, pin 2 (D-) the positive one.
            let (p1, p2) = (pin(s, "1"), pin(s, "2"));
            for (p, other, net, polarity) in [(p1, p2, "USB_N", "negative"), (p2, p1, "USB_P", "positive")] {
                let (dx, dy) = ((p.0 - other.0).signum() * MIL, (p.1 - other.1).signum() * MIL);
                s.run("sch.place.wire", json!({"sheet": 0, "points": [[p.0, p.1], [p.0 + 600 * dx, p.1 + 600 * dy]]})).unwrap();
                s.run("sch.place.net_label", json!({"sheet": 0, "at": [p.0 + 200 * dx, p.1 + 200 * dy], "text": net})).unwrap();
                pair(s, (p.0 + 400 * dx, p.1 + 400 * dy), "USB", polarity);
            }
        }),
        ("missing_child_sheet", |s| {
            s.run("sch.place.sheet_symbol", json!({"sheet": 0, "at": ["1000mil", "3000mil"], "name": "Nowhere", "file": "Nowhere.SchDoc", "entries": []})).unwrap();
        }),
        ("ambiguous_sheet_path", |s| {
            for name in ["One", "Two"] {
                s.run("sch.sheet.add", json!({"name": name})).unwrap();
            }
            s.project.sheets[1].file = "Sub.SchDoc".into();
            s.project.sheets[2].file = "Sub.kicad_sch".into();
            s.run("sch.place.sheet_symbol", json!({"sheet": 0, "at": ["1000mil", "3000mil"], "name": "Sub", "file": "Sub.sch", "entries": []})).unwrap();
        }),
        ("sheet_name_clash", |s| {
            s.run("sch.sheet.add", json!({"name": "Sub"})).unwrap();
            for x in ["1000mil", "5000mil"] {
                s.run("sch.place.sheet_symbol", json!({"sheet": 0, "at": [x, "3000mil"], "name": "Sub", "file": "Sub.SchDoc", "entries": []})).unwrap();
            }
        }),
        ("sheet_symbol_duplicate_entry", |s| {
            let entry = |offset: &str| json!({"name": "IN", "side": "left", "offset": offset, "io": "input"});
            s.run("sch.place.sheet_symbol", json!({"sheet": 0, "at": ["1000mil", "3000mil"], "name": "Sub", "file": "Sub.SchDoc", "entries": [entry("200mil"), entry("400mil")]})).unwrap();
        }),
        ("port_not_linked", |s| {
            child(s);
            s.run("sch.place.port", json!({"sheet": 1, "at": ["3000mil", "1000mil"], "name": "NOPE"})).unwrap();
        }),
        ("duplicate_ports", |s| {
            s.run("sch.erc.set_level", json!({"kind": "duplicate_ports", "level": "Warning"})).unwrap();
            for x in ["1000mil", "3000mil"] {
                s.run("sch.place.port", json!({"sheet": 0, "at": [x, "1000mil"], "name": "CLK"})).unwrap();
            }
        }),
        ("component_duplicate_pins", |s| {
            s.run("sch.place.part", json!({"sheet": 0, "at": ["2000mil", "2000mil"], "part": "RES-0603", "designator": "R1"})).unwrap();
            components(s, |_, c| c.symbol.pins.push(c.symbol.pins[0].clone()));
        }),
        ("pin_visibility_mismatch", |s| {
            for (x, d) in [("2000mil", "R1"), ("5000mil", "R2")] {
                s.run("sch.place.part", json!({"sheet": 0, "at": [x, "2000mil"], "part": "RES-0603", "designator": d})).unwrap();
            }
            components(s, |i, c| {
                c.designator = "R1".into();
                c.symbol.pins[0].hidden = i == 0;
            });
        }),
        ("harness_missing_type", |s| {
            spi(s);
            connectors(s, "");
        }),
        ("harness_unknown_type", |s| {
            spi(s);
            connectors(s, "NoSuchType");
        }),
        ("harness_on_wire", |s| {
            s.run("sch.place.signal_harness", json!({"sheet": 0, "points": [["1000mil", "1000mil"], ["3000mil", "1000mil"]]})).unwrap();
            wire(s, (2000, 1000), (2000, 2000));
        }),
        ("bus_on_harness", |s| {
            s.run("sch.place.signal_harness", json!({"sheet": 0, "points": [["1000mil", "1000mil"], ["3000mil", "1000mil"]]})).unwrap();
            s.run("sch.place.bus", json!({"sheet": 0, "points": [["2000mil", "1000mil"], ["2000mil", "2000mil"]]})).unwrap();
        }),
        ("harness_on_bus", |s| {
            s.run("sch.place.bus", json!({"sheet": 0, "points": [["1000mil", "1000mil"], ["3000mil", "1000mil"]]})).unwrap();
            s.run("sch.place.signal_harness", json!({"sheet": 0, "points": [["2000mil", "1000mil"], ["2000mil", "2000mil"]]})).unwrap();
        }),
        ("harness_invalid_connection", |s| {
            let e = coppercraft_connect::harness::exit_point(&spi(s));
            s.run("sch.place.wire", json!({"sheet": 0, "points": [[e.x, e.y], [e.x + 500 * MIL, e.y]]})).unwrap();
        }),
        ("harness_unconnected_entry", |s| {
            spi(s);
        }),
    ]
}

#[test]
fn each_new_kind_fires_with_a_place_and_a_fix_and_a_no_erc_marker_waives_it() {
    let cases = waivable();
    let mut failures: Vec<String> = vec![];
    for (kind, build) in &cases {
        let mut s = top();
        build(&mut s);
        let found = violations(&mut s, kind);
        let Some(v) = found.first() else {
            failures.push(format!("{kind}: does not fire: {:?}", kinds(&mut s)));
            continue;
        };
        if v["title"] != super::title(kind) || v["fix"].as_str().is_none_or(str::is_empty) || v["at"].is_null() || v["objects"].as_array().is_none_or(Vec::is_empty) {
            failures.push(format!("{kind}: needs a title, a fix, a place and its objects: {v}"));
        }
        let marker = json!({"sheet": v["items"][0]["sheet"], "at": [v["at"]["x"], v["at"]["y"]], "violation": kind});
        if let Err(e) = s.run("sch.place.no_erc", marker) {
            failures.push(format!("{kind}: marker refused: {e}"));
        } else if violations(&mut s, kind).len() >= found.len() {
            failures.push(format!("{kind}: a No ERC marker at its place does not waive it"));
        }
    }
    assert!(failures.is_empty(), "{} kinds fail:\n{}", failures.len(), failures.join("\n"));
    // Every kind a marker can newly be told to waive has a fixture above.
    let old = ["unconnected_pin", "single_pin_net", "undriven_input", "power_without_source", "output_conflict", "pin_conflict", "wire_through_pin", "sheet_entry_no_port", "bus_width_mismatch", "connections"];
    for (rule, _) in super::NO_ERC_RULES.iter().filter(|r| !old.contains(&r.0)) {
        assert!(cases.iter().any(|c| c.0 == *rule), "no fixture for {rule}");
        assert_ne!(super::title(rule), *rule, "{rule} has a name in Project Options");
    }
}

#[test]
fn project_wide_kinds_fire() {
    let mut s = top();
    s.run("sch.harness.type", json!({"name": "SPI", "signals": ["SCK", "MOSI"]})).unwrap();
    s.project.harness_types.push(sch::HarnessType { name: "SPI".into(), signals: vec!["SCK".into()] });
    let v = violations(&mut s, "harness_conflicting_definition");
    assert_eq!(v.len(), 1, "{:?}", kinds(&mut s));
    assert!(v[0]["message"].as_str().unwrap().contains("SPI") && v[0]["fix"].as_str().unwrap().contains("sch.harness.type"));

    let mut s = top();
    s.run("sch.sheet.add", json!({"name": "Other"})).unwrap();
    s.project.sheets[0].file = "One.SchDoc".into();
    s.project.sheets[1].file = "one.schdoc".into();
    assert_eq!(violations(&mut s, "duplicate_project_files").len(), 1);

    // A second sheet with a circuit and no sheet symbol above it, beside a real hierarchy.
    let mut s = top();
    child(&mut s);
    assert!(violations(&mut s, "multiple_top_level").is_empty(), "{:?}", kinds(&mut s));
    s.run("sch.sheet.add", json!({"name": "Stray"})).unwrap();
    s.run("sch.place.part", json!({"sheet": 2, "at": ["2000mil", "2000mil"], "part": "RES-0603", "designator": "R9"})).unwrap();
    let v = violations(&mut s, "multiple_top_level");
    assert_eq!(v.len(), 1);
    assert!(v[0]["message"].as_str().unwrap().contains("Top, Stray"), "{}", v[0]);
}

#[test]
fn bus_names_are_classified() {
    assert_eq!(bus("D0"), Bus::Plain);
    assert_eq!(bus("D[0..7]"), Bus::Range { prefix: "D", first: 0, last: 7, suffix: "" });
    assert_eq!(bus("D[7..0]"), Bus::Range { prefix: "D", first: 7, last: 0, suffix: "" });
    // The compiler expands text after the range too: D0_A to D7_A.
    assert_eq!(bus("D[0..7]_A"), Bus::Range { prefix: "D", first: 0, last: 7, suffix: "_A" });
    assert_eq!(coppercraft_connect::expand("D[0..7]_A").len(), 8);
    for bad in ["D[0.1]", "D[1-0]", "D[0,1]", "D[..1]", "D[0..]", "D[0..7", "[0..7]", "D0]", "D[0..1][2..3]"] {
        assert_eq!(bus(bad), Bus::Syntax, "{bad}");
    }
    assert_eq!(bus("D[-1..3]"), Bus::Negative);
}

#[test]
fn a_range_one_wide_and_a_bus_with_a_suffix_are_not_bus_mistakes() {
    let mut s = top();
    named_wire(&mut s);
    // One wide has no direction, so it does not run against A[7..0]; a suffix is a valid bus.
    for (x, text) in [(1500, "A[3..3]"), (2000, "A[7..0]"), (2500, "D[0..7]_A")] {
        label(&mut s, (x, 1000), text);
    }
    let k = kinds(&mut s);
    assert!(!k.iter().any(|x| x.starts_with("bus_")), "{k:?}");
}

#[test]
fn labels_and_power_ports_float_only_where_the_netlist_drops_them() {
    let mut s = top();
    s.run("sch.place.part", json!({"sheet": 0, "at": ["5000mil", "2000mil"], "part": "RES-0603", "designator": "R1"})).unwrap();
    let (p1, p2) = (pin(&s, "1"), pin(&s, "2"));
    // On a pin end with no wire: both name the pin's net.
    s.run("sch.place.net_label", json!({"sheet": 0, "at": [p1.0, p1.1], "text": "SIG"})).unwrap();
    s.run("sch.place.power_port", json!({"sheet": 0, "at": [p2.0, p2.1], "net": "GND"})).unwrap();
    // A label on a signal harness names the harness.
    s.run("sch.place.signal_harness", json!({"sheet": 0, "points": [["1000mil", "5000mil"], ["3000mil", "5000mil"]]})).unwrap();
    label(&mut s, (2000, 5000), "CTRL");
    let k = kinds(&mut s);
    assert!(!k.iter().any(|x| x == "floating_net_label" || x == "floating_power_object"), "{k:?}");
    let nets = coppercraft_connect::netlist(&s.project);
    assert!(nets.get("SIG").is_some() && nets.get("GND").is_some(), "the labels the check accepts are nets");
    // A power port on a signal harness connects nothing: a harness is not a wire.
    s.run("sch.place.power_port", json!({"sheet": 0, "at": ["2500mil", "5000mil"], "net": "VCC"})).unwrap();
    assert_eq!(violations(&mut s, "floating_power_object").len(), 1);
}

#[test]
fn ports_that_join_by_name_need_no_sheet_entry() {
    let port = |s: &mut Session, name: &str| s.run("sch.place.port", json!({"sheet": 1, "at": ["3000mil", "1000mil"], "name": name})).unwrap();
    // An off-sheet connector joins its name on every sheet.
    let mut s = top();
    child(&mut s);
    let id = port(&mut s, "LINK")["id"].as_u64().unwrap();
    for item in &mut s.project.sheets[1].items {
        let own = item.id.0 == id;
        if let sch::Kind::Port(x) = &mut item.kind && own {
            x.io = sch::PortIo::OffSheet;
        }
    }
    assert!(violations(&mut s, "port_not_linked").is_empty());
    // With ports global, a port joins its name everywhere; in a hierarchy it needs its entry.
    let mut s = top();
    child(&mut s);
    port(&mut s, "NOPE");
    s.run("sch.set_net_scope", json!({"scope": "Flat"})).unwrap();
    assert!(violations(&mut s, "port_not_linked").is_empty());
    s.run("sch.set_net_scope", json!({"scope": "Hierarchical"})).unwrap();
    let v = violations(&mut s, "port_not_linked");
    assert_eq!(v.len(), 1, "IN has its entry, NOPE has none");
    assert!(v[0]["message"].as_str().unwrap().contains("NOPE") && v[0]["fix"].as_str().unwrap().contains("sch.place.sheet_entry"));
    // No sheet symbol anywhere: ports are how flat sheets join.
    let mut s = top();
    s.run("sch.sheet.add", json!({"name": "Second"})).unwrap();
    port(&mut s, "NOPE");
    assert!(violations(&mut s, "port_not_linked").is_empty());
}

#[test]
fn markers_on_a_wire_or_for_connections_cover_more_than_their_own_point() {
    // A marker in the middle of a wire waives the wire's open ends.
    let mut s = top();
    wire(&mut s, (1000, 1000), (3000, 1000));
    assert_eq!(violations(&mut s, "unconnected_wire").len(), 2);
    s.run("sch.place.no_erc", json!({"sheet": 0, "at": ["2000mil", "1000mil"], "violation": "unconnected_wire"})).unwrap();
    assert!(violations(&mut s, "unconnected_wire").is_empty());
    // `connections` waives the pin and wiring kinds at its pin, and nothing else.
    let mut s = top();
    s.run("sch.place.part", json!({"sheet": 0, "at": ["2000mil", "2000mil"], "part": "RES-0603", "designator": "R1"})).unwrap();
    label(&mut s, (1500, 4000), "LOOSE");
    assert_eq!(violations(&mut s, "unconnected_pin").len(), 2);
    s.run("sch.place.no_erc", json!({"pin": "R1.1", "violation": "connections"})).unwrap();
    assert_eq!(violations(&mut s, "unconnected_pin").len(), 1, "only the marked pin");
    s.run("sch.place.no_erc", json!({"sheet": 0, "at": ["1500mil", "4000mil"], "violation": "connections"})).unwrap();
    assert_eq!(violations(&mut s, "floating_net_label").len(), 1, "a floating label is not a connection violation");
}

#[test]
fn a_marker_on_a_pin_end_stays_on_that_pin() {
    let mut s = top();
    s.run("sch.place.part", json!({"sheet": 0, "at": ["5000mil", "2000mil"], "part": "RES-0603", "designator": "R1"})).unwrap();
    let p = pin(&s, "1");
    s.run("sch.place.wire", json!({"sheet": 0, "points": [[p.0, p.1], [p.0 - 3000 * MIL, p.1]]})).unwrap();
    assert_eq!(violations(&mut s, "unconnected_wire").len(), 1);
    s.run("sch.place.no_erc", json!({"pin": "R1.1"})).unwrap();
    assert_eq!(violations(&mut s, "unconnected_wire").len(), 1, "the marker on the pin does not cover the far end of its wire");
}

#[test]
fn a_unit_placed_twice_is_a_duplicate_sub_part() {
    let mut s = top();
    for (x, d) in [("2000mil", "U1"), ("5000mil", "U2")] {
        s.run("sch.place.part", json!({"sheet": 0, "at": [x, "2000mil"], "part": "RES-0603", "designator": d})).unwrap();
    }
    components(&mut s, |_, c| {
        c.designator = "U1".into();
        c.part_count = 2;
        c.part = 1;
    });
    let k = kinds(&mut s);
    assert!(k.iter().any(|x| x == "duplicate_sub_parts") && !k.iter().any(|x| x == "duplicate_designator"), "{k:?}");
}

#[test]
fn waived_violations_are_listed_on_request_and_not_counted() {
    let mut s = top();
    label(&mut s, (1500, 3000), "LOOSE");
    s.run("sch.place.no_erc", json!({"sheet": 0, "at": ["1500mil", "3000mil"], "violation": "floating_net_label"})).unwrap();
    let plain = s.run("sch.erc", json!({})).unwrap();
    assert!(plain.get("suppressed").is_none());
    assert!(!plain["violations"].as_array().unwrap().iter().any(|v| v["kind"] == "floating_net_label"));
    let all = s.run("sch.erc", json!({"show_suppressed": true})).unwrap();
    let waived = all["suppressed"].as_array().unwrap();
    assert_eq!(waived.len(), 1);
    assert_eq!(waived[0]["kind"], "floating_net_label");
    assert_eq!(waived[0]["title"], "Net label on nothing");
    assert_eq!(all["violations"], plain["violations"], "waived rows are apart from the live ones");
    assert_eq!((&all["errors"], &all["warnings"]), (&plain["errors"], &plain["warnings"]));
}
