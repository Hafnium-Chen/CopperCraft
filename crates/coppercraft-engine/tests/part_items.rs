//! Things inside a placed part picked on their own: `{"in": "part", "board", "id", "item"}`.

use coppercraft_engine::Session;
use coppercraft_model::geom::{Point, pt};
use coppercraft_model::pcb;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, v: Value) -> Value {
    s.run(id, v).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// U1 at 10, 10 mm, turned 90 degrees, on the top or the bottom.
fn board(bottom: bool) -> Session {
    let mut s = coppercraft_engine::session();
    run(&mut s, "pcb.board.add", json!({"name": "B"}));
    run(&mut s, "pcb.place.footprint", json!({"board": 0, "part": "SOIC-8", "at": ["10mm", "10mm"], "designator": "U1", "rotation": 90}));
    if bottom {
        let u1 = part(&s);
        run(&mut s, "pcb.flip", json!({"items": [u1]}));
    }
    s
}

fn part(s: &Session) -> Value {
    json!({"in": "board", "board": 0, "id": s.project.boards[0].components[0].id.0})
}

fn item(s: &Session, which: impl Fn(&pcb::Kind) -> bool) -> Value {
    let c = &s.project.boards[0].components[0];
    json!({"in": "part", "board": 0, "id": c.id.0, "item": c.footprint.items.iter().find(|i| which(&i.kind)).unwrap().id.0})
}

/// The designator's place and angle as it lies on the board.
fn text(s: &Session) -> (Point, f64) {
    let c = &s.project.boards[0].components[0];
    let t = c.footprint.items.iter().find_map(|i| if let pcb::Kind::Text(t) = &i.kind { Some(t) } else { None }).unwrap();
    let t = coppercraft_gerber::font::placed_text(t, &c.placement.xf());
    (t.at, t.angle.rem_euclid(360.0))
}

#[test]
fn a_pad_can_be_selected_but_belongs_to_its_part() {
    let mut s = board(false);
    let pad = item(&s, |k| matches!(k, pcb::Kind::Pad(p) if p.name == "1"));
    run(&mut s, "edit.select", json!({"items": [pad]}));
    assert_eq!(serde_json::to_value(&s.selection).unwrap(), json!([pad]));
    let before = s.project.boards[0].clone();
    for (id, p) in [("edit.delete", json!({})), ("edit.move", json!({"dx": "1mm", "dy": 0})), ("edit.rotate", json!({"angle": 90})), ("edit.copy", json!({})), ("pcb.items.set", json!({"items": [pad], "width": "1mm"}))] {
        let e = s.run(id, p).unwrap_err().to_string();
        assert!(e.contains("pad 1 of U1") && e.contains("select U1"), "{id}: {e}");
    }
    assert_eq!(format!("{before:?}"), format!("{:?}", s.project.boards[0]));
    let e = s.run("edit.move", json!({"items": [{"in": "part", "board": 0, "id": pad["id"], "item": 99999}], "dx": 1, "dy": 0})).unwrap_err().to_string();
    assert!(e.contains("U1 has no item 99999"), "{e}");
}

#[test]
fn a_part_text_moves_and_turns_alone_on_both_sides() {
    for bottom in [false, true] {
        let mut s = board(bottom);
        let t = item(&s, |k| matches!(k, pcb::Kind::Text(_)));
        let (at, angle) = text(&s);
        run(&mut s, "edit.move", json!({"items": [t], "dx": "1mm", "dy": "2mm"}));
        assert_eq!(text(&s), (at + pt(1_000_000, 2_000_000), angle), "bottom {bottom}");
        assert_eq!(s.project.boards[0].components[0].placement.at, pt(10_000_000, 10_000_000));
        run(&mut s, "edit.rotate", json!({"items": [t], "angle": 90}));
        assert_eq!(text(&s).1, (angle + 90.0).rem_euclid(360.0), "bottom {bottom}");
        run(&mut s, "edit.undo", json!({}));
        run(&mut s, "edit.undo", json!({}));
        assert_eq!(text(&s), (at, angle));
        // With its part in the list too, it goes with the part and does not move twice.
        let both = json!([part(&s), t]);
        run(&mut s, "pcb.drag", json!({"items": both, "dx": "1mm", "dy": 0}));
        assert_eq!(text(&s), (at + pt(1_000_000, 0), angle), "bottom {bottom}");
    }
}
