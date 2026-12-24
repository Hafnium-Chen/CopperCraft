//! When Update PCB swaps the footprint of a part replaced on the schematic, and when it is done
//! with it (#630), and what Replace says about parameters it keeps (#631).

use coppercraft_engine::Session;
use coppercraft_model::geom::Point;
use coppercraft_model::{param, pcb, sch};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.run(id, p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// R1, an RES-0603, on a sheet and on `boards` boards, with RES-0603-WIDE (the same footprint name,
/// wider pads) in the library.
fn placed(boards: usize) -> Session {
    let mut s = coppercraft_engine::session();
    let mut wide = s.library.get("RES-0603").unwrap().clone();
    wide.id = "RES-0603-WIDE".into();
    for i in &mut wide.footprint.items {
        if let pcb::Kind::Pad(p) = &mut i.kind {
            p.size.x += 200_000;
        }
    }
    s.library.add([wide]);
    run(&mut s, "sch.sheet.add", json!({"name": "Main"}));
    run(&mut s, "sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["1000mil", "1000mil"], "designator": "R1"}));
    for board in 0..boards {
        run(&mut s, "pcb.board.add", json!({"name": format!("B{board}")}));
        update(&mut s, board);
    }
    s
}

/// The parts Update PCB swaps the footprint of.
fn update(s: &mut Session, board: usize) -> Value {
    run(s, "pcb.update_from_schematic", json!({"board": board}))["swapped_footprints"].take()
}

fn replace(s: &mut Session, part: &str) -> Value {
    run(s, "sch.component.replace", json!({"designator": "R1", "part": part}))
}

fn pads(f: &pcb::Footprint) -> (String, Vec<Point>) {
    (f.name.clone(), f.items.iter().filter_map(|i| match &i.kind { pcb::Kind::Pad(p) => Some(p.size), _ => None }).collect())
}

/// Whether R1 on `board` has the pads of library part `part`.
fn has(s: &Session, board: usize, part: &str) -> bool {
    pads(&s.project.boards[board].components[0].footprint) == pads(&s.library.get(part).unwrap().footprint)
}

/// Whether R1 is marked as waiting for a board to take its footprint.
fn marked(s: &Session) -> bool {
    s.project.sheets[0].items.iter().any(|i| matches!(&i.kind, sch::Kind::Component(c) if param(&c.params, "_Replaced").is_some_and(|v| !v.starts_with('!'))))
}

/// A footprint chosen on the board after the swap is the board's: later updates name it, and do
/// not swap it again.
#[test]
fn a_footprint_set_back_on_the_board_is_left_alone() {
    let mut s = placed(1);
    replace(&mut s, "RES-0805");
    assert_eq!(update(&mut s, 0), json!(["R1"]));
    run(&mut s, "pcb.component.set", json!({"designator": "R1", "footprint": "RES-0603"}));
    for _ in 0..2 {
        let u = run(&mut s, "pcb.update_from_schematic", json!({}));
        assert!(u.get("swapped_footprints").is_none() && has(&s, 0, "RES-0603"), "{u}");
        assert!(u["warnings"].to_string().contains("on the board but"), "{u}");
    }
}

/// The second board is swapped too, however late it is updated, and only then is the part done with.
#[test]
fn every_board_is_swapped_once() {
    let mut s = placed(2);
    replace(&mut s, "RES-0805");
    assert_eq!(update(&mut s, 0), json!(["R1"]));
    assert!(marked(&s), "the other board still has the old footprint");
    assert_eq!(update(&mut s, 0), Value::Null);
    assert_eq!(update(&mut s, 1), json!(["R1"]));
    assert!(has(&s, 0, "RES-0805") && has(&s, 1, "RES-0805") && !marked(&s));
    run(&mut s, "pcb.component.set", json!({"board": 1, "designator": "R1", "footprint": "RES-0603"}));
    assert_eq!((update(&mut s, 0), update(&mut s, 1)), (Value::Null, Value::Null));
    assert!(has(&s, 1, "RES-0603"));
}

/// Away and back to the same footprint name with other pads, with no Update PCB in between.
#[test]
fn a_part_replaced_twice_gets_the_pads_of_the_last_one() {
    let mut s = placed(1);
    replace(&mut s, "RES-0805");
    replace(&mut s, "RES-0603-WIDE");
    assert_eq!(update(&mut s, 0), json!(["R1"]));
    assert!(has(&s, 0, "RES-0603-WIDE") && !marked(&s));
    // And back to the very same part: nothing to swap, whatever was done to the board's pads.
    replace(&mut s, "RES-0805");
    replace(&mut s, "RES-0603-WIDE");
    let edited = s.project.boards[0].components[0].footprint.items.iter_mut().find_map(|i| match &mut i.kind { pcb::Kind::Pad(p) => Some(p), _ => None }).unwrap();
    edited.size.x += 100_000;
    assert_eq!(update(&mut s, 0), Value::Null);
    assert!(!has(&s, 0, "RES-0603-WIDE"), "the edited pad stays");
}

/// A preview and a swap that was left out leave it to be done.
#[test]
fn a_swap_not_made_yet_is_still_offered() {
    let mut s = placed(1);
    replace(&mut s, "RES-0805");
    run(&mut s, "pcb.update_from_schematic", json!({"preview": true}));
    run(&mut s, "pcb.update_from_schematic", json!({"leave_out": ["change_footprint"]}));
    assert!(has(&s, 0, "RES-0603"));
    assert_eq!(update(&mut s, 0), json!(["R1"]));
    assert!(has(&s, 0, "RES-0805"));
}

#[test]
fn a_kept_parameter_that_may_be_the_old_parts_order_data_is_named() {
    let mut s = placed(1);
    for (n, v) in [("Mfr PN", "OLD-1"), ("Mfr Part", "OLD-2"), ("Vendor Code", "OLD-3"), ("Shelf", "A3")] {
        run(&mut s, "sch.component.set_param", json!({"designator": "R1", "name": n, "value": v}));
    }
    let r = replace(&mut s, "RES-0805");
    let c = s.project.sch_components().next().unwrap().1;
    assert_eq!(["Mfr PN", "Mfr Part", "Vendor Code", "Shelf"].map(|n| param(&c.params, n)), [Some(""), Some("OLD-2"), Some("OLD-3"), Some("A3")]);
    let named: Vec<&str> = r["warnings"].as_array().unwrap().iter().filter_map(Value::as_str).filter(|w| w.contains("Mfr Part")).collect();
    assert!(named.len() == 1 && named[0].contains("Vendor Code") && named[0].contains("sch.component.set_param") && !r["warnings"].to_string().contains("Shelf"), "{r}");
}
