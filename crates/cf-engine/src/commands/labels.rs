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
