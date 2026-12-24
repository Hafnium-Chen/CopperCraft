//! A library footprint's bottom copper is the bottom of whatever board it goes onto.

use coppercraft_engine::Session;
use coppercraft_model::geom::{mm, pt};
use coppercraft_model::pcb::{Edge, Item, Kind, Layer, Via};
use serde_json::json;

#[test]
fn a_library_footprints_bottom_lands_on_the_boards_bottom() {
    let mut s = coppercraft_engine::session();
    let mut part = s.library.get("RES-0603").unwrap().clone();
    part.id = "TWO-SIDED".into();
    part.footprint.name = "TWO-SIDED".into();
    let mut back = part.footprint.items.iter().find(|i| matches!(i.kind, Kind::Pad(_))).unwrap().clone();
    back.id = s.project.new_id();
    let Kind::Pad(p) = &mut back.kind else { panic!("not a pad") };
    (p.name, p.layer) = ("B".into(), Layer::Copper(1));
    let via = Via { at: pt(0, 0), diameter: mm(0.6), hole: mm(0.3), from: Layer::Copper(0), to: Layer::Copper(1), mask: Default::default() };
    part.footprint.items.push(back);
    part.footprint.items.push(Item { id: s.project.new_id(), origin: None, net: None, kind: Kind::Via(via) });
    s.library.parts.push(part);

    s.run("pcb.board.add", json!({"name": "T"})).unwrap();
    s.run("pcb.stackup", json!({"layers": 4})).unwrap();
    let c = [pt(0, 0), pt(mm(40.0), 0), pt(mm(40.0), mm(20.0)), pt(0, mm(20.0))];
    s.project.boards[0].outline = (0..4).map(|i| Edge::Line { a: c[i], b: c[(i + 1) % 4] }).collect();
    // Update PCB is another way in.
    s.run("sch.sheet.add", json!({"name": "Top"})).unwrap();
    s.run("sch.place.part", json!({"sheet": 0, "part": "TWO-SIDED", "at": ["10mm", "10mm"], "designator": "U3"})).unwrap();
    s.run("pcb.update_from_schematic", json!({})).unwrap();
    s.run("pcb.place.footprint", json!({"part": "TWO-SIDED", "at": ["10mm", "10mm"], "designator": "U1"})).unwrap();
    s.run("pcb.place.footprint", json!({"part": "TWO-SIDED", "at": ["20mm", "10mm"], "designator": "U2", "bottom": true})).unwrap();
    let landed = |s: &Session, des: &str| {
        let c = s.project.boards[0].components.iter().find(|c| c.designator == des).unwrap();
        let mut seen = 0;
        for i in &c.footprint.items {
            match &i.kind {
                Kind::Via(v) => assert_eq!((v.from, v.to), (Layer::Copper(0), Layer::Copper(3)), "{des}"),
                Kind::Pad(p) if p.name == "B" => assert_eq!(p.layer, Layer::Copper(3), "{des}"),
                _ => continue,
            }
            seen += 1;
        }
        assert_eq!(seen, 2, "{des}");
    };
    // U3's pins do not match the added pad, which does not matter here.
    let fresh = |s: &mut Session| {
        let r = s.run("pcb.tools.update_from_library", json!({})).unwrap();
        assert_eq!(r["count"], json!(0), "{r}");
    };
    for des in ["U1", "U2", "U3"] {
        landed(&s, des);
    }
    fresh(&mut s);
    // Reloading and choosing the footprint again keep it there.
    s.run("pcb.component.set", json!({"designator": "U1", "footprint": "TWO-SIDED"})).unwrap();
    s.run("pcb.tools.update_from_pcb_libraries", json!({})).unwrap();
    for des in ["U1", "U2", "U3"] {
        landed(&s, des);
    }
    fresh(&mut s);

    let dir = std::env::temp_dir().join(format!("cc-fp-bottom-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let r = s.run("export.gerbers", json!({"dir": dir})).unwrap();
    assert!(!r.to_string().contains("blind or buried") && !r["files"].to_string().contains("-L1-L2"), "{r}");
    std::fs::remove_dir_all(&dir).ok();

    // An inner layer of the library footprint that the board has not got is refused by name.
    let mut inner = s.library.get("TWO-SIDED").unwrap().clone();
    (inner.id, inner.footprint.name) = ("INNER".into(), "INNER".into());
    for i in &mut inner.footprint.items {
        match &mut i.kind {
            Kind::Via(v) => v.to = Layer::Copper(5),
            Kind::Pad(p) if p.name == "B" => p.layer = Layer::Copper(4),
            _ => {}
        }
    }
    s.library.parts.push(inner);
    let e = s.run("pcb.place.footprint", json!({"part": "INNER", "at": ["30mm", "10mm"], "designator": "U4"})).unwrap_err().to_string();
    assert!(e.contains("footprint INNER has copper on its inner layer 4"), "{e}");
}
