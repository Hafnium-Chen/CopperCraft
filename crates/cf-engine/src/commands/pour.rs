//! Polygon pours: add, edit, repour and remove. Pours are repoured only when asked (as in
//! Altium); `pcb.drc` lists pours whose fill no longer matches the copper around them.

use super::{Len, P, board_mut, net_of};
use crate::{Command, Error, Result, Session, params};
use cf_model::{Id, pcb};
use cf_pour::{Connect, Settings};
use serde::Deserialize;
use serde_json::{Value, json};

pub fn all() -> Vec<&'static Command> {
    vec![&PCB_POUR_ADD, &PCB_POUR_REPOUR, &PCB_POUR_SET, &PCB_POUR_REMOVE]
}

/// A copper layer: a number (0 = top) or "top" / "bottom".
#[derive(Deserialize, Clone)]
#[serde(untagged)]
enum LayerArg {
    N(u8),
    S(String),
}

fn layer(b: &pcb::Board, l: &LayerArg) -> Result<pcb::Layer> {
    let n = b.stack.copper_count().max(2);
    let i = match l {
        LayerArg::N(i) => *i as usize,
        LayerArg::S(s) => match s.to_ascii_lowercase().as_str() {
            "top" => 0,
            "bottom" => n - 1,
            _ => return Err(Error::Refused(format!("layer `{s}` is not a copper layer (use \"top\", \"bottom\" or a number, 0 = top)"))),
        },
    };
    if i >= n {
        return Err(Error::Refused(format!("layer {i} is past the bottom copper layer ({})", n - 1)));
    }
    Ok(pcb::Layer::Copper(i as u8))
}

/// Pour settings, saved with the pour; anything never set follows the board's rules
/// (Clearance, PolygonConnect).
#[derive(Deserialize, Default, Clone)]
#[serde(deny_unknown_fields)]
struct SettingsArg {
    clearance: Option<Len>,
    edge_clearance: Option<Len>,
    /// "relief" (thermal spokes), "direct" or "none".
    connect: Option<String>,
    spokes: Option<u8>,
    spoke_width: Option<Len>,
    air_gap: Option<Len>,
    min_width: Option<Len>,
    remove_islands: Option<bool>,
}

/// The pour's stored settings with `a` applied. Relief values left out keep the pour's or the
/// board's current ones.
fn apply(b: &pcb::Board, cur: &pcb::PourSettings, a: &SettingsArg) -> Result<pcb::PourSettings> {
    let mut o = *cur;
    o.clearance = a.clearance.map(|l| l.0).or(o.clearance);
    o.edge_clearance = a.edge_clearance.map(|l| l.0).or(o.edge_clearance);
    o.min_width = a.min_width.map(|l| l.0).or(o.min_width);
    let base = Settings::from_board(b).with_pour(cur);
    let (spokes, angle, width, gap) = match base.pads {
        Connect::Relief { spokes, angle, conductor_width, air_gap } => (spokes, angle, conductor_width, air_gap),
        _ => (4, 0.0, cf_model::geom::mil(10.0), cf_model::geom::mil(10.0)),
    };
    let relief = |angle: f64| pcb::PourConnect::Relief { spokes: a.spokes.unwrap_or(spokes), angle, width: a.spoke_width.map_or(width, |l| l.0), air_gap: a.air_gap.map_or(gap, |l| l.0) };
    let tweaks = a.spokes.is_some() || a.spoke_width.is_some() || a.air_gap.is_some();
    match a.connect.as_deref().map(str::to_ascii_lowercase).as_deref() {
        None if tweaks => o.pads = Some(relief(angle)),
        None => {}
        Some("relief") => o.pads = Some(relief(0.0)),
        Some("relief45") => o.pads = Some(relief(45.0)),
        Some("direct") => o.pads = Some(pcb::PourConnect::Direct),
        Some("none") => o.pads = Some(pcb::PourConnect::None),
        Some(x) => return Err(Error::Refused(format!("connect `{x}` is not a style (use \"relief\", \"relief45\", \"direct\" or \"none\")"))),
    }
    Ok(o)
}

/// Fill one pour and describe the result.
fn fill(b: &mut pcb::Board, id: Id) -> Result<Value> {
    let s = Settings::from_board(b);
    cf_pour::repour(b, id, &s).map_err(|e| Error::Refused(e.to_string()))?;
    Ok(summary(b, id))
}

fn summary(b: &pcb::Board, id: Id) -> Value {
    let Some(pcb::Kind::Pour(p)) = b.items.iter().find(|i| i.id == id).map(|i| &i.kind) else { return json!({"id": id.0}) };
    let area: f64 = p.fill.iter().map(|g| g.area()).sum::<f64>() / 1e12;
    let mut v = json!({"id": id.0, "name": p.name, "area_mm2": (area * 1000.0).round() / 1000.0, "islands": p.fill.len()});
    if p.fill.is_empty() {
        v["warning"] = json!(format!("pour {} came out empty: check its outline is inside the board and not fully covered by other nets' copper", p.name));
    }
    v
}

fn pour_mut(b: &mut pcb::Board, id: u64) -> Result<&mut pcb::Pour> {
    match b.items.iter_mut().find(|i| i.id == Id(id)).map(|i| &mut i.kind) {
        Some(pcb::Kind::Pour(p)) => Ok(p),
        Some(_) => Err(Error::Refused(format!("item {id} is not a pour"))),
        None => Err(Error::Refused(format!("no pour {id} on the board (pcb.pour.repour with no id lists them)"))),
    }
}

fn outline(points: Vec<P>) -> Result<Vec<cf_model::geom::Point>> {
    if points.len() < 3 {
        return Err(Error::Refused("a pour outline needs at least three points".into()));
    }
    Ok(points.into_iter().map(P::pt).collect())
}

cmd!(PCB_POUR_ADD, "pcb.pour.add", "Polygon Pour", "Add a copper pour (a filled area, usually a ground plane) on net `net` inside the outline `points`, and fill it at once. Copper of other nets is kept clear; pads of the net join with thermal spokes unless `settings.connect` is \"direct\". Returns the filled area and the number of separate copper islands.", edits: true,
    example: json!({"board": 0, "net": "GND", "layer": "bottom", "points": [[0, 0], ["25mm", 0], ["25mm", "15mm"], [0, "15mm"]], "settings": {"clearance": "0.3mm", "connect": "relief", "spoke_width": "0.3mm", "remove_islands": true}}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { #[serde(default)] board: usize, net: Option<String>, layer: LayerArg, points: Vec<P>, name: Option<String>, order: Option<u32>, #[serde(default)] settings: SettingsArg }
        let a: A = params("pcb.pour.add", v)?;
        let id = s.project.new_id();
        let b = board_mut(s, a.board)?;
        let layer = layer(b, &a.layer)?;
        let settings = apply(b, &pcb::PourSettings::default(), &a.settings)?;
        let net = net_of(b, a.net);
        let order = a.order.unwrap_or_else(|| b.items.iter().filter_map(|i| match &i.kind { pcb::Kind::Pour(p) => Some(p.order + 1), _ => None }).max().unwrap_or(0));
        let count = b.items.iter().filter(|i| matches!(i.kind, pcb::Kind::Pour(_))).count();
        let name = a.name.unwrap_or_else(|| format!("Polygon {}", count + 1));
        let pour = pcb::Pour { name, layer, outline: outline(a.points)?, net, order, remove_islands: a.settings.remove_islands.unwrap_or(true), settings, fill: vec![] };
        b.items.push(pcb::Item { id, origin: None, net, kind: pcb::Kind::Pour(pour) });
        fill(b, id)
    });

cmd!(PCB_POUR_REPOUR, "pcb.pour.repour", "Repour", "Recompute the fill of pour `id`, or of every pour on the board (in pour order) when `id` is left out. Run it after moving or routing copper near a pour; pcb.drc lists stale pours.", edits: true,
    example: json!({"board": 0}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { #[serde(default)] board: usize, id: Option<u64> }
        let a: A = params("pcb.pour.repour", v)?;
        let b = board_mut(s, a.board)?;
        let set = Settings::from_board(b);
        let ids = match a.id {
            Some(id) => {
                pour_mut(b, id)?;
                cf_pour::repour(b, Id(id), &set).map_err(|e| Error::Refused(e.to_string()))?;
                vec![Id(id)]
            }
            None => {
                cf_pour::repour_all_with(b, &set).map_err(|e| Error::Refused(e.to_string()))?;
                cf_pour::pour_ids(b)
            }
        };
        let pours: Vec<Value> = ids.iter().map(|id| summary(b, *id)).collect();
        Ok(json!({"pours": pours}))
    });

cmd!(PCB_POUR_SET, "pcb.pour.set", "Pour Properties", "Change pour `id`: its `name`, `net`, `layer`, outline `points`, `order` (lower pours first), `remove_islands` or `settings` (saved with the pour), then refill it.", edits: true,
    example: json!({"board": 0, "id": 50, "net": "GND", "remove_islands": false}),
    run: |s, v| {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct A { #[serde(default)] board: usize, id: u64, name: Option<String>, net: Option<String>, layer: Option<LayerArg>, points: Option<Vec<P>>, order: Option<u32>, remove_islands: Option<bool>, #[serde(default)] settings: SettingsArg }
        let a: A = params("pcb.pour.set", v)?;
        let b = board_mut(s, a.board)?;
        pour_mut(b, a.id)?;
        let layer = a.layer.as_ref().map(|l| layer(b, l)).transpose()?;
        let net = a.net.map(|n| net_of(b, Some(n)));
        let outline = a.points.map(outline).transpose()?;
        let cur = pour_mut(b, a.id)?.settings;
        let settings = apply(b, &cur, &a.settings)?;
        let item = b.items.iter_mut().find(|i| i.id == Id(a.id)).ok_or_else(|| Error::Refused(format!("no pour {}", a.id)))?;
        if let Some(n) = net {
            item.net = n;
        }
        let pcb::Kind::Pour(p) = &mut item.kind else { unreachable!() };
        if let Some(n) = net {
            p.net = n;
        }
        if let Some(name) = a.name {
            p.name = name;
        }
        if let Some(l) = layer {
            p.layer = l;
        }
        if let Some(o) = outline {
            p.outline = o;
        }
        if let Some(o) = a.order {
            p.order = o;
        }
        if let Some(r) = a.remove_islands.or(a.settings.remove_islands) {
            p.remove_islands = r;
        }
        p.settings = settings;
        item.origin = None;
        fill(b, Id(a.id))
    });

cmd!(PCB_POUR_REMOVE, "pcb.pour.remove", "Remove Pour", "Delete pour `id` and its fill.", edits: true,
    example: json!({"board": 0, "id": 50}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { #[serde(default)] board: usize, id: u64 }
        let a: A = params("pcb.pour.remove", v)?;
        let b = board_mut(s, a.board)?;
        pour_mut(b, a.id)?;
        b.items.retain(|i| i.id != Id(a.id));
        Ok(json!({"removed": a.id}))
    });

/// Ids of pours whose fill is out of date, for pcb.drc.
pub(crate) fn stale(s: &Session, board: usize) -> Vec<u64> {
    s.project.boards.get(board).map(|b| cf_pour::stale(b).into_iter().map(|i| i.0).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use crate::Session;
    use serde_json::json;

    fn led() -> Session {
        let mut s = Session::default();
        s.run_script(&serde_json::from_str(include_str!("../../../../examples/led-board/design.json")).unwrap()).unwrap();
        s
    }

    #[test]
    fn gnd_pour_on_the_led_board_bottom() {
        let mut s = led();
        let r = s.run("pcb.pour.add", json!({"board": 0, "net": "GND", "layer": "bottom", "points": [[0, 0], ["25mm", 0], ["25mm", "15mm"], [0, "15mm"]]})).unwrap();
        let id = r["id"].as_u64().unwrap();
        let area = r["area_mm2"].as_f64().unwrap();
        assert!(area > 250.0 && area < 375.0, "{r}");
        assert_eq!(r["islands"], 1, "{r}");
        let drc = s.run("pcb.drc", json!({"board": 0})).unwrap();
        assert_eq!(drc["count"], 0, "{drc}");
        assert_eq!(drc["stale_pours"], json!([]), "{drc}");

        // Moving copper under the pour makes it stale until it is repoured.
        s.run("pcb.place.line", json!({"board": 0, "layer": 1, "points": [["15mm", "12mm"], ["20mm", "12mm"]], "width": "0.3mm", "net": "VIN"})).unwrap();
        let drc = s.run("pcb.drc", json!({"board": 0})).unwrap();
        assert_eq!(drc["stale_pours"], json!([id]), "{drc}");
        let r = s.run("pcb.pour.repour", json!({"board": 0})).unwrap();
        assert!(r["pours"][0]["area_mm2"].as_f64().unwrap() < area);
        let drc = s.run("pcb.drc", json!({"board": 0})).unwrap();
        assert_eq!(drc["stale_pours"], json!([]), "{drc}");

        // Direct connect fills more; then remove it, and undo brings it back.
        let r = s.run("pcb.pour.set", json!({"board": 0, "id": id, "settings": {"connect": "direct"}})).unwrap();
        assert!(r["area_mm2"].as_f64().unwrap() > 0.0);
        // The style is saved with the pour, so the pour is not stale against the board rules.
        let drc = s.run("pcb.drc", json!({"board": 0})).unwrap();
        assert_eq!(drc["stale_pours"], json!([]), "{drc}");
        let line = serde_json::to_string(&s.project.boards[0].items.iter().find(|i| i.id.0 == id).unwrap().kind).unwrap();
        assert!(line.contains(r#""settings":{"pads":{"style":"direct"}}"#), "{line}");
        s.run("pcb.pour.remove", json!({"board": 0, "id": id})).unwrap();
        assert!(!s.project.boards[0].items.iter().any(|i| matches!(i.kind, cf_model::pcb::Kind::Pour(_))));
        s.undo();
        assert!(s.project.boards[0].items.iter().any(|i| matches!(i.kind, cf_model::pcb::Kind::Pour(_))));

        let e = s.run("pcb.pour.add", json!({"board": 0, "net": "GND", "layer": "inner", "points": [[0, 0], ["1mm", 0], ["1mm", "1mm"]]})).unwrap_err();
        assert!(e.to_string().contains("\"top\", \"bottom\""), "{e}");
    }

    #[test]
    fn a_via_dropped_on_a_pour_stitches_it() {
        let mut s = led();
        s.run("pcb.pour.add", json!({"board": 0, "net": "GND", "layer": "bottom", "points": [[0, 0], ["25mm", 0], ["25mm", "15mm"], [0, "15mm"]]})).unwrap();
        let r = s.run("pcb.place.via", json!({"board": 0, "at": ["2mm", "2mm"], "diameter": "0.6mm", "hole": "0.3mm"})).unwrap();
        assert_eq!(r["net"], "GND", "{r}");
        let drc = s.run("pcb.drc", json!({"board": 0})).unwrap();
        assert_eq!(drc["count"], 0, "{drc}");
        assert_eq!(drc["stale_pours"], json!([]), "{drc}");
        // Off the copper it has no net, and the pour clears around it.
        let r = s.run("pcb.place.via", json!({"board": 0, "at": ["40mm", "2mm"], "diameter": "0.6mm", "hole": "0.3mm"})).unwrap();
        assert_eq!(r["net"], json!(null), "{r}");
    }
}
