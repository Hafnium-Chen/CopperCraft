//! The pin table symbol generator end to end: a spreadsheet CSV pasted into
//! `part.symbol.from_pins` gives an Altium-sized symbol grouped by side and type, which undo
//! takes back, with every pin on the 100 mil grid.

use coppercraft_engine::Session;
use serde_json::json;

const MIL: i64 = 25_400;

/// A small microcontroller as a spreadsheet exports its pin table: a header, quoted cells, a
/// side column that is mostly blank.
const TABLE: &str = "Pin,Name,Type,Side
1,VDD,power,
2,PA0,io,
3,\"NRST\",in,
4,TX,out,
5,VSS,power,
6,CLK,in,
7,PA1,io,
8,INT,oc,
9,RX,in,
10,AGND,ground,
11,VREF,passive,left
";

#[test]
fn a_pasted_csv_makes_a_grouped_altium_sized_symbol() {
    let mut s = Session::default();
    s.run("project.new", json!({"name": "Pins"})).unwrap();
    s.run("sch.sheet.add", json!({"name": "Main"})).unwrap();
    s.run("part.new", json!({"id": "MCU11", "prefix": "U", "description": "Eleven pin micro"})).unwrap();
    let before = s.run("part.get", json!({"part": "MCU11"})).unwrap();

    let r = s.run("part.symbol.from_pins", json!({"part": "MCU11", "table": TABLE})).unwrap();
    assert_eq!(r["pins"], 11, "{r}");
    // Inputs and VREF (given left) on the left; outputs and both bidirectional pins (they fill
    // the shorter side) on the right; supplies on top, grounds below.
    assert_eq!((r["left"].as_u64(), r["right"].as_u64(), r["top"].as_u64(), r["bottom"].as_u64()), (Some(4), Some(4), Some(1), Some(2)), "{r}");

    let got = s.run("part.get", json!({"part": "MCU11"})).unwrap();
    let pins = got["symbol"]["pins"].as_array().expect("part.get lists the symbol's pins");
    let pin = |n: &str| pins.iter().find(|p| p["number"] == n).unwrap_or_else(|| panic!("pin {n} in {got}"));
    assert!(pins.iter().all(|p| p["length"].as_i64() == Some(300 * MIL)), "Altium's 300 mil pins");
    assert!(pins.iter().all(|p| p["at"]["x"].as_i64().unwrap() % (100 * MIL) == 0 && p["at"]["y"].as_i64().unwrap() % (100 * MIL) == 0), "on the 100 mil grid");
    assert_eq!(pin("3")["name"], "NRST", "quotes are stripped");
    assert_eq!(pin("1")["electrical"], "power");
    // Left: NRST, CLK, RX (inputs), a gap, VREF. Right: TX, a gap, INT, a gap, PA0, PA1.
    let y = |n: &str| pin(n)["at"]["y"].as_i64().unwrap() / MIL;
    let steps = |ns: &[&str]| ns.windows(2).map(|w| y(w[0]) - y(w[1])).collect::<Vec<_>>();
    assert_eq!(steps(&["3", "6", "9", "11"]), [100, 100, 200]);
    assert_eq!(steps(&["4", "8", "2", "7"]), [200, 200, 100]);
    assert_eq!(y("3"), y("4"), "both sides start on the same row");

    // Undo puts the empty symbol back.
    s.undo().unwrap();
    assert_eq!(s.run("part.get", json!({"part": "MCU11"})).unwrap()["symbol"], before["symbol"]);
    s.redo().unwrap();

    // A bad row is refused with its line and changes nothing.
    let e = s.run("part.symbol.from_pins", json!({"part": "MCU11", "table": "Pin,Name,Type\n1,A,in\n2,B,sideways"})).unwrap_err().to_string();
    assert!(e.contains("line 3") && e.contains("pin type"), "{e}");
    assert_eq!(s.run("part.get", json!({"part": "MCU11"})).unwrap()["symbol"]["pins"].as_array().unwrap().len(), 11);
}
