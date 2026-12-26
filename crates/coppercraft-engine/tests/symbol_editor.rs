//! The schematic symbol editor end to end: a two-unit symbol built by commands, saved to the
//! project's .cclib, read back by a fresh session, placed, wired and checked by ERC.

use coppercraft_engine::Session;
use serde_json::json;

#[test]
fn a_symbol_built_by_commands_is_saved_reloaded_placed_wired_and_checked() {
    let dir = std::env::temp_dir().join(format!("coppercraft-symed-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let prj = dir.join("buf.ccprj");
    let mut s = coppercraft_engine::session();
    s.run("project.new", json!({"name": "Buf"})).unwrap();
    s.run("sch.sheet.add", json!({"name": "Main"})).unwrap();
    s.run("project.save", json!({"path": prj})).unwrap();

    // Unit A: a box, an input on the left, an output on the right and a label.
    s.run("part.new", json!({"id": "DUALBUF", "prefix": "U", "description": "Dual buffer"})).unwrap();
    s.run("part.shape.add", json!({"part": "DUALBUF", "shape": "rect", "a": ["-200mil", "200mil"], "b": ["200mil", "-200mil"]})).unwrap();
    let r = s.run("part.pin.add", json!({"part": "DUALBUF", "at": ["-400mil", "0mil"], "side": "left", "name": "IN", "type": "in", "length": "200mil"})).unwrap();
    assert_eq!(r["pin"], "1");
    s.run("part.pin.add", json!({"part": "DUALBUF", "at": ["400mil", "0mil"], "side": "right", "name": "OUT", "type": "out", "length": "200mil"})).unwrap();
    s.run("part.shape.add", json!({"part": "DUALBUF", "shape": "text", "at": ["0mil", "0mil"], "text": "BUF", "justify": "middle_centre"})).unwrap();

    // Unit B copies A's body, then gets its own pins 3 and 4.
    let u = s.run("part.unit.add", json!({"part": "DUALBUF", "copy": 1})).unwrap();
    assert_eq!(u["unit"], 2);
    // Saving with an empty unit is refused with the fix, and changes nothing.
    let e = s.run("part.save", json!({"part": "DUALBUF"})).unwrap_err().to_string();
    assert!(e.contains("unit 2") && e.contains("part.unit.remove"), "{e}");
    s.run("part.pin.add", json!({"part": "DUALBUF", "unit": 2, "at": ["-400mil", "0mil"], "side": "left", "name": "IN", "type": "in", "length": "200mil"})).unwrap();
    s.run("part.pin.add", json!({"part": "DUALBUF", "unit": 2, "at": ["400mil", "0mil"], "side": "right", "name": "OUT", "type": "out", "length": "200mil"})).unwrap();
    // Pin numbers are unique across units, and units are counted from 1.
    let e = s.run("part.pin.add", json!({"part": "DUALBUF", "unit": 2, "at": [0, 0], "number": "1"})).unwrap_err().to_string();
    assert!(e.contains("already has pin 1"), "{e}");
    let e = s.run("part.pin.add", json!({"part": "DUALBUF", "unit": 3, "at": [0, 0]})).unwrap_err().to_string();
    assert!(e.contains("2 units") && e.contains("part.unit.add"), "{e}");
    // A pin found on unit B can be changed and hidden by number.
    s.run("part.pin.set", json!({"part": "DUALBUF", "pin": "4", "name": "Y"})).unwrap();
    // Undo covers units: undoing the rename and redoing it.
    s.undo().unwrap();
    assert_eq!(pin_name(&s, "4"), "OUT");
    s.redo().unwrap();
    assert_eq!(pin_name(&s, "4"), "Y");
    let got = s.run("part.get", json!({"part": "DUALBUF"})).unwrap();
    assert_eq!(got["units"].as_array().unwrap().len(), 2, "{got}");

    s.run("part.pad.array", json!({"part": "DUALBUF", "at": ["0mm", "0mm"], "count": 4, "pitch": ["1.27mm", "0mm"], "size": ["0.6mm", "1.5mm"]})).unwrap();
    let saved = s.run("part.save", json!({"part": "DUALBUF"})).unwrap();
    assert!(saved.get("warning").is_none(), "every pin has its pad: {saved}");
    assert_eq!(saved["units"], 2);

    // A fresh session reads the part back from <project>.cclib exactly as built.
    let lib = coppercraft_parts::cclib::load(&dir.join("buf.cclib")).unwrap();
    let back = lib.iter().find(|p| p.id == "DUALBUF").expect("saved into the project library");
    assert_eq!(back.unit_count(), 2);
    assert_eq!(back.symbol, back.units[0], "the first unit is the part's symbol");
    assert!(back.units[0].shapes.iter().any(|x| matches!(x, coppercraft_model::sch::Shape::Text(t) if t.text == "BUF")));
    assert_eq!(back.units[1].pins.iter().map(|p| p.number.as_str()).collect::<Vec<_>>(), ["3", "4"]);
    assert!(back.verified.is_none(), "a part drawn by hand is unverified");
    let mut s = coppercraft_engine::session();
    s.run("project.open", json!({"path": prj})).unwrap();
    assert_eq!(s.library.get("DUALBUF").map(|p| p.unit_count()), Some(2));

    // Place both units as U1, wire A's output into B's input, and ERC it.
    s.run("sch.place.part", json!({"sheet": 0, "part": "DUALBUF", "at": ["2000mil", "3000mil"], "designator": "U1", "unit": 1})).unwrap();
    s.run("sch.place.part", json!({"sheet": 0, "part": "DUALBUF", "at": ["4000mil", "3000mil"], "designator": "U1", "unit": 2})).unwrap();
    let erc = s.run("sch.erc", json!({})).unwrap();
    let open = |erc: &serde_json::Value, pin: &str| erc["violations"].as_array().unwrap().iter().any(|v| v["kind"] == "unconnected_pin" && v["message"].as_str().unwrap().starts_with(pin));
    assert!(open(&erc, "U1.1 ") && open(&erc, "U1.3 "), "ERC sees the new symbol's pins: {erc}");
    s.run("sch.connect", json!({"from": "U1.2", "to": "U1.3"})).unwrap();
    s.run("sch.place.no_erc", json!({"pin": "U1.1"})).unwrap();
    s.run("sch.place.no_erc", json!({"pin": "U1.4"})).unwrap();
    let erc = s.run("sch.erc", json!({})).unwrap();
    assert_eq!(erc["errors"], 0, "{erc}");
    let nl = s.run("design.netlist", json!({})).unwrap();
    assert!(
        nl["nets"].as_array().unwrap().iter().any(|n| {
            let pins: Vec<&str> = n["pins"].as_array().unwrap().iter().filter_map(|p| p["pin"].as_str()).collect();
            pins.contains(&"2") && pins.contains(&"3")
        }),
        "U1.2 and U1.3 share a net: {nl}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

fn pin_name(s: &Session, number: &str) -> String {
    s.editing.iter().find(|p| p.id == "DUALBUF").unwrap().units.iter().flat_map(|u| &u.pins).find(|p| p.number == number).unwrap().name.clone()
}

/// The editor's other refusals name the fix.
#[test]
fn symbol_editor_refusals_say_what_to_do() {
    let mut s = coppercraft_engine::session();
    s.run("part.new", json!({"id": "X1", "prefix": "U"})).unwrap();
    let e = s.run("part.pin.add", json!({"part": "X1", "at": [0, 0], "side": "up-ish"})).unwrap_err().to_string();
    assert!(e.contains("left, right, top or bottom"), "{e}");
    let e = s.run("part.pin.add", json!({"part": "X1", "at": [0, 0], "side": "left", "angle": 0})).unwrap_err().to_string();
    assert!(e.contains("not both"), "{e}");
    let e = s.run("part.shape.add", json!({"part": "X1", "shape": "text", "at": [0, 0]})).unwrap_err().to_string();
    assert!(e.contains("`text`"), "{e}");
    let e = s.run("part.unit.remove", json!({"part": "X1", "unit": 1})).unwrap_err().to_string();
    assert!(e.contains("one unit"), "{e}");
    let r = s.run("part.pin.add", json!({"part": "X1", "at": ["300mil", 0], "side": "right", "hidden": true, "type": "power", "name": "VCC"})).unwrap();
    assert_eq!(r["pin"], "1");
    let p = s.editing.iter().find(|p| p.id == "X1").unwrap();
    assert!(p.symbol.pins[0].hidden && p.symbol.pins[0].angle == 0.0);
    // Two units, then back to one: an ordinary symbol again.
    s.run("part.unit.add", json!({"part": "X1"})).unwrap();
    s.run("part.unit.remove", json!({"part": "X1", "unit": 2})).unwrap();
    let p = s.editing.iter().find(|p| p.id == "X1").unwrap();
    assert!(p.units.is_empty() && p.symbol.pins.len() == 1);
}

#[test]
fn pin_numbers_follow_the_secondary_increment_up_or_down() {
    let mut s = coppercraft_engine::session();
    s.run("project.new", json!({"name": "Inc"})).unwrap();
    s.run("part.new", json!({"id": "STEPS", "prefix": "U"})).unwrap();
    let add = |s: &mut Session, y: i64, increment: i64| s.run("part.pin.add", json!({"part": "STEPS", "at": ["-400mil", format!("{y}mil")], "side": "left", "increment": increment})).unwrap()["pin"].as_str().unwrap().to_string();
    assert_eq!(add(&mut s, 0, 1), "1");
    assert_eq!(add(&mut s, 100, 2), "3");
    assert_eq!(add(&mut s, 200, 2), "5");
    // Counting down starts from the lowest number and stops at 0.
    assert_eq!(add(&mut s, 300, -1), "0");
    // 0 is taken now, so the next one down is refused with the fix rather than numbered twice.
    let e = s.run("part.pin.add", json!({"part": "STEPS", "at": ["-400mil", "400mil"], "side": "left", "increment": -1})).unwrap_err().to_string();
    assert!(e.contains("already has pin 0"), "{e}");
}
