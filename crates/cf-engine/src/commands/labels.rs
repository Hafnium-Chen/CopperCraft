//! Dragging a part's designator or comment text on its own.

use super::Len;
use crate::{Command, Error, params};
use cf_model::sch::{self, COMMENT_OFFSET, DESIGNATOR_OFFSET};
use serde::Deserialize;
use serde_json::json;

pub fn all() -> Vec<&'static Command> {
    vec![&SCH_LABEL_MOVE]
}

cmd!(SCH_LABEL_MOVE, "sch.label.move", "Move Designator", "Move a part's designator (or its comment text, with `which`: \"comment\") by dx, dy without moving the part (`unit`: which unit of a multi-unit part, from 1). `reset: true` puts the text back where it is placed by default.", edits: true,
    example: json!({"designator": "U1", "dx": "100mil", "dy": "200mil"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { designator: String, #[serde(default)] unit: Option<u32>, #[serde(default)] which: Option<String>, #[serde(default)] dx: Option<Len>, #[serde(default)] dy: Option<Len>, #[serde(default)] reset: bool }
        let a: A = params("sch.label.move", v)?;
        let name = match a.which.as_deref() {
            None | Some("designator") => DESIGNATOR_OFFSET,
            Some("comment") => COMMENT_OFFSET,
            Some(w) => return Err(Error::Refused(format!("`which` is \"designator\" or \"comment\", not \"{w}\""))),
        };
        for sheet in &mut s.project.sheets {
            for item in &mut sheet.items {
                let sch::Kind::Component(c) = &mut item.kind else { continue };
                if c.designator != a.designator || a.unit.is_some_and(|u| u != c.part) {
                    continue;
                }
                let now = sch::label_offset(c, name);
                let to = if a.reset { cf_model::geom::pt(0, 0) } else { now + cf_model::geom::pt(a.dx.map_or(0, |l| l.0), a.dy.map_or(0, |l| l.0)) };
                c.params.retain(|p| !p.name.eq_ignore_ascii_case(name));
                if to != cf_model::geom::pt(0, 0) {
                    c.params.push(cf_model::Param { name: name.into(), value: format!("{},{}", to.x, to.y) });
                }
                return Ok(json!({"designator": a.designator, "offset": [to.x, to.y]}));
            }
        }
        Err(Error::Refused(format!("no component {} on any sheet", a.designator)))
    });

#[cfg(test)]
mod tests {
    use crate::Session;
    use serde_json::json;

    #[test]
    fn multi_unit_parts_place_annotate_and_count_once() {
        let mut s = Session::default();
        s.run("sch.sheet.add", json!({"name": "A"})).unwrap();
        for (i, y) in [(0, 4000), (1, 3000), (2, 2000), (3, 1000)] {
            let r = s.run("sch.place.part", json!({"sheet": 0, "part": "OPAMP-DUAL-SOIC8", "at": [format!("{}mil", 1000 + 2000 * (i % 2)), format!("{y}mil")]})).unwrap();
            assert_eq!(r["unit"], 1 + (i % 2), "units go down in turn: {r}");
        }
        s.run("sch.tools.annotate", json!({})).unwrap();
        let mut names: Vec<(String, u32)> = s.project.sch_components().map(|(_, c)| (cf_model::sch::part_designator(c), c.part)).collect();
        names.sort();
        let names: Vec<&str> = names.iter().map(|n| n.0.as_str()).collect();
        assert_eq!(names, ["U1A", "U1B", "U2A", "U2B"], "annotate keeps the units together");
        // Pin numbers are the package's: U1.7 is unit B's output, U1.1 unit A's.
        let nl = |s: &mut Session| s.run("design.netlist", json!({})).unwrap();
        s.run("sch.connect", json!({"from": "U1.1", "to": "U1.6"})).unwrap();
        let n = nl(&mut s);
        assert!(n["nets"].as_array().unwrap().iter().any(|n| { let p = n["pins"].as_array().unwrap(); p.len() == 2 }), "{n}");
        s.run("pcb.board.add", json!({"name": "B"})).unwrap();
        s.run("pcb.update_from_schematic", json!({})).unwrap();
        assert_eq!(s.project.boards[0].components.len(), 2, "one footprint per package");
        let v = s.run("sch.erc", json!({})).map(|v| v.to_string()).unwrap_or_default();
        assert!(!v.contains("duplicate_designator"), "{v}");
        s.run("edit.delete", json!({"items": [{"in": "sheet", "sheet": 0, "id": s.project.sheets[0].items.iter().find(|i| matches!(&i.kind, cf_model::sch::Kind::Component(c) if c.designator == "U2" && c.part == 2)).unwrap().id.0}]})).unwrap();
        let v = s.run("sch.erc", json!({})).unwrap().to_string();
        assert!(v.contains("missing_unit") && v.contains("U2B"), "{v}");
    }
}
