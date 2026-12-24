//! Polygon pours: add, edit, repour and remove. Scripts repour only when they ask; the app sets
//! `Session::follow_pours` so pours near an edit refill at once. `pcb.drc` lists pours whose fill
//! no longer matches the copper around them.

use super::{Len, P, board_mut};
use crate::{Command, Error, Result, Session, params};
use coppercraft_model::{Id, pcb};
use coppercraft_pour::{Connect, Settings};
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
/// (Clearance, PolygonConnect). `clearance` can only widen what the Clearance rules ask.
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
        _ => (4, 0.0, coppercraft_model::geom::mil(10.0), coppercraft_model::geom::mil(10.0)),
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
    coppercraft_pour::repour(b, id, &s).map_err(|e| Error::Refused(e.to_string()))?;
    Ok(summary(b, id))
}

fn summary(b: &pcb::Board, id: Id) -> Value {
    let Some(pcb::Kind::Pour(p)) = b.items.iter().find(|i| i.id == id).map(|i| &i.kind) else { return json!({"id": id.0}) };
    let area: f64 = p.fill.iter().map(|g| g.area()).sum::<f64>() / 1e12;
    // `+ 0.0` turns the -0.0 of an empty fill into 0.
    let mut v = json!({"id": id.0, "name": p.name, "area_mm2": (area * 1000.0).round() / 1000.0 + 0.0, "islands": p.fill.len()});
    if p.fill.is_empty() {
        v["warning"] = json!(empty_reason(b, id, p));
    }
    v
}

/// Why pour `id` came out empty: islands all removed for want of copper on its net, or no room at all.
fn empty_reason(b: &pcb::Board, id: Id, p: &pcb::Pour) -> String {
    let net = p.net.and_then(|n| b.nets.get(n.0 as usize)).map(|n| n.name.as_str());
    if let (Some(net), true) = (net, p.remove_islands) {
        let mut keep = b.clone();
        if let Some(pcb::Kind::Pour(q)) = keep.items.iter_mut().find(|i| i.id == id).map(|i| &mut i.kind) {
            q.remove_islands = false;
        }
        let st = Settings::from_board(&keep);
        let kept = coppercraft_pour::repour(&mut keep, id, &st).is_ok()
            && keep.items.iter().any(|i| i.id == id && matches!(&i.kind, pcb::Kind::Pour(q) if !q.fill.is_empty()));
        if kept {
            return format!("pour {} on {net}: no {net} copper inside, every island removed. Place or route {net} copper inside the outline and repour, pick another net, or set remove_islands false to keep the islands", p.name);
        }
    }
    format!("pour {} came out empty: its outline is outside the board, or other nets' copper and keepouts cover all of it", p.name)
}

/// The board's net `name`. A pour that removes islands never makes a net: with no copper on it,
/// every island goes and nothing is poured. One that keeps its islands may start a new net (a plane).
fn pour_net(b: &mut pcb::Board, name: Option<String>, islands: bool) -> Result<Option<pcb::NetId>> {
    let Some(name) = name else { return Ok(None) };
    if let Some(n) = b.net(&name) {
        return Ok(Some(n));
    }
    if !islands {
        b.nets.push(pcb::Net { name });
        return Ok(Some(pcb::NetId(b.nets.len() as u32 - 1)));
    }
    let mut nets: Vec<&str> = b.nets.iter().map(|n| n.name.as_str()).filter(|n| !n.is_empty()).collect();
    nets.sort_unstable();
    let list = if nets.is_empty() { "it has no nets yet".to_string() } else { format!("its nets are {}", nets.join(", ")) };
    Err(Error::Refused(format!("no net {name} on the board ({list}): a pour only joins copper already on its net. Pick one of those, place {name} copper first, set remove_islands false to pour it as a plane, or leave out net for a No Net pour")))
}

fn pour_mut(b: &mut pcb::Board, id: u64) -> Result<&mut pcb::Pour> {
    match b.items.iter_mut().find(|i| i.id == Id(id)).map(|i| &mut i.kind) {
        Some(pcb::Kind::Pour(p)) => Ok(p),
        Some(_) => Err(Error::Refused(format!("item {id} is not a pour"))),
        None => Err(Error::Refused(format!("no pour {id} on the board (pcb.pour.repour with no id lists them)"))),
    }
}

fn outline(points: Vec<P>) -> Result<Vec<coppercraft_model::geom::Point>> {
    if points.len() < 3 {
        return Err(Error::Refused("a pour outline needs at least three points".into()));
    }
    Ok(points.into_iter().map(P::pt).collect())
}

cmd!(PCB_POUR_ADD, "pcb.pour.add", "Polygon Pour", "Add a copper pour (a filled area, usually a ground plane) on net `net` inside the outline `points`, and fill it at once. Copper of other nets is kept clear by the Clearance rule for the pour (`InPolygon`) and each object, or by `settings.clearance` where that is wider; pads of the net join with thermal spokes unless `settings.connect` is \"direct\". Returns the filled area and the number of separate copper islands.", edits: true,
    example: json!({"board": 0, "net": "GND", "layer": "bottom", "points": [[0, 0], ["25mm", 0], ["25mm", "15mm"], [0, "15mm"]], "settings": {"clearance": "0.3mm", "connect": "relief", "spoke_width": "0.3mm", "remove_islands": true}}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { #[serde(default)] board: usize, net: Option<String>, layer: LayerArg, points: Vec<P>, name: Option<String>, order: Option<u32>, #[serde(default)] settings: SettingsArg }
        let a: A = params("pcb.pour.add", v)?;
        let id = s.project.new_id();
        let b = board_mut(s, a.board)?;
        let layer = layer(b, &a.layer)?;
        let settings = apply(b, &pcb::PourSettings::default(), &a.settings)?;
        let net = pour_net(b, a.net, a.settings.remove_islands.unwrap_or(true))?;
        let order = a.order.unwrap_or_else(|| b.items.iter().filter_map(|i| match &i.kind { pcb::Kind::Pour(p) => Some(p.order + 1), _ => None }).max().unwrap_or(0));
        let count = b.items.iter().filter(|i| matches!(i.kind, pcb::Kind::Pour(_))).count();
        let name = a.name.unwrap_or_else(|| format!("Polygon {}", count + 1));
        let pour = pcb::Pour { name, layer, outline: outline(a.points)?, net, order, remove_islands: a.settings.remove_islands.unwrap_or(true), settings, fill: Default::default(), poured: 0 };
        b.items.push(pcb::Item { id, origin: None, net, kind: pcb::Kind::Pour(pour) }.into());
        fill(b, id)
    });

cmd!(PCB_POUR_REPOUR, "pcb.pour.repour", "Repour", "Recompute the fill of pour `id`, of the pours in `ids` (in pour order), or of every pour on the board (in pour order) when both are left out. Run it after moving or routing copper near a pour; pcb.drc lists stale pours.", edits: true,
    example: json!({"board": 0}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { #[serde(default)] board: usize, id: Option<u64>, ids: Option<Vec<u64>> }
        let a: A = params("pcb.pour.repour", v)?;
        let b = board_mut(s, a.board)?;
        let set = Settings::from_board(b);
        let ids = match a.id {
            None if a.ids.is_some() => {
                let want = a.ids.unwrap_or_default();
                for id in &want {
                    pour_mut(b, *id)?;
                }
                let ordered: Vec<Id> = coppercraft_pour::pour_ids(b).into_iter().filter(|i| want.contains(&i.0)).collect();
                coppercraft_pour::repour_many(b, &ordered, &set).map_err(|e| Error::Refused(e.to_string()))?;
                ordered
            }
            Some(id) => {
                pour_mut(b, id)?;
                coppercraft_pour::repour(b, Id(id), &set).map_err(|e| Error::Refused(e.to_string()))?;
                vec![Id(id)]
            }
            None => {
                coppercraft_pour::repour_all_with(b, &set).map_err(|e| Error::Refused(e.to_string()))?;
                coppercraft_pour::pour_ids(b)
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
        let islands = a.remove_islands.or(a.settings.remove_islands).unwrap_or(pour_mut(b, a.id)?.remove_islands);
        let layer = a.layer.as_ref().map(|l| layer(b, l)).transpose()?;
        let net = match a.net { Some(n) => Some(pour_net(b, Some(n), islands)?), None => None };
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
    s.project.boards.get(board).map(|b| coppercraft_pour::stale(b).into_iter().map(|i| i.0).collect()).unwrap_or_default()
}

/// Board `bi` flattened for checks ([`coppercraft_model::panel::flatten`]), with each panel copy of a pour
/// taken as current while its source pour on the embedded board is: a copy goes stale only with
/// its source.
pub(crate) fn flat_for_checks(project: &coppercraft_model::Project, bi: usize) -> std::result::Result<pcb::Board, String> {
    let mut flat = coppercraft_model::panel::flatten(project, bi)?;
    let Some(panel) = project.boards.get(bi) else { return Ok(flat) };
    let mut k = panel.items.len();
    let mut fresh = vec![];
    for a in &panel.arrays {
        let (_, child) = coppercraft_model::panel::child(project, a)?;
        let stale = coppercraft_pour::stale(child);
        for _ in coppercraft_model::panel::copies(a) {
            for (src, copy) in child.items.iter().zip(&flat.items[k.min(flat.items.len())..]) {
                if matches!(src.kind, pcb::Kind::Pour(_)) && !stale.contains(&src.id) {
                    fresh.push(copy.id);
                }
            }
            k += child.items.len();
        }
    }
    if !fresh.is_empty() {
        coppercraft_pour::restamp(&mut flat, &fresh);
    }
    Ok(flat)
}

/// pcb.drc's warning for each stale pour, shaped like a coppercraft-drc violation, at the pour's first corner.
pub(crate) fn stale_violations(s: &Session, board: usize, stale: &[u64]) -> Vec<Value> {
    let Some(b) = s.project.boards.get(board) else { return vec![] };
    stale.iter().filter_map(|&id| {
        let it = b.items.iter().find(|i| i.id == Id(id))?;
        let pcb::Kind::Pour(p) = &it.kind else { return None };
        let at = p.outline.first().copied().unwrap_or_default();
        Some(json!({
            "kind": "pour_out_of_date",
            "severity": "warning",
            "message": format!("pour {} out of date (T,G,A or repour)", p.name),
            "at": at,
            "items": [{"item": id}],
            "objects": [coppercraft_drc::names::describe(b, &coppercraft_drc::ItemRef::Item(Id(id)))],
        }))
    }).collect()
}

/// Altium's "repour all dependent polygons after editing": after a command moves, adds or
/// removes parts or copper, repour the poured pours whose outline comes near what changed.
/// Pours never poured (no fill) stay as they are. `Session::follow_pours` turns it on.
pub(crate) fn follow(before: &coppercraft_model::Project, project: &mut coppercraft_model::Project) -> Result<()> {
    use coppercraft_model::geom::Rect;
    use std::collections::HashMap;
    for (bi, b) in project.boards.iter_mut().enumerate() {
        let Some(old) = before.boards.get(bi) else { continue };
        if coppercraft_model::Shared::same(b, old) {
            continue;
        }
        if !b.items.iter().any(|i| matches!(&i.kind, pcb::Kind::Pour(p) if !p.fill.is_empty())) {
            continue;
        }
        let mut area = Rect::EMPTY;
        fn comps(b: &pcb::Board) -> HashMap<Id, &pcb::Component> {
            b.components.iter().map(|c| (c.id, &**c)).collect()
        }
        let (was, now) = (comps(old), comps(b));
        for (id, c) in &now {
            if was.get(id) != Some(c) {
                area = area.union(super::align::body_box(c));
                if let Some(w) = was.get(id) {
                    area = area.union(super::align::body_box(w));
                }
            }
        }
        for (id, w) in &was {
            if !now.contains_key(id) {
                area = area.union(super::align::body_box(w));
            }
        }
        fn copper(b: &pcb::Board) -> HashMap<Id, &pcb::Item> {
            b.items.iter().filter(|i| !matches!(i.kind, pcb::Kind::Pour(_) | pcb::Kind::Text(_))).map(|i| (i.id, &**i)).collect()
        }
        let (was, now) = (copper(old), copper(b));
        let ext = |i: &pcb::Item| -> Rect {
            let pts = |v: &[coppercraft_model::geom::Point]| v.iter().copied().collect::<Rect>();
            match &i.kind {
                pcb::Kind::Track { a, b, width, .. } => pts(&[*a, *b]).inflate(width / 2),
                pcb::Kind::Arc { arc, width, .. } => arc.bbox().inflate(width / 2),
                pcb::Kind::Via(v) => Rect::new(v.at, v.at).inflate(v.diameter / 2),
                pcb::Kind::Pad(p) => Rect::new(p.at, p.at).inflate(p.size.x.max(p.size.y) / 2),
                pcb::Kind::Fill { a, b, angle, .. } => pts(&coppercraft_model::outline::fill_ring(*a, *b, *angle)),
                pcb::Kind::Region { polygon, .. } => polygon.bbox(),
                pcb::Kind::Pour(_) | pcb::Kind::Text(_) | pcb::Kind::Dimension(_) => Rect::EMPTY,
            }
        };
        for (id, i) in &now {
            if was.get(id) != Some(i) {
                area = area.union(ext(i));
                if let Some(w) = was.get(id) {
                    area = area.union(ext(w));
                }
            }
        }
        for (id, w) in &was {
            if !now.contains_key(id) {
                area = area.union(ext(w));
            }
        }
        if area == Rect::EMPTY {
            continue;
        }
        // Clearances reach past the copper itself.
        let reach = coppercraft_model::rules::Clearances::of(&b.rules).reach().max(coppercraft_model::geom::mm(2.0));
        let area = area.inflate(reach);
        let set = coppercraft_pour::Settings::from_board(b);
        // The poured pours the edit comes near and, as a new fill is new copper, the later ones beside those.
        let stack = coppercraft_model::copper::layers(b);
        let mut near: Vec<(Id, Option<usize>, Rect)> = vec![];
        for id in coppercraft_pour::pour_ids(b) {
            let Some(pcb::Kind::Pour(p)) = b.items.iter().find(|i| i.id == id).map(|i| &i.kind) else { continue };
            let on = p.outline.iter().copied().collect::<Rect>();
            let pos = coppercraft_model::copper::position(&stack, p.layer);
            let beside = || near.iter().any(|(_, layer, r)| *layer == pos && r.inflate(reach).intersects(&on));
            if !p.fill.is_empty() && (on.intersects(&area) || beside()) {
                near.push((id, pos, on));
            }
        }
        let near: Vec<Id> = near.into_iter().map(|n| n.0).collect();
        // Of those, only the ones whose copper changed: an edit on one layer leaves the others' fills alone.
        coppercraft_pour::repour_changed(b, &near, &set).map_err(|e| Error::Refused(format!("could not repour the pours near the change: {e}")))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::Session;
    use serde_json::json;

    fn led() -> Session {
        let mut s = crate::session();
        s.run_script(&serde_json::from_str(include_str!("../../../../examples/led-board/design.json")).unwrap()).unwrap();
        s
    }

    #[test]
    fn a_pour_never_makes_a_net_it_cannot_fill_and_says_why_it_is_empty() {
        let mut s = crate::session();
        s.run("pcb.board.add", json!({"name": "B"})).unwrap();
        s.run("pcb.outline.rect", json!({"a": [0, 0], "b": ["40mm", "30mm"]})).unwrap();
        let area = json!([["2mm", "2mm"], ["20mm", "2mm"], ["20mm", "20mm"], ["2mm", "20mm"]]);
        // No GND on the board: refused, and no net appears.
        let e = s.run("pcb.pour.add", json!({"net": "GND", "layer": "top", "points": area})).unwrap_err().to_string();
        assert!(e.contains("no net GND on the board") && e.contains("No Net"), "{e}");
        assert!(s.project.boards[0].nets.iter().all(|n| n.name != "GND"));
        // GND exists but none of its copper is inside: every island goes, and the warning says so.
        s.run("pcb.place.line", json!({"board": 0, "layer": 0, "points": [["30mm", "25mm"], ["38mm", "25mm"]], "width": "0.3mm", "net": "GND"})).unwrap();
        let r = s.run("pcb.pour.add", json!({"net": "GND", "layer": "top", "points": area})).unwrap();
        assert_eq!((r["islands"].as_u64(), r["area_mm2"].to_string().as_str()), (Some(0), "0.0"), "{r}");
        assert!(r["warning"].as_str().unwrap().contains("no GND copper inside, every island removed"), "{r}");
        // A No Net pour keeps its copper.
        let r = s.run("pcb.pour.add", json!({"layer": "bottom", "points": area})).unwrap();
        assert!(r["area_mm2"].as_f64().unwrap() > 250.0 && r.get("warning").is_none(), "{r}");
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
        assert!(!s.project.boards[0].items.iter().any(|i| matches!(i.kind, coppercraft_model::pcb::Kind::Pour(_))));
        s.undo();
        assert!(s.project.boards[0].items.iter().any(|i| matches!(i.kind, coppercraft_model::pcb::Kind::Pour(_))));

        let e = s.run("pcb.pour.add", json!({"board": 0, "net": "GND", "layer": "inner", "points": [[0, 0], ["1mm", 0], ["1mm", "1mm"]]})).unwrap_err();
        assert!(e.to_string().contains("\"top\", \"bottom\""), "{e}");
    }

    #[test]
    fn with_follow_pours_a_moved_part_takes_the_pour_with_it() {
        for follow in [false, true] {
            let mut s = led();
            s.follow_pours = follow;
            let id = s.run("pcb.pour.add", json!({"board": 0, "net": "GND", "layer": "top", "points": [[0, 0], ["25mm", 0], ["25mm", "15mm"], [0, "15mm"]]})).unwrap()["id"].as_u64().unwrap();
            let r1 = s.project.boards[0].components.iter().find(|c| c.designator == "R1").unwrap().id.0;
            s.run("pcb.component.place", json!({"board": 0, "designator": "R1", "at": ["13mm", "6mm"]})).unwrap();
            let drc = s.run("pcb.drc", json!({"board": 0})).unwrap();
            assert_eq!(drc["stale_pours"], if follow { json!([]) } else { json!([id]) }, "follow {follow}: {drc}");
            // One undo puts the part and the fill back together.
            if follow {
                s.run("edit.move", json!({"items": [{"in": "board", "board": 0, "id": r1}], "dx": "1mm", "dy": 0})).unwrap();
                assert_eq!(s.run("pcb.drc", json!({"board": 0})).unwrap()["stale_pours"], json!([]));
                s.undo();
                assert_eq!(s.run("pcb.drc", json!({"board": 0})).unwrap()["stale_pours"], json!([]));
            }
        }
    }

    /// A track cut through one layer's pour refills that pour once, and no other.
    #[test]
    fn with_follow_pours_an_edit_refills_only_the_pours_it_changes() {
        let mut s = led();
        s.follow_pours = true;
        let square = json!([[0, 0], ["25mm", 0], ["25mm", "15mm"], [0, "15mm"]]);
        for layer in ["top", "bottom"] {
            s.run("pcb.pour.add", json!({"board": 0, "net": "GND", "layer": layer, "points": square, "settings": {"remove_islands": false}})).unwrap();
        }
        let before = coppercraft_pour::fills_poured();
        s.run("pcb.route", json!({"board": 0, "from": "R1.2", "to": "D1.2", "layer": "top"})).unwrap();
        assert_eq!(coppercraft_pour::fills_poured() - before, 1);
        assert!(coppercraft_pour::stale(&s.project.boards[0]).is_empty());
    }

    /// A refilled pour is new copper for the pours after it, even those the edit itself is far from.
    #[test]
    fn with_follow_pours_the_pour_beside_a_refilled_one_is_refilled_too() {
        let mut s = led();
        s.follow_pours = true;
        for (net, a, b) in [("GND", "0mm", "14mm"), ("VIN", "14mm", "25mm")] {
            s.run("pcb.pour.add", json!({"board": 0, "net": net, "layer": "bottom", "points": [[a, 0], [b, 0], [b, "15mm"], [a, "15mm"]], "settings": {"remove_islands": false}})).unwrap();
        }
        s.run("pcb.pour.repour", json!({"board": 0})).unwrap();
        let before = coppercraft_pour::fills_poured();
        s.run("pcb.place.line", json!({"board": 0, "layer": 1, "points": [["3mm", "7mm"], ["5mm", "7mm"]], "width": "0.3mm", "net": "VIN"})).unwrap();
        assert_eq!(coppercraft_pour::fills_poured() - before, 2);
        assert!(coppercraft_pour::stale(&s.project.boards[0]).is_empty());
    }

    /// A scoped rule can keep a net's copper far from the pour, which then follows edits as far off.
    #[test]
    fn with_follow_pours_an_edit_refills_a_pour_a_wide_scoped_gap_away() {
        let mut s = led();
        s.follow_pours = true;
        s.run("rules.set", json!({"board": 0, "name": "HV", "kind": "Clearance", "priority": 1, "scope1": "InNet('VIN')", "scope2": "All", "values": {"GAP": "5mm"}})).unwrap();
        s.run("pcb.pour.add", json!({"board": 0, "net": "GND", "layer": "bottom", "points": [[0, 0], ["10mm", 0], ["10mm", "15mm"], [0, "15mm"]], "settings": {"remove_islands": false}})).unwrap();
        s.run("pcb.pour.repour", json!({"board": 0})).unwrap();
        s.run("pcb.place.line", json!({"board": 0, "layer": 1, "points": [["14mm", "5mm"], ["14mm", "10mm"]], "width": "0.3mm", "net": "VIN"})).unwrap();
        let b = &s.project.boards[0];
        assert!(coppercraft_pour::stale(b).is_empty());
        let at = coppercraft_model::geom::pt(coppercraft_model::geom::mm(9.5), coppercraft_model::geom::mm(7.5));
        assert!(!b.items.iter().any(|i| matches!(&i.kind, coppercraft_model::pcb::Kind::Pour(p) if p.fill.iter().any(|f| f.contains(at)))));
    }

    /// pcb.drc compares the hashes stored on the pours and never pours: a part moved under a
    /// pour makes that pour stale (one violation), silk text does not, and the hash survives a
    /// save and load.
    #[test]
    fn drc_never_pours_and_only_copper_near_a_pour_makes_it_stale() {
        let mut s = crate::session();
        let script: Vec<serde_json::Value> = serde_json::from_str(include_str!("../../../../examples/usb_led_board.json")).unwrap();
        // Up to the pours; the rest saves and writes outputs.
        let upto = script.iter().position(|c| c["command"] == "pcb.drc").unwrap();
        s.run_script(&json!(script[..upto])).unwrap();
        let pours = coppercraft_pour::pour_ids(&s.project.boards[0]);
        assert_eq!(pours.len(), 2);
        let drc = |s: &mut Session| {
            let before = coppercraft_pour::fills_poured();
            let drc = s.run("pcb.drc", json!({"board": 0})).unwrap();
            assert_eq!(coppercraft_pour::fills_poured(), before, "pcb.drc poured a fill");
            let stale: Vec<u64> = serde_json::from_value(drc["stale_pours"].clone()).unwrap();
            let flagged = drc["violations"].as_array().unwrap().iter().filter(|v| v["kind"] == "unpoured_polygon" || v["kind"] == "pour_out_of_date").count();
            assert_eq!(flagged, stale.len(), "one violation per stale pour: {drc}");
            stale
        };
        assert_eq!(drc(&mut s), Vec::<u64>::new());

        s.run("pcb.place.text", json!({"board": 0, "at": ["30mm", "26mm"], "text": "NOT COPPER", "height": "1mm"})).unwrap();
        assert_eq!(drc(&mut s), Vec::<u64>::new(), "silk text made a pour stale");
        let text = serde_json::to_string(&s.project.boards[0]).unwrap();
        s.project.boards[0] = serde_json::from_str(&text).unwrap();
        assert_eq!(drc(&mut s), Vec::<u64>::new(), "the hash did not survive a save and load");

        // R3 is a top side 0603: the top pour goes stale, the bottom one does not.
        s.run("pcb.component.place", json!({"board": 0, "designator": "R3", "at": ["30mm", "21.5mm"]})).unwrap();
        assert_eq!(drc(&mut s), vec![pours[0].0]);
        s.run("pcb.pour.repour", json!({"board": 0})).unwrap();
        assert_eq!(drc(&mut s), Vec::<u64>::new());
    }

    /// An Altium polygon comes in with Altium's fill taken as current: pcb.drc reports no out of
    /// date pour until copper near it changes.
    #[test]
    fn an_imported_pour_is_current_until_something_changes() {
        use coppercraft_altium::ole::Compound;
        use coppercraft_altium::pcb::{PcbDoc, PropRecord, Record, Region};
        let dir = std::env::temp_dir().join(format!("coppercraft-pour-import-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Board.PcbDoc");
        let mut doc = PcbDoc::from_compound(Compound::default());
        doc.board_records_mut().push(PropRecord::from_pairs(&[("LAYER1NAME", "Top Layer")]));
        doc.nets_mut().push(PropRecord::from_pairs(&[("NAME", "GND")]));
        doc.nets_mut().push(PropRecord::from_pairs(&[("NAME", "VCC")]));
        let corners = [(0, 0), (1000, 0), (1000, 1000), (0, 1000)];
        let mut poly: Vec<(String, String)> = vec![("LAYER".into(), "TOP".into()), ("NET".into(), "0".into()), ("NAME".into(), "GND".into())];
        for (i, (x, y)) in corners.iter().enumerate() {
            poly.push((format!("KIND{i}"), "0".into()));
            poly.push((format!("VX{i}"), format!("{x}mil")));
            poly.push((format!("VY{i}"), format!("{y}mil")));
        }
        doc.polygons_mut().push(PropRecord::from_pairs(&poly));
        // Altium's fill: one region of polygon 0, 20 mil inside the outline (1 mil = 10000 units).
        let mut sub = vec![1u8, 0, 0, 0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0, 0];
        sub.extend_from_slice(PropRecord::from_pairs(&[("V7_LAYER", "TOP"), ("KIND", "0")]).raw());
        sub.extend_from_slice(&4u32.to_le_bytes());
        for (x, y) in [(20.0, 20.0), (980.0, 20.0), (980.0, 980.0), (20.0, 980.0)] {
            sub.extend_from_slice(&(x * 1e4f64).to_le_bytes());
            sub.extend_from_slice(&(y * 1e4f64).to_le_bytes());
        }
        let mut raw = vec![11u8];
        raw.extend_from_slice(&(sub.len() as u32).to_le_bytes());
        raw.extend(sub);
        doc.regions_mut().push(Region::from_raw(raw));
        doc.to_compound().write(&path).unwrap();

        let mut s = crate::session();
        s.run("project.import_altium", json!({"path": path})).unwrap();
        let b = &s.project.boards[0];
        let fill = b.items.iter().find_map(|i| match &i.kind { coppercraft_model::pcb::Kind::Pour(p) => Some(p.fill.len()), _ => None });
        assert_eq!(fill, Some(1), "the pour came in with Altium's fill");
        let out_of_date = |s: &mut Session| {
            let drc = s.run("pcb.drc", json!({"board": 0})).unwrap();
            drc["violations"].as_array().unwrap().iter().filter(|v| v["kind"] == "pour_out_of_date" || v["kind"] == "unpoured_polygon").count()
        };
        assert_eq!(out_of_date(&mut s), 0);
        s.run("pcb.place.line", json!({"board": 0, "layer": 0, "net": "VCC", "width": "10mil", "points": [["300mil", "500mil"], ["700mil", "500mil"]]})).unwrap();
        assert_eq!(out_of_date(&mut s), 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A polygon Altium never poured has no copper to take as current, so it stays unpoured.
    #[test]
    fn an_imported_empty_polygon_is_not_exported() {
        use coppercraft_altium::ole::Compound;
        use coppercraft_altium::pcb::{PcbDoc, PropRecord};
        let dir = std::env::temp_dir().join(format!("coppercraft-pour-bare-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Board.PcbDoc");
        let mut doc = PcbDoc::from_compound(Compound::default());
        // With the board's outline, which Gerbers need: adding one later would itself date the pour.
        doc.board_records_mut().push(PropRecord::from_pairs(&[("LAYER1NAME", "Top Layer"), ("KIND0", "0"), ("VX0", "0mil"), ("VY0", "0mil"), ("KIND1", "0"), ("VX1", "1000mil"), ("VY1", "0mil"), ("KIND2", "0"), ("VX2", "1000mil"), ("VY2", "1000mil")]));
        doc.nets_mut().push(PropRecord::from_pairs(&[("NAME", "GND")]));
        doc.polygons_mut().push(PropRecord::from_pairs(&[("LAYER", "TOP"), ("NET", "0"), ("NAME", "Ground"), ("KIND0", "0"), ("VX0", "0mil"), ("VY0", "0mil"), ("KIND1", "0"), ("VX1", "900mil"), ("VY1", "0mil"), ("KIND2", "0"), ("VX2", "900mil"), ("VY2", "900mil")]));
        doc.to_compound().write(&path).unwrap();

        let mut s = crate::session();
        s.run("project.import_altium", json!({"path": path})).unwrap();
        // Altium's "UnpouredPolygon" rule, which this hand-made file lacks.
        use coppercraft_model::rules::{Rule, RuleKind};
        s.project.boards[0].rules.push(Rule::new(RuleKind::ModifiedPolygon, "UnpouredPolygon", 1));
        let drc = s.run("pcb.drc", json!({"board": 0})).unwrap();
        assert!(drc["violations"].as_array().unwrap().iter().any(|v| v["kind"] == "unpoured_polygon" && v["message"].as_str().unwrap().contains("has not been poured")), "{drc}");
        let err = s.run("export.gerbers", json!({"dir": dir.join("out")})).unwrap_err().to_string();
        let id = s.project.boards[0].items.iter().find(|i| matches!(i.kind, coppercraft_model::pcb::Kind::Pour(_))).unwrap().id.0;
        assert!(err.contains("\"Ground\"") && err.contains(&format!("pcb.pour.repour {{\"board\": 0, \"ids\": [{id}]}}")), "{err}");
        assert!(!dir.join("out").exists());
        std::fs::remove_dir_all(&dir).ok();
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

    #[test]
    fn a_gnd_pad_in_a_gnd_pour_gets_spokes_in_the_fill_and_the_gerber() {
        use coppercraft_model::geom::{Coord, Point, pt};
        let mut s = led();
        s.run("pcb.pour.add", json!({"board": 0, "net": "GND", "layer": "top", "points": [[0, 0], ["25mm", 0], ["25mm", "15mm"], [0, "15mm"]]})).unwrap();
        let b = &s.project.boards[0];
        let gnd = b.net("GND").unwrap();
        let (fill, gap, spoke) = b.items.iter().find_map(|i| match &i.kind {
            coppercraft_model::pcb::Kind::Pour(p) => match coppercraft_pour::Settings::from_board(b).with_pour(&p.settings).pads {
                coppercraft_pour::Connect::Relief { air_gap, conductor_width, .. } => Some((p.fill.clone(), air_gap, conductor_width)),
                other => panic!("a new pour connects pads by relief, not {other:?}"),
            },
            _ => None,
        }).unwrap();
        let in_fill = |q: Point| fill.iter().any(|g| g.contains(q));
        let files = coppercraft_gerber::render(b, &coppercraft_gerber::Options::default());
        let (name, text) = files.iter().find(|(n, _)| n.ends_with("F_Cu.gbr")).unwrap();
        let cu = coppercraft_gerber::read::read_text(name, text);
        let mut pads = 0;
        for c in &b.components {
            let xf = c.placement.xf();
            for it in &c.footprint.items {
                let coppercraft_model::pcb::Kind::Pad(p) = &it.kind else { continue };
                if p.net.or(it.net) != Some(gnd) || !matches!(p.layer, coppercraft_model::pcb::Layer::Copper(0) | coppercraft_model::pcb::Layer::MultiLayer) {
                    continue;
                }
                pads += 1;
                // A point in the pad's own frame, on the board.
                let at = |x: f64, y: f64| xf.apply(p.at + pt(x as Coord, y as Coord).rotated(p.angle));
                let (hx, hy, g) = (p.size.x as f64 / 2.0, p.size.y as f64 / 2.0, gap as f64);
                let axes = [at(hx + g / 2.0, 0.0), at(-hx - g / 2.0, 0.0), at(0.0, hy + g / 2.0), at(0.0, -hy - g / 2.0)];
                let spokes = axes.iter().filter(|q| in_fill(**q)).count();
                assert!(spokes >= 2, "{}.{} has {spokes} spokes in the fill", c.designator, p.name);
                for q in axes {
                    assert_eq!(cu.dark_at(q), in_fill(q), "{}.{} spoke at {q:?}: Gerber and fill disagree", c.designator, p.name);
                }
                // Beside the pad, off the spokes, the air gap is empty in both.
                let side = if p.shape == coppercraft_model::pcb::PadShape::Round {
                    let d = (hx + g / 2.0) * std::f64::consts::FRAC_1_SQRT_2;
                    at(d, d)
                } else {
                    let off = hy.min(hx) * 0.6;
                    assert!(off > spoke as f64 / 2.0 + 20_000.0, "{}.{} is too small to probe beside its spoke", c.designator, p.name);
                    at(hx + g / 2.0, off)
                };
                assert!(!in_fill(side) && !cu.dark_at(side), "{}.{} air gap at {side:?}", c.designator, p.name);
                assert!(cu.dark_at(at(0.0, 0.0)), "{}.{} itself", c.designator, p.name);
            }
        }
        assert!(pads >= 1, "the LED board has a GND pad on top");
    }

    /// A layer number places a pour on the plane an imported stack lists there, and the split it
    /// makes is right in the fill, the DRC and the Gerber alike (#816).
    #[test]
    fn a_pour_added_by_layer_number_splits_an_internal_plane() {
        use coppercraft_model::geom::{mm, pt};
        use coppercraft_model::pcb::{Kind, Layer, LayerStack, StackKind, StackLayer};
        let mut s = crate::session();
        s.run("pcb.board.add", json!({"name": "B"})).unwrap();
        s.run("pcb.outline.rect", json!({"board": 0, "a": [0, 0], "b": ["10mm", "10mm"]})).unwrap();
        let sl = |layer, kind| StackLayer { layer: Some(layer), name: format!("{layer:?}"), kind, thickness: 35_000, material: String::new(), dielectric_constant: None, ply: None };
        s.project.boards[0].stack = LayerStack { layers: vec![sl(Layer::Copper(0), StackKind::Signal), sl(Layer::Plane(0), StackKind::Plane), sl(Layer::Plane(1), StackKind::Plane), sl(Layer::Copper(3), StackKind::Signal)] };
        for (net, at) in [("GND", ["2mm", "5mm"]), ("VCC", ["6.5mm", "5mm"]), ("VCC", ["8.5mm", "5mm"])] {
            s.run("pcb.place.via", json!({"board": 0, "net": net, "at": at, "diameter": "0.6mm", "hole": "0.3mm"})).unwrap();
        }
        let whole = s.run("pcb.pour.add", json!({"board": 0, "net": "GND", "layer": 2, "points": [[0, 0], ["10mm", 0], ["10mm", "10mm"], [0, "10mm"]]})).unwrap();
        // As the import stores the plane itself.
        for i in s.project.boards[0].items.iter_mut() {
            if let Kind::Pour(p) = &mut i.kind {
                p.layer = Layer::Plane(1);
            }
        }
        let split = s.run("pcb.pour.add", json!({"board": 0, "net": "VCC", "layer": 2, "points": [["5mm", 0], ["10mm", 0], ["10mm", "10mm"], ["5mm", "10mm"]]})).unwrap();
        assert!(split.get("warning").is_none(), "{split}");
        s.run("pcb.pour.repour", json!({"board": 0})).unwrap();
        let drc = s.run("pcb.drc", json!({"board": 0})).unwrap();
        assert_eq!(drc["count"], 0, "{}", drc["violations"]);
        let b = &s.project.boards[0];
        let fills: Vec<_> = [&whole, &split].iter().map(|v| {
            let id = v["id"].as_u64().unwrap();
            b.items.iter().find_map(|i| match &i.kind { Kind::Pour(p) if i.id.0 == id => Some(p.fill.clone()), _ => None }).unwrap()
        }).collect();
        let files = coppercraft_gerber::render(b, &coppercraft_gerber::Options::default());
        let (name, text) = files.iter().find(|(n, _)| n.contains("In2")).unwrap_or_else(|| panic!("{:?}", files.iter().map(|f| &f.0).collect::<Vec<_>>()));
        let cu = coppercraft_gerber::read::read_text(name, text);
        for i in 0..400 {
            let q = pt(mm(0.26) + mm(0.5) * (i % 20), mm(0.26) + mm(0.5) * (i / 20));
            let on: Vec<bool> = fills.iter().map(|f| f.iter().any(|g| g.contains(q))).collect();
            assert!(on != [true, true], "both nets fill {q:?}");
            assert_eq!(cu.dark_at(q), on.contains(&true), "the Gerber and the fills disagree at {q:?}");
        }
        assert!(fills[1].iter().any(|g| g.contains(pt(mm(7.5), mm(2.0)))) && fills[0].iter().any(|g| g.contains(pt(mm(2.0), mm(2.0)))));
    }

    #[test]
    fn moving_a_turned_fill_beside_a_pour_repours_it() {
        use coppercraft_model::pcb;
        let mut s = crate::session();
        s.run("pcb.board.add", json!({"name": "B"})).unwrap();
        s.run("pcb.outline.rect", json!({"a": [0, 0], "b": ["40mm", "50mm"]})).unwrap();
        s.run("pcb.pour.add", json!({"layer": "top", "points": [["1mm", "1mm"], ["25mm", "1mm"], ["25mm", "20mm"], ["1mm", "20mm"]]})).unwrap();
        // Square to the board it stays well above the pour; turned, its lower end reaches into it.
        let fill = s.run("pcb.place.fill", json!({"board": 0, "a": ["5mm", "34.5mm"], "b": ["25mm", "35.5mm"]})).unwrap()["id"].as_u64().unwrap();
        for i in s.project.boards[0].items.iter_mut() {
            if let pcb::Kind::Fill { angle, .. } = &mut i.kind {
                *angle = 45.0;
            }
        }
        s.follow_pours = true;
        s.run("edit.move", json!({"items": [{"in": "board", "board": 0, "id": fill}], "dx": 0, "dy": "-8mm"})).unwrap();
        let filled = |s: &Session| s.project.boards[0].items.iter().find_map(|i| match &i.kind {
            pcb::Kind::Pour(p) => Some(p.fill.clone()),
            _ => None,
        }).unwrap();
        let followed = filled(&s);
        s.run("pcb.pour.repour", json!({"board": 0})).unwrap();
        assert!(followed == filled(&s), "the pour kept copper a full repour takes away");
    }
}
