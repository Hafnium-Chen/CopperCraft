//! Dragging a part's designator or comment text on its own.

use super::Len;
use crate::{Command, Error, params};
use coppercraft_model::sch::{self, COMMENT_OFFSET, DESIGNATOR_OFFSET};
use serde::Deserialize;
use serde_json::json;

pub fn all() -> Vec<&'static Command> {
    vec![&SCH_LABEL_MOVE, &SCH_LABELS_TIDY]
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
                let to = if a.reset { coppercraft_model::geom::pt(0, 0) } else { now + coppercraft_model::geom::pt(a.dx.map_or(0, |l| l.0), a.dy.map_or(0, |l| l.0)) };
                c.params.retain(|p| !p.name.eq_ignore_ascii_case(name));
                if to != coppercraft_model::geom::pt(0, 0) {
                    c.params.push(coppercraft_model::Param { name: name.into(), value: format!("{},{}", to.x, to.y) });
                }
                return Ok(json!({"designator": a.designator, "offset": [to.x, to.y]}));
            }
        }
        Err(Error::Refused(format!("no component {} on any sheet", a.designator)))
    });


cmd!(SCH_LABELS_TIDY, "sch.labels.tidy", "Tidy Designators", "Move each part's designator and value text to the nearest spot that is clear of other text, part bodies and wires (the default spot first, then above, below and to the sides, nearest first). `sheet` limits it to one sheet and `designators` to some parts. Text that finds no clear spot is listed in `stuck` and left where it is; move the power port or wire in its way.", edits: true,
    example: json!({"sheet": 0}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { sheet: Option<usize>, #[serde(default)] designators: Vec<String> }
        let a: A = params("sch.labels.tidy", v)?;
        for d in &a.designators {
            if !s.project.sch_components().any(|(_, c)| &c.designator == d) {
                return Err(Error::Refused(format!("no component {d} on any sheet")));
            }
        }
        let (mut moved, mut stuck) = (vec![], vec![]);
        for si in 0..s.project.sheets.len() {
            if a.sheet.is_some_and(|x| x != si) {
                continue;
            }
            let sheet = &mut s.project.sheets[si];
            let only: Vec<coppercraft_model::Id> = sheet.items.iter().filter(|i| matches!(&i.kind, sch::Kind::Component(c) if !a.designators.is_empty() && a.designators.contains(&c.designator))).map(|i| i.id).collect();
            let all = a.designators.is_empty();
            tidy_sheet(sheet, if all { None } else { Some(&only) }, true, &mut moved, &mut stuck);
        }
        Ok(json!({"moved": moved, "stuck": stuck}))
    });

/// Put the designator and value text of the chosen parts (all, with `None`) where nothing else is.
/// With `reset`, every label starts from its default spot; without, a label that is already clear
/// stays where a person put it. Parts go left to right, each avoiding the ones before it.
pub(crate) fn tidy_sheet(sheet: &mut sch::Sheet, only: Option<&[coppercraft_model::Id]>, reset: bool, moved: &mut Vec<serde_json::Value>, stuck: &mut Vec<serde_json::Value>) {
    let mut order: Vec<usize> = (0..sheet.items.len()).filter(|&i| matches!(&sheet.items[i].kind, sch::Kind::Component(_)) && only.is_none_or(|o| o.contains(&sheet.items[i].id))).collect();
    order.sort_by_key(|&i| match &sheet.items[i].kind { sch::Kind::Component(c) => (c.placement.at.x, -c.placement.at.y), _ => (0, 0) });
    if reset {
        for &i in &order {
            if let sch::Kind::Component(c) = &mut sheet.items[i].kind {
                c.params.retain(|p| !p.name.eq_ignore_ascii_case(DESIGNATOR_OFFSET) && !p.name.eq_ignore_ascii_case(COMMENT_OFFSET));
            }
        }
    }
    for &i in &order {
        for (label, name) in [(1u8, DESIGNATOR_OFFSET), (2u8, COMMENT_OFFSET)] {
            let step = 635_000;
            let now = match &sheet.items[i].kind {
                sch::Kind::Component(c) => sch::label_offset(c, name),
                _ => continue,
            };
            let mut cands = vec![(now.x, now.y), (0, 0)];
            for k in 1..=24i64 {
                for (dx, dy) in [(0, k), (0, -k), (k * 4, 0), (-k * 4, 0), (k * 4, k), (-k * 4, k), (k * 4, -k), (-k * 4, -k)] {
                    cands.push((dx * step, dy * step));
                }
            }
            let id = sheet.items[i].id;
            let mut best = None;
            for (dx, dy) in cands {
                if let sch::Kind::Component(c) = &mut sheet.items[i].kind {
                    c.params.retain(|p| !p.name.eq_ignore_ascii_case(name));
                    if (dx, dy) != (0, 0) {
                        c.params.push(coppercraft_model::Param { name: name.into(), value: format!("{dx},{dy}") });
                    }
                }
                let texts = sch::sheet_texts(sheet);
                let Some(t) = texts.iter().find(|t| t.item == id && t.label == label) else {
                    // This part shows no such text.
                    best = Some((now.x, now.y));
                    break;
                };
                if sch::text_hits(sheet, &texts, t).is_empty() {
                    best = Some((dx, dy));
                    break;
                }
            }
            let sch::Kind::Component(c) = &mut sheet.items[i].kind else { continue };
            let what = format!("{} {}", sch::part_designator(c), if label == 1 { "designator" } else { "value" });
            match best {
                Some(o) if o != (now.x, now.y) => moved.push(json!(what)),
                Some(_) => {}
                None => {
                    // Nowhere clear: back to where the label was.
                    c.params.retain(|p| !p.name.eq_ignore_ascii_case(name));
                    if (now.x, now.y) != (0, 0) {
                        c.params.push(coppercraft_model::Param { name: name.into(), value: format!("{},{}", now.x, now.y) });
                    }
                    stuck.push(json!(what));
                }
            }
        }
    }
    // Power-port names: the same search, on the port's own offset.
    let mut ports: Vec<usize> = (0..sheet.items.len()).filter(|&i| matches!(&sheet.items[i].kind, sch::Kind::PowerPort(p) if p.show_net) && only.is_none_or(|o| o.contains(&sheet.items[i].id))).collect();
    ports.sort_by_key(|&i| match &sheet.items[i].kind { sch::Kind::PowerPort(p) => (p.at.x, -p.at.y), _ => (0, 0) });
    for &i in &ports {
        let id = sheet.items[i].id;
        let was = match &sheet.items[i].kind { sch::Kind::PowerPort(p) => p.label, _ => continue };
        let step = 635_000;
        let mut cands = vec![was, coppercraft_model::geom::Point::ZERO];
        for k in 1..=24i64 {
            for (dx, dy) in [(k * 3, 0), (-k * 3, 0), (0, k), (0, -k), (k * 3, k), (-k * 3, k), (k * 3, -k), (-k * 3, -k)] {
                cands.push(coppercraft_model::geom::Point { x: dx * step, y: dy * step });
            }
        }
        let mut best = None;
        for c in cands {
            if let sch::Kind::PowerPort(p) = &mut sheet.items[i].kind {
                p.label = c;
            }
            let texts = sch::sheet_texts(sheet);
            let Some(t) = texts.iter().find(|t| t.item == id && t.label == 3) else { break };
            if sch::text_hits(sheet, &texts, t).is_empty() {
                best = Some(c);
                break;
            }
        }
        let sch::Kind::PowerPort(p) = &mut sheet.items[i].kind else { continue };
        let what = format!("{} port", p.net);
        match best {
            Some(c) if c != was => moved.push(json!(what)),
            Some(_) => {}
            None => {
                p.label = was;
                stuck.push(json!(what));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::Session;
    use coppercraft_model::sch;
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
        let mut names: Vec<(String, u32)> = s.project.sch_components().map(|(_, c)| (coppercraft_model::sch::part_designator(c), c.part)).collect();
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
        s.run("edit.delete", json!({"items": [{"in": "sheet", "sheet": 0, "id": s.project.sheets[0].items.iter().find(|i| matches!(&i.kind, coppercraft_model::sch::Kind::Component(c) if c.designator == "U2" && c.part == 2)).unwrap().id.0}]})).unwrap();
        let v = s.run("sch.erc", json!({})).unwrap().to_string();
        assert!(v.contains("missing_unit") && v.contains("U2B"), "{v}");
    }

    #[test]
    fn tidy_clears_overlapping_part_text_and_erc_warns_before() {
        let mut s = Session::default();
        s.run("sch.sheet.add", json!({"name": "A"})).unwrap();
        // R3 sits close under R1: the automatic text keeps clear of it, but R1's value dragged
        // down lands on R3.
        s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["1000mil", "1000mil"], "designator": "R1", "value": "5.1k"})).unwrap();
        s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["1000mil", "850mil"], "designator": "R3", "value": "5.1k"})).unwrap();
        for pin in ["R1.1", "R1.2", "R3.1", "R3.2"] {
            s.run("sch.place.no_erc", json!({"pin": pin})).unwrap();
        }
        let kinds = |s: &mut Session| s.run("sch.erc", json!({})).unwrap().to_string();
        assert!(!kinds(&mut s).contains("overlapping_text"), "{}", kinds(&mut s));
        s.run("sch.label.move", json!({"designator": "R1", "which": "comment", "dy": "-150mil"})).unwrap();
        assert!(kinds(&mut s).contains("overlapping_text"), "{}", kinds(&mut s));
        let r = s.run("sch.labels.tidy", json!({})).unwrap();
        assert!(r["stuck"].as_array().unwrap().is_empty(), "{r}");
        assert!(!kinds(&mut s).contains("overlapping_text"), "{}", kinds(&mut s));
        // Idempotent: a second run moves nothing new and keeps the text clear.
        s.run("sch.labels.tidy", json!({})).unwrap();
        assert!(!kinds(&mut s).contains("overlapping_text"));
        assert!(s.run("sch.labels.tidy", json!({"designators": ["R9"]})).is_err());
    }

    #[test]
    fn tidy_moves_power_port_names_off_wires() {
        let mut s = Session::default();
        s.run("sch.sheet.add", json!({"name": "A"})).unwrap();
        s.run("sch.place.power_port", json!({"sheet": 0, "at": ["1000mil", "1000mil"], "net": "VBUS", "angle": 90})).unwrap();
        // A wire running through where the name is drawn.
        s.run("sch.place.wire", json!({"sheet": 0, "points": [["600mil", "1170mil"], ["1400mil", "1170mil"]]})).unwrap();
        assert!(s.run("sch.erc", json!({})).unwrap().to_string().contains("overlapping_text"));
        let r = s.run("sch.labels.tidy", json!({})).unwrap();
        assert!(r["moved"].to_string().contains("VBUS port") && r["stuck"].as_array().unwrap().is_empty(), "{r}");
        assert!(!s.run("sch.erc", json!({})).unwrap().to_string().contains("overlapping_text"));
        let sch::Kind::PowerPort(p) = &s.project.sheets[0].items.iter().find(|i| matches!(i.kind, sch::Kind::PowerPort(_))).unwrap().kind else { unreachable!() };
        assert_ne!(p.label, coppercraft_model::geom::Point::ZERO);
    }
}
