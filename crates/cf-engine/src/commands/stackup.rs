//! What the fab builds: board thickness, copper weight, surface finish and colours.

use super::{Len, board_mut};
use crate::{Command, Error, Result, params};
use cf_model::geom::{Coord, mm, to_mm};
use cf_model::pcb::{self, StackKind};
use serde::Deserialize;
use serde_json::{Value, json};

pub fn all() -> Vec<&'static Command> {
    vec![&PCB_STACKUP]
}

const FINISHES: &[(&str, &[&str])] = &[
    ("HASL lead-free", &["hasl lead-free", "hasl lead free", "lead-free hasl", "lead free hasl", "lf-hasl", "lf hasl", "hasl-lf", "hasl lf", "hal lead-free"]),
    ("HASL", &["hasl", "hasl leaded", "leaded hasl", "hal", "hal snpb"]),
    ("ENIG", &["enig", "immersion gold"]),
    ("OSP", &["osp"]),
    ("Immersion silver", &["immersion silver", "silver"]),
    ("Immersion tin", &["immersion tin", "tin"]),
    ("ENEPIG", &["enepig"]),
    ("None", &["none", "bare"]),
];
const MASKS: &[&str] = &["Green", "Red", "Yellow", "Blue", "White", "Black", "Purple", "Matte black", "Matte green"];
const SILKS: &[&str] = &["White", "Black", "Yellow"];

fn pick(what: &str, v: &str, list: &[&str]) -> Result<String> {
    let k = v.trim().replace(['_', '-'], " ").to_ascii_lowercase();
    list.iter()
        .find(|x| x.to_ascii_lowercase() == k)
        .map(|x| x.to_string())
        .ok_or_else(|| Error::Refused(format!("unknown {what} colour `{v}`: use one of {}", list.join(", "))))
}

fn finish(v: &str) -> Result<String> {
    let k = v.trim().replace('_', " ").to_ascii_lowercase();
    FINISHES
        .iter()
        .find(|(name, alias)| name.to_ascii_lowercase() == k || alias.contains(&k.as_str()))
        .map(|(name, _)| name.to_string())
        .ok_or_else(|| Error::Refused(format!("unknown finish `{v}`: use one of {}", FINISHES.iter().map(|f| f.0).collect::<Vec<_>>().join(", "))))
}

/// "1oz", "0.5 oz", "35um", "0.035mm" or nanometres.
fn copper(v: &Value) -> Result<Coord> {
    if let Some(s) = v.as_str()
        && let Some(n) = s.trim().to_ascii_lowercase().strip_suffix("oz")
    {
        let oz: f64 = n.trim().parse().map_err(|_| Error::Refused(format!("copper weight `{s}`: write it like \"1oz\" or \"35um\"")))?;
        return Ok((oz * 35_000.0).round() as Coord);
    }
    serde_json::from_value::<Len>(v.clone()).map(|l| l.0).map_err(|_| Error::Refused(format!("copper weight `{v}`: write it like \"1oz\" or \"35um\"")))
}

fn oz(t: Coord) -> String {
    let oz = t as f64 / 35_000.0;
    if (oz * 2.0 - (oz * 2.0).round()).abs() < 0.02 { format!("{}oz", (oz * 2.0).round() / 2.0) } else { format!("{:.0}um", t as f64 / 1000.0) }
}

/// The stackup as JSON, for the command result and the fab notes.
pub fn describe(b: &pcb::Board) -> Value {
    let fab = b.fab.clone().unwrap_or_default();
    let cu: Vec<&pcb::StackLayer> = b.stack.layers.iter().filter(|l| matches!(l.kind, StackKind::Signal | StackKind::Plane)).collect();
    let outer = cu.first().map(|l| l.thickness).unwrap_or(35_000);
    let inner = cu.get(1..cu.len().saturating_sub(1)).and_then(|s| s.first()).map(|l| l.thickness);
    json!({
        "thickness_mm": (to_mm(b.thickness()) * 1000.0).round() / 1000.0,
        "copper_layers": cu.len(),
        "outer_copper": oz(outer),
        "inner_copper": inner.map(oz),
        "finish": fab.finish,
        "mask": fab.mask,
        "silk": fab.silk,
        "layers": b.stack.layers.iter().map(|l| json!({"name": l.name, "kind": l.kind, "thickness_mm": to_mm(l.thickness), "material": l.material})).collect::<Vec<_>>(),
    })
}

cmd!(PCB_STACKUP, "pcb.stackup", "Layer Stack", "Set what the fab builds: finished `thickness` (\"1.6mm\"), `copper` weight of the outer layers (\"1oz\", \"2oz\", \"35um\") and of `inner_copper`, surface `finish` (HASL, HASL lead-free, ENIG, OSP...), solder `mask` and `silk` colours. With only `board` it returns the current stackup. It goes into the Gerber job file and the fab readme.", edits: true,
    example: json!({"board": 0, "thickness": "1.6mm", "copper": "1oz", "finish": "ENIG", "mask": "green", "silk": "white"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { #[serde(default)] board: usize, thickness: Option<Len>, copper: Option<Value>, inner_copper: Option<Value>, finish: Option<String>, mask: Option<String>, silk: Option<String> }
        let a: A = params("pcb.stackup", v)?;
        let b = board_mut(s, a.board)?;
        let n = b.stack.layers.iter().filter(|l| matches!(l.kind, StackKind::Signal | StackKind::Plane)).count();
        if a.copper.is_some() || a.inner_copper.is_some() || a.thickness.is_some() {
            let outer = a.copper.as_ref().map(copper).transpose()?;
            let inner = a.inner_copper.as_ref().map(copper).transpose()?;
            if inner.is_some() && n <= 2 {
                return Err(Error::Refused(format!("the board has {n} copper layers and no inner ones; leave inner_copper out")));
            }
            let mut k = 0;
            for l in b.stack.layers.iter_mut().filter(|l| matches!(l.kind, StackKind::Signal | StackKind::Plane)) {
                let w = if k == 0 || k == n - 1 { outer } else { inner };
                if let Some(w) = w {
                    if !(mm(0.005)..=mm(0.21)).contains(&w) {
                        return Err(Error::Refused(format!("copper {:.0} um is outside 5 to 210 um (0.5oz is 17.5 um, 1oz 35 um, 2oz 70 um)", w as f64 / 1000.0)));
                    }
                    l.thickness = w;
                }
                k += 1;
            }
            // Keep the finished thickness (the asked one, or the old one) by resizing the dielectrics.
            let want = a.thickness.map(|t| t.0).unwrap_or_else(|| b.thickness());
            if !(mm(0.2)..=mm(3.2)).contains(&want) {
                return Err(Error::Refused(format!("board thickness {:.2} mm is outside 0.2 to 3.2 mm (1.6 mm is standard)", to_mm(want))));
            }
            let diel: Coord = b.stack.layers.iter().filter(|l| l.kind == StackKind::Dielectric).map(|l| l.thickness).sum();
            let rest = b.thickness() - diel;
            let target = want - rest;
            if diel <= 0 || target < mm(0.05) {
                return Err(Error::Refused(format!("{:.2} mm is too thin for this copper; choose a thicker board or lighter copper", to_mm(want))));
            }
            let mut left = target;
            let count = b.stack.layers.iter().filter(|l| l.kind == StackKind::Dielectric).count();
            for (i, l) in b.stack.layers.iter_mut().filter(|l| l.kind == StackKind::Dielectric).enumerate() {
                let t = if i + 1 == count { left } else { (l.thickness as i128 * target as i128 / diel as i128) as Coord };
                l.thickness = t;
                left -= t;
            }
        }
        if a.finish.is_some() || a.mask.is_some() || a.silk.is_some() {
            let mut f = b.fab.clone().unwrap_or_default();
            if let Some(x) = &a.finish { f.finish = finish(x)? }
            if let Some(x) = &a.mask { f.mask = pick("mask", x, MASKS)? }
            if let Some(x) = &a.silk { f.silk = pick("silk", x, SILKS)? }
            b.fab = Some(f);
        }
        Ok(describe(b))
    });

#[cfg(test)]
mod tests {
    use crate::Session;
    use serde_json::json;

    #[test]
    fn stackup_sets_thickness_copper_finish_and_colours() {
        let mut s = Session::default();
        s.run("pcb.board.add", json!({"name": "B"})).unwrap();
        let r = s.run("pcb.stackup", json!({"board": 0})).unwrap();
        assert_eq!((r["thickness_mm"].as_f64(), r["outer_copper"].as_str(), r["finish"].as_str()), (Some(1.6), Some("1oz"), Some("HASL lead-free")));
        let r = s.run("pcb.stackup", json!({"board": 0, "thickness": "1mm", "copper": "2oz", "finish": "enig", "mask": "matte_black", "silk": "WHITE"})).unwrap();
        assert_eq!((r["thickness_mm"].as_f64(), r["outer_copper"].as_str(), r["finish"].as_str(), r["mask"].as_str()), (Some(1.0), Some("2oz"), Some("ENIG"), Some("Matte black")));
        let e = s.run("pcb.stackup", json!({"board": 0, "finish": "chocolate"})).unwrap_err().to_string();
        assert!(e.contains("ENIG") && e.contains("chocolate"), "{e}");
        assert!(s.run("pcb.stackup", json!({"board": 0, "inner_copper": "1oz"})).is_err());
        assert!(s.run("pcb.stackup", json!({"board": 0, "thickness": "0.1mm"})).is_err());
        // A refused change leaves the board as it was.
        assert_eq!(s.run("pcb.stackup", json!({"board": 0})).unwrap()["thickness_mm"].as_f64(), Some(1.0));
    }
}
