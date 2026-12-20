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

/// One copper layer asked for in `layers`: a name (a signal layer) or `{name, kind}`.
#[derive(Deserialize)]
#[serde(untagged)]
enum CuArg {
    Name(String),
    Full { name: String, #[serde(default)] kind: Option<String> },
}

#[derive(Deserialize)]
#[serde(untagged)]
enum LayersArg {
    Count(usize),
    List(Vec<CuArg>),
}

/// Every layer an item is drawn on, to renumber when the stack changes depth.
fn layers_of(k: &mut pcb::Kind) -> Vec<&mut pcb::Layer> {
    use pcb::Kind as K;
    match k {
        K::Track { layer, .. } | K::Arc { layer, .. } | K::Fill { layer, .. } | K::Region { layer, .. } => vec![layer],
        K::Via(v) => vec![&mut v.from, &mut v.to],
        K::Pad(p) => vec![&mut p.layer],
        K::Text(t) => vec![&mut t.layer],
        K::Pour(p) => vec![&mut p.layer],
    }
}

/// Rebuild the copper layers (top to bottom) with FR-4 between them, keeping the finished
/// thickness and the outer copper weight. Free copper on the old bottom moves to the new bottom;
/// copper on an inner layer the new stack drops is refused.
fn set_layers(b: &mut pcb::Board, arg: LayersArg) -> Result<()> {
    let list: Vec<(String, StackKind)> = match arg {
        LayersArg::Count(m) => (0..m).map(|i| (if i == 0 { "Top Layer".into() } else if i + 1 == m { "Bottom Layer".into() } else { format!("Mid-Layer {i}") }, StackKind::Signal)).collect(),
        LayersArg::List(v) => v
            .into_iter()
            .map(|c| match c {
                CuArg::Name(n) => Ok((n, StackKind::Signal)),
                CuArg::Full { name, kind } => match kind.as_deref().map(|k| k.to_ascii_lowercase()) {
                    None => Ok((name, StackKind::Signal)),
                    Some(k) if k == "signal" || k == "sig" => Ok((name, StackKind::Signal)),
                    Some(k) if k == "plane" => Ok((name, StackKind::Plane)),
                    Some(k) => Err(Error::Refused(format!("layer `{name}` has kind `{k}`: use \"signal\" or \"plane\""))),
                },
            })
            .collect::<Result<_>>()?,
    };
    let m = list.len();
    if !(2..=32).contains(&m) || m % 2 == 1 {
        return Err(Error::Refused(format!("{m} copper layers: give an even count from 2 to 32 (fabs build 2, 4, 6...), top to bottom")));
    }
    if let Some((n, _)) = list.iter().find(|(n, _)| n.trim().is_empty()) {
        return Err(Error::Refused(format!("a copper layer has an empty name `{n}`: name every layer")));
    }
    for (k, (n, kind)) in list.iter().enumerate() {
        if *kind == StackKind::Plane && (k == 0 || k + 1 == m) {
            return Err(Error::Refused(format!("`{n}` is an outer layer and parts sit on it: only inner layers can be planes")));
        }
    }
    let n = b.stack.copper_count().max(2);
    let map = |l: pcb::Layer| -> std::result::Result<pcb::Layer, usize> {
        match l {
            pcb::Layer::Copper(i) if i as usize + 1 == n => Ok(pcb::Layer::Copper(m as u8 - 1)),
            pcb::Layer::Copper(i) if i > 0 && i as usize + 1 >= m => Err(i as usize),
            _ => Ok(l),
        }
    };
    let mut gone: Vec<usize> = vec![];
    for it in b.items.iter_mut() {
        for l in layers_of(&mut it.kind) {
            match map(*l) {
                Ok(x) => *l = x,
                Err(i) => gone.push(i),
            }
        }
    }
    if let Some(i) = gone.iter().min() {
        let name = b.stack.layers.iter().find(|s| s.layer == Some(pcb::Layer::Copper(*i as u8))).map(|s| s.name.clone()).unwrap_or_else(|| format!("copper layer {i}"));
        return Err(Error::Refused(format!("{} items (tracks, vias, pours) use {name}, which a {m}-layer stack drops: delete or move them first", gone.len())));
    }
    let total = b.thickness();
    let old_cu: Vec<&pcb::StackLayer> = b.stack.layers.iter().filter(|l| matches!(l.kind, StackKind::Signal | StackKind::Plane)).collect();
    let outer = old_cu.first().map(|l| l.thickness).unwrap_or(35_000);
    let inner = old_cu.get(1).filter(|_| old_cu.len() > 2).map(|l| l.thickness).unwrap_or(35_000);
    let cu_sum = outer * 2 + inner * (m as Coord - 2);
    let masks = b.stack.layers.iter().any(|l| l.kind == StackKind::SolderMask);
    let other: Coord = b.stack.layers.iter().filter(|l| !matches!(l.kind, StackKind::Signal | StackKind::Plane | StackKind::Dielectric)).map(|l| l.thickness).sum::<Coord>() + if masks { 0 } else { 20_000 };
    let diel = total - cu_sum - other;
    if diel < mm(0.05) * (m as Coord - 1) {
        return Err(Error::Refused(format!("{:.2} mm is too thin for {m} copper layers; make the board thicker first", to_mm(total))));
    }
    let gaps = m as Coord - 1;
    let mut layers = vec![];
    let mut left = diel;
    for (k, (name, kind)) in list.into_iter().enumerate() {
        if k > 0 {
            let t = if k as Coord == gaps { left } else { diel / gaps };
            left -= t;
            let (dn, mat) = if k % 2 == 1 { ("Core", "FR-4") } else { ("Prepreg", "FR-4 prepreg") };
            layers.push(pcb::StackLayer { layer: None, name: if m == 2 { "Core".into() } else { format!("{dn} {}", k.div_ceil(2)) }, kind: StackKind::Dielectric, thickness: t, material: mat.into(), dielectric_constant: Some(4.5) });
        }
        let t = if k == 0 || k + 1 == m { outer } else { inner };
        layers.push(pcb::StackLayer { layer: Some(pcb::Layer::Copper(k as u8)), name, kind, thickness: t, material: "Copper".into(), dielectric_constant: None });
    }
    // Keep any non-copper, non-dielectric entries (mask, overlay, paste) at the outside.
    let top: Vec<pcb::StackLayer> = b.stack.layers.iter().take_while(|l| !matches!(l.kind, StackKind::Signal | StackKind::Plane | StackKind::Dielectric)).cloned().collect();
    let bottom: Vec<pcb::StackLayer> = b.stack.layers.iter().rev().take_while(|l| !matches!(l.kind, StackKind::Signal | StackKind::Plane | StackKind::Dielectric)).cloned().collect::<Vec<_>>().into_iter().rev().collect();
    b.stack.layers = top.into_iter().chain(layers).chain(bottom).collect();
    Ok(())
}

cmd!(PCB_STACKUP, "pcb.stackup", "Layer Stack", "Set what the fab builds: `layers`, the copper layers top to bottom (a count like 4, or names such as [\"Top Layer\", {\"name\": \"GND\", \"kind\": \"plane\"}, {\"name\": \"PWR\", \"kind\": \"plane\"}, \"Bottom Layer\"]; copper on the old bottom layer moves to the new one), finished `thickness` (\"1.6mm\"), `copper` weight of the outer layers (\"1oz\", \"2oz\", \"35um\") and of `inner_copper`, surface `finish` (HASL, HASL lead-free, ENIG, OSP...), solder `mask` and `silk` colours. With only `board` it returns the current stackup. It goes into the Gerber job file and the fab readme.", edits: true,
    example: json!({"board": 0, "thickness": "1.6mm", "copper": "1oz", "finish": "ENIG", "mask": "green", "silk": "white"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { #[serde(default)] board: usize, layers: Option<LayersArg>, thickness: Option<Len>, copper: Option<Value>, inner_copper: Option<Value>, finish: Option<String>, mask: Option<String>, silk: Option<String> }
        let a: A = params("pcb.stackup", v)?;
        let b = board_mut(s, a.board)?;
        if let Some(l) = a.layers {
            set_layers(b, l)?;
        }
        let n = b.stack.layers.iter().filter(|l| matches!(l.kind, StackKind::Signal | StackKind::Plane)).count();
        if a.copper.is_some() || a.inner_copper.is_some() || a.thickness.is_some() {
            let outer = a.copper.as_ref().map(copper).transpose()?;
            let inner = a.inner_copper.as_ref().map(copper).transpose()?;
            if inner.is_some() && n <= 2 {
                return Err(Error::Refused(format!("the board has {n} copper layers and no inner ones; leave inner_copper out")));
            }
            for (k, l) in b.stack.layers.iter_mut().filter(|l| matches!(l.kind, StackKind::Signal | StackKind::Plane)).enumerate() {
                let w = if k == 0 || k == n - 1 { outer } else { inner };
                if let Some(w) = w {
                    if !(mm(0.005)..=mm(0.21)).contains(&w) {
                        return Err(Error::Refused(format!("copper {:.0} um is outside 5 to 210 um (0.5oz is 17.5 um, 1oz 35 um, 2oz 70 um)", w as f64 / 1000.0)));
                    }
                    l.thickness = w;
                }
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

    #[test]
    fn stackup_layers_make_a_four_layer_board_and_move_the_bottom_copper() {
        let mut s = Session::default();
        s.run("pcb.board.add", json!({"name": "B"})).unwrap();
        s.run("pcb.place.line", json!({"board": 0, "layer": 1, "width": "0.2mm", "points": [["1mm", "1mm"], ["5mm", "1mm"]]})).unwrap();
        let r = s.run("pcb.stackup", json!({"board": 0, "layers": ["Top Layer", {"name": "GND", "kind": "plane"}, {"name": "PWR", "kind": "plane"}, "Bottom Layer"]})).unwrap();
        assert_eq!((r["copper_layers"].as_u64(), r["thickness_mm"].as_f64()), (Some(4), Some(1.6)), "{r}");
        let kinds: Vec<String> = r["layers"].as_array().unwrap().iter().map(|l| l["kind"].as_str().unwrap().to_string()).collect();
        assert_eq!(kinds, ["signal", "dielectric", "plane", "dielectric", "plane", "dielectric", "signal"]);
        let b = &s.project.boards[0];
        assert!(b.items.iter().any(|i| matches!(i.kind, cf_model::pcb::Kind::Track { layer: cf_model::pcb::Layer::Copper(3), .. })));
        // Planes on the outside, odd counts and dropping used inner layers are refused.
        assert!(s.run("pcb.stackup", json!({"board": 0, "layers": [{"name": "G", "kind": "plane"}, "B"]})).is_err());
        assert!(s.run("pcb.stackup", json!({"board": 0, "layers": 3})).is_err());
        s.run("pcb.place.line", json!({"board": 0, "layer": 1, "width": "0.2mm", "points": [["1mm", "3mm"], ["5mm", "3mm"]]})).unwrap();
        let e = s.run("pcb.stackup", json!({"board": 0, "layers": 2})).unwrap_err().to_string();
        assert!(e.contains("GND"), "{e}");
        assert_eq!(s.project.boards[0].stack.copper_count(), 4);
        s.run("pcb.stackup", json!({"board": 0, "layers": 6})).unwrap();
        assert!(s.project.boards[0].items.iter().any(|i| matches!(i.kind, cf_model::pcb::Kind::Track { layer: cf_model::pcb::Layer::Copper(5), .. })));
    }
}
