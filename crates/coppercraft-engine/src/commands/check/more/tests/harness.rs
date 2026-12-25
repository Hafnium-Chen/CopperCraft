//! Harnesses that meet a wire, a bus or the box of a connector, and harnesses with no type.

use super::*;

/// Sheet symbol Sub on Top with entry SPI at its left, and port SPI on its sheet below. Returns where the entry is.
fn spi_below(s: &mut Session) -> (i64, i64) {
    let sym = s.run("sch.place.sheet_symbol", json!({"sheet": 0, "at": ["3000mil", "6000mil"], "name": "Sub", "file": "Sub.SchDoc", "entries": [{"name": "SPI", "side": "left", "offset": "200mil", "io": "unspecified"}]})).unwrap();
    s.run("sch.design.create_sheet_from_symbol", json!({"sheet": 0, "id": sym["id"]})).unwrap();
    s.project.sheets[0].items.iter().find_map(|i| if let sch::Kind::SheetSymbol(ss) = &i.kind { Some(coppercraft_connect::entry_point(ss, &ss.entries[0])) } else { None }).map(|p| (p.x, p.y)).unwrap()
}

/// An SPI connector on the sheet below, with its exit on the port.
fn connector_below(s: &mut Session) {
    let port = s.project.sheets[1].items.iter().find_map(|i| if let sch::Kind::Port(x) = &i.kind { Some(coppercraft_connect::port_ends(x)[0]) } else { None }).unwrap();
    let hc = spi(s);
    let exit = coppercraft_connect::harness::exit_point(&hc);
    s.run("sch.place.harness_connector", json!({"sheet": 1, "at": [port.x - 1000 * MIL - (exit.x - hc.at.x), port.y + (hc.at.y - exit.y)], "type": "SPI", "side": "right"})).unwrap();
    s.run("sch.place.signal_harness", json!({"sheet": 1, "points": [[port.x - 1000 * MIL, port.y], [port.x, port.y]]})).unwrap();
}

/// The sheet below takes a harness to its port; above, a wire or a bus on the entry loses it.
#[test]
fn a_sheet_entry_with_a_harness_below_it_needs_a_harness_above() {
    for (line, kind) in [("sch.place.wire", "harness_on_wire"), ("sch.place.bus", "harness_on_bus"), ("sch.place.signal_harness", "")] {
        let mut s = top();
        let at = spi_below(&mut s);
        connector_below(&mut s);
        s.run(line, json!({"sheet": 0, "points": [[at.0, at.1], [at.0 - 1000 * MIL, at.1]]})).unwrap();
        for k in ["harness_on_wire", "harness_on_bus"] {
            let v = violations(&mut s, k);
            assert_eq!(v.len(), usize::from(k == kind), "{line}: {v:?}");
            assert!(v.iter().all(|v| v["severity"] == "error" && v["message"].as_str().unwrap().contains("sheet entry SPI") && v["message"].as_str().unwrap().contains("carries harness SPI")), "{v:?}");
        }
    }
}

/// A harness between a port and a sheet entry has a type only from a connector somewhere.
#[test]
fn a_harness_that_reaches_no_connector_has_no_type() {
    let mut s = top();
    let at = spi_below(&mut s);
    s.run("sch.place.signal_harness", json!({"sheet": 0, "points": [[at.0, at.1], [at.0 - 1000 * MIL, at.1]]})).unwrap();
    let v = violations(&mut s, "harness_missing_type");
    assert!(v.len() == 1 && v[0]["severity"] == "fatal" && v[0]["message"].as_str().unwrap().contains("sheet entry SPI"), "{v:?}");
    connector_below(&mut s);
    assert!(violations(&mut s, "harness_missing_type").is_empty());
}

#[test]
fn a_bus_name_on_a_harness_is_named() {
    let mut s = top();
    s.run("sch.place.signal_harness", json!({"sheet": 0, "points": [["1000mil", "1000mil"], ["3000mil", "1000mil"]]})).unwrap();
    label(&mut s, (1500, 1000), "SPI");
    assert!(violations(&mut s, "bus_on_harness").is_empty());
    label(&mut s, (2000, 1000), "D[0..7]");
    let v = violations(&mut s, "bus_on_harness");
    assert!(v.len() == 1 && v[0]["message"].as_str().unwrap().contains("net label D[0..7]"), "{v:?}");
}

/// Lines that stop on the box of a connector: on an entry and past it are fine, and so is a harness on the exit.
#[test]
fn a_line_that_ends_on_a_connector_away_from_its_entries_joins_nothing() {
    let mut s = top();
    let hc = spi(&mut s);
    let exit = coppercraft_connect::harness::exit_point(&hc);
    let entry = coppercraft_connect::harness::entry_point(&hc, &hc.entries[0]);
    let far = |p: coppercraft_model::geom::Point, by: i64| json!([p.x + by * MIL, p.y]);
    s.run("sch.place.wire", json!({"sheet": 0, "points": [[entry.x, entry.y], far(entry, -500)]})).unwrap();
    s.run("sch.place.signal_harness", json!({"sheet": 0, "points": [[exit.x, exit.y], far(exit, 1000)]})).unwrap();
    assert!(violations(&mut s, "harness_invalid_connection").is_empty());
    let side = coppercraft_model::geom::pt(hc.at.x + 100 * MIL, hc.at.y);
    for line in ["sch.place.wire", "sch.place.bus", "sch.place.signal_harness"] {
        s.run(line, json!({"sheet": 0, "points": [[side.x, side.y], [side.x, side.y + 500 * MIL]]})).unwrap();
    }
    let v = violations(&mut s, "harness_invalid_connection");
    assert_eq!(v.len(), 3, "{v:?}");
    assert!(v.iter().all(|v| v["at"] == json!({"x": side.x, "y": side.y})), "{v:?}");
}
