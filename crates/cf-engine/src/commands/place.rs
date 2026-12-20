//! Placing on a board without a schematic: a library part's footprint goes straight onto the
//! board, as Altium's Components panel does in a PCB document.

use super::{P, board_mut};
use crate::{Command, Error, Result, Session, params};
use cf_model::geom::BoardPlacement;
use cf_model::pcb;
use serde::Deserialize;
use serde_json::json;

pub fn all() -> Vec<&'static Command> {
    vec![&PCB_PLACE_FOOTPRINT]
}

cmd!(PCB_PLACE_FOOTPRINT, "pcb.place.footprint", "Footprint", "Put a library part's footprint on a board at `at`, with no schematic part behind it. The designator defaults to the part's prefix and `?`. Update PCB from the schematic removes footprints the schematic does not have.", edits: true,
    example: json!({"board": 0, "part": "RES-0603", "at": ["10mm", "5mm"], "rotation": 90, "bottom": false}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { #[serde(default)] board: usize, part: String, at: P, #[serde(default)] rotation: f64, #[serde(default)] bottom: bool, designator: Option<String> }
        let a: A = params("pcb.place.footprint", v)?;
        place(s, a.board, &a.part, BoardPlacement { at: a.at.pt(), rotation: a.rotation, mirror: a.bottom }, a.designator)
    });

fn place(s: &mut Session, board: usize, part: &str, placement: BoardPlacement, designator: Option<String>) -> Result<serde_json::Value> {
    let part = s.library.get(part).cloned().ok_or_else(|| Error::Refused(format!("no part `{part}` in the library (try library.search)")))?;
    let designator = designator.unwrap_or_else(|| format!("{}?", part.prefix));
    let id = s.project.new_id();
    let b = board_mut(s, board)?;
    let mut fp = part.footprint.clone();
    for item in &mut fp.items {
        if let pcb::Kind::Text(t) = &mut item.kind {
            t.text = t.text.replace(".Designator", &designator);
        }
    }
    b.components.push(pcb::Component { id, origin: None, designator: designator.clone(), placement, footprint: fp, params: part.params.clone(), unique_id: String::new(), locked: false });
    Ok(json!({"id": id.0, "designator": designator, "footprint": part.footprint.name}))
}

#[cfg(test)]
mod tests {
    use crate::Session;
    use serde_json::json;

    #[test]
    fn a_footprint_goes_on_the_board_alone() {
        let mut s = Session::default();
        s.run("pcb.board.add", json!({"name": "PCB1"})).unwrap();
        let r = s.run("pcb.place.footprint", json!({"part": "RES-0603", "at": ["10mm", "5mm"], "rotation": 90})).unwrap();
        assert_eq!(r["designator"], "R?");
        let b = &s.project.boards[0];
        assert_eq!(b.components.len(), 1);
        assert_eq!(b.components[0].placement.at, cf_model::geom::pt(10_000_000, 5_000_000));
        assert!(b.components[0].footprint.items.iter().any(|i| matches!(i.kind, cf_model::pcb::Kind::Pad(_))));
        assert!(s.project.sheets.iter().all(|sh| sh.items.is_empty()));
        assert!(s.run("pcb.place.footprint", json!({"part": "NOPE", "at": [0, 0]})).is_err());
        s.undo();
        assert!(s.project.boards[0].components.is_empty());
    }
}
