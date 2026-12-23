//! Two library parts can use one footprint name with different pads (#564): nothing may take
//! one for the other.

use coppercraft_engine::Session;
use coppercraft_model::pcb::Kind;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, v: Value) -> Value {
    s.run(id, v.clone()).unwrap_or_else(|e| panic!("{id} {v}: {e}"))
}

/// R1 is a NARROW on the sheet and the board. WIDE, added later, has a footprint with NARROW's
/// name and a wider pad 1.
fn design() -> Session {
    let mut s = coppercraft_engine::session();
    let base = s.library.get("RES-0603").unwrap().clone();
    for (id, more) in [("NARROW", 0), ("WIDE", 400_000)] {
        let mut p = base.clone();
        p.id = id.into();
        p.footprint.name = "LAND".into();
        for i in &mut p.footprint.items {
            if let Kind::Pad(pad) = &mut i.kind && pad.name == "1" { pad.size.x += more }
        }
        s.library.parts.push(p);
    }
    run(&mut s, "sch.sheet.add", json!({"name": "Main"}));
    run(&mut s, "sch.place.part", json!({"sheet": 0, "part": "NARROW", "at": [0, 0], "designator": "R1"}));
    run(&mut s, "pcb.board.add", json!({"name": "B"}));
    run(&mut s, "pcb.update_from_schematic", json!({}));
    s
}

fn width(s: &Session, d: &str) -> i64 {
    let c = s.project.boards[0].components.iter().find(|c| c.designator == d).unwrap();
    c.footprint.items.iter().find_map(|i| if let Kind::Pad(p) = &i.kind { (p.name == "1").then_some(p.size.x) } else { None }).unwrap()
}

/// The refusal names both parts, so one can be given.
fn names_both(s: &mut Session, id: &str, v: Value) {
    let e = s.run(id, v).unwrap_err().to_string();
    assert!(e.contains("LAND") && e.contains("NARROW") && e.contains("WIDE"), "{id}: {e}");
}

#[test]
fn the_footprint_manager_offers_each_of_them() {
    let mut s = design();
    let old = width(&s, "R1");
    let c = run(&mut s, "sch.tools.footprint_manager.candidates", json!({"designators": ["R1"]}));
    let land: Vec<(&str, bool)> = c["footprints"].as_array().unwrap().iter().filter(|f| f["footprint"] == "LAND").map(|f| (f["part"].as_str().unwrap(), f["current"] == true)).collect();
    assert_eq!(land.len(), 2, "{land:?}");
    assert!(land.contains(&("NARROW", true)) && land.contains(&("WIDE", false)), "{land:?}");
    names_both(&mut s, "sch.tools.footprint_manager.set", json!({"designators": ["R1"], "footprint": "LAND"}));
    run(&mut s, "sch.tools.footprint_manager.set", json!({"designators": ["R1"], "footprint": "WIDE"}));
    assert_eq!(width(&s, "R1"), old + 400_000);
    let c = run(&mut s, "sch.tools.footprint_manager.candidates", json!({"designators": ["R1"]}));
    assert_eq!((&c["footprints"][0]["part"], &c["footprints"][0]["current"], &c["footprints"][1]["current"]), (&json!("WIDE"), &json!(true), &json!(false)), "{c}");
}

#[test]
fn a_typed_name_that_means_two_is_refused() {
    let mut s = design();
    let old = width(&s, "R1");
    names_both(&mut s, "pcb.component.set", json!({"designator": "R1", "footprint": "LAND"}));
    assert_eq!(width(&s, "R1"), old);
    run(&mut s, "pcb.component.set", json!({"designator": "R1", "footprint": "WIDE"}));
    assert_eq!(width(&s, "R1"), old + 400_000);
    run(&mut s, "part.new", json!({"id": "NEW"}));
    names_both(&mut s, "part.footprint.use", json!({"part": "NEW", "from": "LAND"}));
}

#[test]
fn the_schematic_takes_the_boards_pads_under_the_same_name() {
    let mut s = design();
    run(&mut s, "pcb.component.set", json!({"designator": "R1", "footprint": "WIDE"}));
    let r = run(&mut s, "sch.update_from_pcb", json!({}));
    assert_eq!(r["changes"][0]["action"], "Change Footprint", "{r}");
    assert!(r["changes"][0]["detail"].as_str().unwrap().contains("WIDE"), "{r}");
    // The library's copy of what R1 has now is WIDE's, and it is up to date.
    let u = run(&mut s, "pcb.tools.update_from_library", json!({}));
    assert_eq!((&u["count"], &u["up_to_date"]), (&json!(0), &json!(1)), "{u}");
    assert_eq!(run(&mut s, "sch.update_from_pcb", json!({}))["changes"], json!([]));
}

#[test]
fn a_swap_to_another_name_records_whose_footprint_it_is() {
    let mut s = design();
    run(&mut s, "sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["1000mil", 0], "designator": "R2"}));
    run(&mut s, "pcb.update_from_schematic", json!({}));
    run(&mut s, "pcb.component.set", json!({"designator": "R2", "footprint": "NARROW"}));
    let wide = width(&s, "R2");
    run(&mut s, "sch.update_from_pcb", json!({}));
    run(&mut s, "pcb.tools.update_from_library", json!({"apply": true}));
    assert_eq!(width(&s, "R2"), wide);
}

#[test]
fn update_pcb_says_when_the_board_has_the_other_pads() {
    let mut s = design();
    assert!(!run(&mut s, "pcb.update_from_schematic", json!({}))["warnings"].to_string().contains("LAND"));
    run(&mut s, "pcb.component.set", json!({"designator": "R1", "footprint": "WIDE"}));
    let w = run(&mut s, "pcb.update_from_schematic", json!({}))["warnings"].to_string();
    assert!(["R1", "LAND", "NARROW", "sch.update_from_pcb"].iter().all(|x| w.contains(x)), "{w}");
}

#[test]
fn an_alternate_with_other_pads_is_warned_about() {
    let mut s = design();
    run(&mut s, "project.variant.add", json!({"name": "Lite"}));
    let r = run(&mut s, "project.variant.alternate", json!({"variant": "Lite", "designator": "R1", "part": "WIDE"}));
    assert!(r["warning"].as_str().is_some_and(|w| w.contains("LAND") && w.contains("pads")), "{r}");
}

#[test]
fn where_used_judges_each_board_part_against_its_own() {
    let mut s = design();
    run(&mut s, "sch.place.part", json!({"sheet": 0, "part": "WIDE", "at": ["1000mil", 0], "designator": "R2"}));
    run(&mut s, "pcb.update_from_schematic", json!({}));
    let on = |v: &Value| v["board"].as_array().unwrap().iter().map(|c| c["designator"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    let r = run(&mut s, "library.where_used", json!({"footprint": "LAND"}));
    assert_eq!((on(&r), &r["out_of_date"]), (vec!["R1".into(), "R2".into()], &json!(0)), "{r}");
    let r = run(&mut s, "library.where_used", json!({"part": "NARROW"}));
    assert_eq!((on(&r), &r["out_of_date"], &r["library_parts_with_footprint"]), (vec!["R1".into()], &json!(0), &json!(["NARROW"])), "{r}");
}

#[test]
fn a_board_part_of_unknown_origin_keeps_its_pads() {
    let mut s = design();
    run(&mut s, "pcb.place.footprint", json!({"part": "NARROW", "at": ["10mm", "10mm"], "designator": "R7"}));
    let old = width(&s, "R7");
    let r = run(&mut s, "pcb.tools.update_from_pcb_libraries", json!({}));
    assert_eq!(width(&s, "R7"), old, "{r}");
    assert!(r["warnings"].to_string().contains("WIDE") && r["missing"][0]["designator"] == "R7", "{r}");
}
