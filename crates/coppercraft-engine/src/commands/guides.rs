//! Snap guides: the per-sheet guide lines the cursor snaps to when Snap Options > Guides is on.

use super::{Len, sheet_mut};
use crate::{Command, Error, Result, params};
use coppercraft_model::sch;
use serde::Deserialize;
use serde_json::json;

pub fn all() -> Vec<&'static Command> {
    vec![&SCH_GUIDE_ADD, &SCH_GUIDE_REMOVE]
}

fn guide_axis(axis: &str) -> Result<bool> {
    match axis.to_ascii_lowercase().as_str() {
        "x" | "vertical" => Ok(true),
        "y" | "horizontal" => Ok(false),
        _ => Err(Error::Refused(format!("axis is \"{axis}\"; use \"x\" for a vertical guide or \"y\" for a horizontal one"))),
    }
}

/// The sheet's guides as the commands return them.
fn listed(guides: &[sch::Guide]) -> serde_json::Value {
    json!(guides.iter().map(|g| json!({"axis": if g.vertical { "x" } else { "y" }, "at": g.at})).collect::<Vec<_>>())
}

cmd!(SCH_GUIDE_ADD, "sch.guide.add", "Add Guide", "Add a guide line to a schematic sheet, which the cursor snaps to when Snap Options > Guides is on: `axis` \"x\" is a vertical line at that x, \"y\" a horizontal line at that y. Adding a guide that exists changes nothing. The result lists the sheet's guides.", edits: true,
    example: json!({"sheet": 0, "axis": "x", "at": "1000mil"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { #[serde(default)] sheet: usize, axis: String, at: Len }
        let a: A = params("sch.guide.add", v)?;
        let g = sch::Guide { vertical: guide_axis(&a.axis)?, at: a.at.0 };
        let sh = sheet_mut(s, a.sheet)?;
        if !sh.guides.contains(&g) {
            sh.guides.push(g);
            sh.guides.sort();
        }
        Ok(json!({"guides": listed(&sh.guides)}))
    });

cmd!(SCH_GUIDE_REMOVE, "sch.guide.remove", "Remove Guide", "Remove the guide line at `at` on `axis` (\"x\" or \"y\") from a schematic sheet, or every guide of the sheet with `all`: true. The result lists the guides that are left.", edits: true,
    example: json!({"sheet": 0, "all": true}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { #[serde(default)] sheet: usize, axis: Option<String>, at: Option<Len>, #[serde(default)] all: bool }
        let a: A = params("sch.guide.remove", v)?;
        let sh = sheet_mut(s, a.sheet)?;
        if a.all {
            sh.guides.clear();
            return Ok(json!({"guides": []}));
        }
        let (Some(axis), Some(at)) = (a.axis, a.at) else { return Err(Error::Refused("say which guide: `axis` (\"x\" or \"y\") and `at`, or `all`: true (sch.guide.add made them)".into())) };
        let g = sch::Guide { vertical: guide_axis(&axis)?, at: at.0 };
        let Some(i) = sh.guides.iter().position(|x| *x == g) else { return Err(Error::Refused(format!("no {axis} guide at {} nm on sheet {}; its guides are {}", g.at, a.sheet, listed(&sh.guides)))) };
        sh.guides.remove(i);
        Ok(json!({"guides": listed(&sh.guides)}))
    });
