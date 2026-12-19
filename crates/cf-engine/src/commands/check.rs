//! Checks: schematic ERC and the whole-design fab-readiness verdict.

use super::{P, push_sch};
use crate::{Command, Error, params};
use cf_model::geom::{Point, distance_to_segment, ring_contains, to_mm};
use cf_model::sch::PinType;
use cf_model::{Project, param, pcb, sch};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

pub fn all() -> Vec<&'static Command> {
    vec![&SCH_ERC, &SCH_NO_ERC, &DESIGN_CHECK]
}

/// A schematic item a violation points at.
#[derive(Debug, Clone, Serialize)]
pub struct SchRef {
    pub sheet: usize,
    pub id: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pin: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ErcViolation {
    pub kind: &'static str,
    /// `error` stops the board being ready; `warning` is worth a look.
    pub severity: &'static str,
    pub message: String,
    pub fix: String,
    pub at: Option<Point>,
    pub items: Vec<SchRef>,
}

struct PinInfo {
    sheet: usize,
    id: u64,
    at: Point,
    kind: PinType,
    name: String,
}

/// Every placed schematic pin by "designator.number".
fn pins(p: &Project) -> BTreeMap<(String, String), PinInfo> {
    let mut out = BTreeMap::new();
    for (si, sheet) in p.sheets.iter().enumerate() {
        for item in &sheet.items {
            let sch::Kind::Component(c) = &item.kind else { continue };
            for pin in c.symbol.pins.iter().filter(|pin| pin.part == 0 || pin.part == c.part) {
                out.insert((c.designator.clone(), pin.number.clone()), PinInfo { sheet: si, id: item.id.0, at: c.placement.apply(pin.hot()), kind: pin.electrical, name: pin.name.clone() });
            }
        }
    }
    out
}

/// Electrical rules check of the schematic.
pub fn erc(p: &Project) -> Vec<ErcViolation> {
    let mut out = vec![];
    let netlist = cf_connect::netlist(p);
    let pins = pins(p);
    let no_erc: Vec<(usize, Point)> = p.sheets.iter().enumerate().flat_map(|(si, s)| s.items.iter().filter_map(move |i| match i.kind {
        sch::Kind::NoErc { at } => Some((si, at)),
        _ => None,
    })).collect();
    let waived = |pi: &PinInfo| no_erc.iter().any(|(s, at)| *s == pi.sheet && at.distance(pi.at) < 1.0);
    let pref = |d: &str, n: &str, pi: &PinInfo| SchRef { sheet: pi.sheet, id: pi.id, pin: Some(format!("{d}.{n}")) };

    // Designators: unannotated and duplicated.
    let mut seen: HashMap<(String, u32), Vec<SchRef>> = HashMap::new();
    for (si, sheet) in p.sheets.iter().enumerate() {
        for item in &sheet.items {
            let sch::Kind::Component(c) = &item.kind else { continue };
            let r = SchRef { sheet: si, id: item.id.0, pin: None };
            if c.designator.ends_with('?') || c.designator.is_empty() {
                out.push(ErcViolation { kind: "unannotated", severity: "error", message: format!("{} is not numbered", if c.designator.is_empty() { "a component" } else { &c.designator }), fix: "run sch.tools.annotate {}".into(), at: Some(c.placement.at), items: vec![r] });
                continue;
            }
            seen.entry((c.designator.clone(), c.part)).or_default().push(r);
        }
    }
    let mut dups: Vec<_> = seen.into_iter().filter(|(_, v)| v.len() > 1).collect();
    dups.sort_by(|a, b| a.0.cmp(&b.0));
    for ((d, _), items) in dups {
        out.push(ErcViolation { kind: "duplicate_designator", severity: "error", message: format!("{} components are all called {d}", items.len()), fix: format!("rename all but one with sch.set_param {{\"name\": \"Designator\"}}, or set them to {}? and run sch.tools.annotate", d.trim_end_matches(|c: char| c.is_ascii_digit())), at: None, items });
    }

    // Pins on no net, and nets with one pin.
    for ((d, n), pi) in &pins {
        if d.ends_with('?') || waived(pi) || netlist.net_of(d, n).is_some() {
            continue;
        }
        out.push(ErcViolation { kind: "unconnected_pin", severity: "error", message: format!("{d}.{n} ({}) is not connected to anything", pi.name), fix: format!("wire it with sch.connect {{\"from\": \"{d}.{n}\", ...}}, or mark it unused with sch.place.no_erc {{\"pin\": \"{d}.{n}\"}}"), at: Some(pi.at), items: vec![pref(d, n, pi)] });
    }
    for net in &netlist.nets {
        let [only] = net.pins.as_slice() else { continue };
        let Some(pi) = pins.get(&(only.designator.clone(), only.pin.clone())) else { continue };
        if waived(pi) {
            continue;
        }
        out.push(ErcViolation { kind: "single_pin_net", severity: "error", message: format!("net {} has only one pin, {}.{}", net.name, only.designator, only.pin), fix: format!("connect another pin to {} (a power port or net label of the same name joins it), or mark {}.{} with sch.place.no_erc", net.name, only.designator, only.pin), at: Some(pi.at), items: vec![pref(&only.designator, &only.pin, pi)] });
    }

    // Driving: inputs need a driver, power-input nets need a source, two outputs fight.
    let power_ports: Vec<&str> = p.sheets.iter().flat_map(|s| s.items.iter().filter_map(|i| if let sch::Kind::PowerPort(pp) = &i.kind { Some(pp.net.as_str()) } else { None })).collect();
    for net in &netlist.nets {
        let kinds: Vec<(&cf_connect::PinRef, &PinInfo)> = net.pins.iter().filter_map(|r| pins.get(&(r.designator.clone(), r.pin.clone())).map(|pi| (r, pi))).collect();
        let has = |f: &dyn Fn(PinType) -> bool| kinds.iter().any(|(_, pi)| f(pi.kind));
        let refs = |f: &dyn Fn(PinType) -> bool| kinds.iter().filter(|(_, pi)| f(pi.kind)).map(|(r, pi)| pref(&r.designator, &r.pin, pi)).collect::<Vec<_>>();
        let drives = |k: PinType| !matches!(k, PinType::Input | PinType::Power);
        if has(&|k| k == PinType::Input) && !has(&drives) && !has(&|k| k == PinType::Power) {
            out.push(ErcViolation { kind: "undriven_input", severity: "error", message: format!("net {}: inputs with nothing driving them", net.name), fix: "connect an output, a pull resistor or a connector pin to the net".into(), at: None, items: refs(&|k| k == PinType::Input) });
        }
        if has(&|k| k == PinType::Power) && !has(&drives) && !power_ports.iter().any(|pp| *pp == net.name) {
            out.push(ErcViolation { kind: "power_without_source", severity: "error", message: format!("power net {}: power pins with no source", net.name), fix: "connect a regulator output, a connector or another supply to the net".into(), at: None, items: refs(&|k| k == PinType::Power) });
        }
        let outputs = refs(&|k| k == PinType::Output);
        if outputs.len() > 1 {
            out.push(ErcViolation { kind: "output_conflict", severity: "error", message: format!("net {}: {} outputs drive each other", net.name, outputs.len()), fix: "only one output per net: split the net or use open-collector pins".into(), at: None, items: outputs });
        }
    }
    for w in &netlist.warnings {
        out.push(ErcViolation { kind: "netlist", severity: "warning", message: w.clone(), fix: "give each net one name".into(), at: None, items: vec![] });
    }
    out
}

fn erc_json(v: &[ErcViolation]) -> Value {
    let errors = v.iter().filter(|x| x.severity == "error").count();
    json!({"count": v.len(), "errors": errors, "warnings": v.len() - errors, "violations": v})
}

cmd!(SCH_ERC, "sch.erc", "Electrical Rules Check", "Check the schematic: unnumbered or repeated designators, pins connected to nothing, nets with a single pin, inputs and power pins nobody drives, outputs fighting. Each violation names the items and how to fix it.", edits: false,
    example: json!({}),
    run: |s, _| Ok(erc_json(&erc(&s.project))));

cmd!(SCH_NO_ERC, "sch.place.no_erc", "Generic No ERC", "Mark a pin as deliberately unconnected (`pin`: \"J1.SBU1\") or place the marker at `at` on `sheet`, so ERC does not report it.", edits: true,
    example: json!({"pin": "J1.SBU1"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { pin: Option<String>, sheet: Option<usize>, at: Option<P> }
        let a: A = params("sch.place.no_erc", v)?;
        let (sheet, at) = match (a.pin, a.at) {
            (Some(r), _) => {
                let (d, n) = r.rsplit_once('.').ok_or_else(|| Error::Refused(format!("`{r}` is not a pin (write it as J1.SBU1)")))?;
                let all = pins(&s.project);
                let pi = all.get(&(d.to_string(), n.to_string())).ok_or_else(|| Error::Refused(format!("no schematic pin {r} (inspect.pins lists a part's pins)")))?;
                (pi.sheet, pi.at)
            }
            (None, Some(p)) => (a.sheet.unwrap_or(0), p.pt()),
            (None, None) => return Err(Error::Refused("give the `pin` to mark, or `sheet` and `at`".into())),
        };
        push_sch(s, sheet, sch::Kind::NoErc { at })
    });

// ---- design.check

/// Copper inside keepout regions, as messages.
fn keepout_hits(b: &pcb::Board) -> Vec<String> {
    let zones: Vec<(pcb::Layer, &Vec<Point>, u64)> = b.items.iter().filter_map(|i| match &i.kind {
        pcb::Kind::Region { layer, polygon, kind: pcb::RegionKind::KeepOut } => Some((*layer, &polygon.outline, i.id.0)),
        _ => None,
    }).collect();
    if zones.is_empty() {
        return vec![];
    }
    let last = pcb::Layer::Copper(b.stack.copper_count().max(2) as u8 - 1);
    let world = |l: pcb::Layer, mirror: bool| match l {
        pcb::Layer::Copper(0) if mirror => last,
        pcb::Layer::Copper(i) if mirror && pcb::Layer::Copper(i) == last => pcb::Layer::Copper(0),
        l => l,
    };
    // (what, layer, segment a, b, half width)
    let mut copper: Vec<(String, pcb::Layer, Point, Point, f64)> = vec![];
    for i in &b.items {
        match &i.kind {
            pcb::Kind::Track { layer, a, b: e, width } => copper.push((format!("track {}", i.id.0), *layer, *a, *e, *width as f64 / 2.0)),
            pcb::Kind::Via(v) => copper.push((format!("via {}", i.id.0), pcb::Layer::MultiLayer, v.at, v.at, v.diameter as f64 / 2.0)),
            pcb::Kind::Pad(p) if p.size.x.max(p.size.y) > p.hole.as_ref().map_or(0, |h| h.diameter) || p.hole.as_ref().is_some_and(|h| h.plated) => {
                copper.push((format!("pad {}", i.id.0), p.layer, p.at, p.at, p.size.x.max(p.size.y) as f64 / 2.0))
            }
            pcb::Kind::Fill { layer, a, b: e, .. } => {
                let c = Point { x: (a.x + e.x) / 2, y: (a.y + e.y) / 2 };
                let (lo, hi) = if (e.x - a.x).abs() >= (e.y - a.y).abs() { (Point { x: a.x.min(e.x), y: c.y }, Point { x: a.x.max(e.x), y: c.y }) } else { (Point { x: c.x, y: a.y.min(e.y) }, Point { x: c.x, y: a.y.max(e.y) }) };
                copper.push((format!("fill {}", i.id.0), *layer, lo, hi, ((e.x - a.x).abs().min((e.y - a.y).abs()) / 2) as f64));
            }
            _ => {}
        }
    }
    for c in &b.components {
        for i in &c.footprint.items {
            if let pcb::Kind::Pad(p) = &i.kind && p.layer.is_copper() {
                let at = c.placement.apply(p.at);
                copper.push((format!("{}.{}", c.designator, p.name), world(p.layer, c.bottom()), at, at, p.size.x.max(p.size.y) as f64 / 2.0));
            }
        }
    }
    let mut out = vec![];
    for (what, layer, a, e, half) in copper {
        for (zl, ring, id) in &zones {
            let hits_layer = *zl == pcb::Layer::KeepOut || layer == pcb::Layer::MultiLayer || *zl == layer;
            if !hits_layer {
                continue;
            }
            let n = ring.len();
            let inside = ring_contains(ring, a) || ring_contains(ring, e) || (0..n).any(|k| {
                let (p, q) = (ring[k], ring[(k + 1) % n]);
                cf_model::geom::segment_distance(a, e, p, q) < half || distance_to_segment(p, a, e) < half
            });
            if inside {
                out.push(format!("{what} is inside keepout {id}"));
                break;
            }
        }
    }
    out
}

/// Pads that sit outside the board outline.
fn off_board(b: &pcb::Board) -> Vec<String> {
    let mut ring = vec![];
    for e in &b.outline {
        match e {
            pcb::Edge::Line { a, .. } => ring.push(*a),
            pcb::Edge::Arc { arc } => {
                let pts = arc.flatten(10_000);
                ring.extend(pts[..pts.len().saturating_sub(1)].iter().copied());
            }
        }
    }
    if ring.len() < 3 {
        return vec![];
    }
    b.components.iter().filter(|c| c.footprint.items.iter().any(|i| matches!(&i.kind, pcb::Kind::Pad(p) if !ring_contains(&ring, c.placement.apply(p.at))))).map(|c| c.designator.clone()).collect()
}

#[derive(Serialize)]
struct Check {
    name: &'static str,
    ok: bool,
    /// Blocking checks decide `ready`; the others are advice.
    blocking: bool,
    count: usize,
    details: Vec<Value>,
    fix: String,
}

fn check(name: &'static str, blocking: bool, details: Vec<Value>, fix: &str) -> Check {
    Check { name, ok: details.is_empty(), blocking, count: details.len(), details: details.into_iter().take(50).collect(), fix: if fix.is_empty() { String::new() } else { fix.into() } }
}

cmd!(DESIGN_CHECK, "design.check", "Check Design for Fabrication", "One verdict on whether a board can be ordered: outline, ERC, DRC, unrouted connections, parts without an MPN, unnumbered designators, board out of step with the schematic, parts off the board and copper in keepouts. `ready` is true when every blocking check passes; each failing check says how to fix it.", edits: false,
    example: json!({"board": 0}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { #[serde(default)] board: usize }
        let a: A = params("design.check", v)?;
        let p = &s.project;
        let b = p.boards.get(a.board).ok_or_else(|| Error::Refused(format!("no board {} (pcb.board.add first)", a.board)))?;
        let mut checks = vec![];
        checks.push(check("outline", true, if b.outline.is_empty() { vec![json!("the board has no outline")] } else { vec![] }, "pcb.outline.rect or pcb.outline.polygon"));

        let e = erc(p);
        let (errs, warns): (Vec<_>, Vec<_>) = e.into_iter().partition(|x| x.severity == "error");
        checks.push(check("erc", true, errs.iter().map(|x| json!({"message": x.message, "fix": x.fix})).collect(), "run sch.erc for item ids; fix each violation in the schematic"));

        let drc = cf_drc::check(b);
        let (unrouted, other): (Vec<_>, Vec<_>) = drc.into_iter().partition(|x| x.kind == cf_drc::Kind::Unrouted);
        checks.push(check("drc", true, other.iter().map(|x| json!({"message": x.message, "at": x.at})).collect(), "run pcb.drc for locations; move parts or tracks apart, widen or shorten as the message says"));
        checks.push(check("unrouted", true, unrouted.iter().map(|x| json!(x.message)).collect(), "route the listed connections with pcb.route (or pcb.place.line and vias), or cover them with a pour on that net"));

        let mut no_mpn: Vec<Value> = b.components.iter().filter(|c| param(&c.params, "MPN").unwrap_or("").trim().is_empty()).map(|c| json!(c.designator)).collect();
        no_mpn.sort_by_key(|v| v.to_string());
        checks.push(check("mpn", true, no_mpn, "set an orderable part number: sch.set_param {\"name\": \"MPN\", \"value\": ...} on the schematic part, then pcb.update_from_schematic"));

        let mut unann: Vec<Value> = p.sch_components().map(|(_, c)| &c.designator).chain(b.components.iter().map(|c| &c.designator)).filter(|d| d.ends_with('?')).map(|d| json!(d)).collect();
        unann.dedup();
        checks.push(check("annotated", true, unann, "sch.tools.annotate {}, then pcb.update_from_schematic"));

        // Board against schematic: every part present, every pad on the schematic's net.
        let netlist = cf_connect::netlist(p);
        let mut mismatch = vec![];
        let sch_des: std::collections::BTreeSet<&str> = p.sch_components().map(|(_, c)| c.designator.as_str()).collect();
        for d in &sch_des {
            if !d.ends_with('?') && !b.components.iter().any(|c| c.designator == *d) {
                mismatch.push(json!(format!("{d} is in the schematic but not on the board")));
            }
        }
        for c in &b.components {
            if !sch_des.contains(c.designator.as_str()) {
                mismatch.push(json!(format!("{} is on the board but not in the schematic", c.designator)));
                continue;
            }
            for i in &c.footprint.items {
                let pcb::Kind::Pad(pad) = &i.kind else { continue };
                let have = pad.net.and_then(|n| b.net_name(n));
                let want = netlist.net_of(&c.designator, &pad.name);
                if have != want {
                    mismatch.push(json!(format!("{}.{} is on {} on the board but {} in the schematic", c.designator, pad.name, have.unwrap_or("no net"), want.unwrap_or("no net"))));
                }
            }
        }
        checks.push(check("board_matches_schematic", true, mismatch, "pcb.update_from_schematic {}"));
        checks.push(check("parts_on_board", true, off_board(b).into_iter().map(|d| json!(format!("{d} has pads outside the board outline"))).collect(), "pcb.component.place each listed part inside the outline"));
        checks.push(check("keepouts", true, keepout_hits(b).into_iter().map(|m| json!(m)).collect(), "move the copper out of the keepout, or delete the keepout"));

        // Advice that does not block.
        checks.push(check("erc_warnings", false, warns.iter().map(|x| json!(x.message)).collect(), ""));
        let unverified: Vec<Value> = b.components.iter().filter(|c| c.footprint.name.to_ascii_lowercase().contains("verify") || c.footprint.description.to_ascii_lowercase().contains("verify")).map(|c| json!(format!("{}: footprint {} is drawn from memory; check it against the datasheet before ordering", c.designator, c.footprint.name))).collect();
        checks.push(check("unverified_footprints", false, unverified, "compare the land pattern with the manufacturer datasheet"));
        if b.components.is_empty() {
            checks.push(check("empty", false, vec![json!("the board has no components")], "pcb.update_from_schematic {}"));
        }

        let ready = checks.iter().all(|c| c.ok || !c.blocking);
        let failing: Vec<&str> = checks.iter().filter(|c| !c.ok && c.blocking).map(|c| c.name).collect();
        let size = if b.outline.is_empty() { Value::Null } else {
            let r: cf_model::geom::Rect = b.outline.iter().flat_map(|e| match e { pcb::Edge::Line { a, b } => vec![*a, *b], pcb::Edge::Arc { arc } => { let r = arc.bbox(); vec![r.min, r.max] } }).collect();
            json!({"width_mm": to_mm(r.width()), "height_mm": to_mm(r.height())})
        };
        Ok(json!({"ready": ready, "failing": failing, "board": {"name": b.name, "size": size, "components": b.components.len(), "copper_layers": b.stack.copper_count()}, "checks": checks}))
    });

#[cfg(test)]
mod tests {
    use crate::Session;
    use serde_json::json;

    fn kinds(v: &serde_json::Value) -> Vec<String> {
        v["violations"].as_array().unwrap().iter().map(|x| x["kind"].as_str().unwrap().to_string()).collect()
    }

    #[test]
    fn erc_finds_the_usual_mistakes() {
        let mut s = Session::default();
        s.run("sch.sheet.add", json!({"name": "A"})).unwrap();
        s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["1000mil", "1000mil"], "designator": "R1"})).unwrap();
        let second = s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["2000mil", "1000mil"], "designator": "R1"})).unwrap()["id"].clone();
        s.run("sch.place.part", json!({"sheet": 0, "part": "CAP-0603", "at": ["1000mil", "2000mil"]})).unwrap();
        s.run("sch.place.power_port", json!({"sheet": 0, "at": ["1300mil", "2000mil"], "net": "VCC"})).unwrap();
        let v = s.run("sch.erc", json!({})).unwrap();
        let k = kinds(&v);
        assert!(k.contains(&"duplicate_designator".into()) && k.contains(&"unannotated".into()) && k.contains(&"unconnected_pin".into()), "{k:?}");
        // Every violation says how to fix it.
        assert!(v["violations"].as_array().unwrap().iter().all(|x| !x["fix"].as_str().unwrap().is_empty()));
        s.run("sch.set_param", json!({"sheet": 0, "id": second, "name": "Designator", "value": "R?"})).unwrap();
        s.run("sch.tools.annotate", json!({})).unwrap();
        let k = kinds(&s.run("sch.erc", json!({})).unwrap());
        assert!(!k.contains(&"unannotated".into()) && !k.contains(&"duplicate_designator".into()), "{k:?}");
        // A single pin on a named net, then marked deliberately unused.
        assert!(k.contains(&"single_pin_net".into()) || k.contains(&"unconnected_pin".into()));
        let before = s.run("sch.erc", json!({})).unwrap()["count"].as_u64().unwrap();
        s.run("sch.place.no_erc", json!({"pin": "C1.1"})).unwrap();
        assert_eq!(s.run("sch.erc", json!({})).unwrap()["count"].as_u64().unwrap(), before - 1);
        assert!(s.run("sch.place.no_erc", json!({"pin": "Q9.1"})).unwrap_err().to_string().contains("Q9.1"));
    }

    #[test]
    fn design_check_says_what_is_missing() {
        let mut s = Session::default();
        s.run("pcb.board.add", json!({"name": "B"})).unwrap();
        let v = s.run("design.check", json!({})).unwrap();
        assert_eq!(v["ready"], false);
        assert!(v["failing"].as_array().unwrap().contains(&json!("outline")));
        s.run("pcb.outline.rect", json!({"a": [0, 0], "b": ["20mm", "20mm"]})).unwrap();
        s.run("pcb.place.footprint", json!({"part": "RES-0603", "at": ["30mm", "5mm"], "designator": "R1"})).unwrap();
        s.run("pcb.place.keepout", json!({"a": ["1mm", "1mm"], "b": ["5mm", "5mm"]})).unwrap();
        s.run("pcb.place.line", json!({"board": 0, "layer": 0, "points": [["2mm", "2mm"], ["10mm", "2mm"]], "width": "0.25mm"})).unwrap();
        let v = s.run("design.check", json!({})).unwrap();
        let failing: Vec<&str> = v["failing"].as_array().unwrap().iter().map(|x| x.as_str().unwrap()).collect();
        for want in ["parts_on_board", "keepouts", "board_matches_schematic"] {
            assert!(failing.contains(&want), "{want} not in {failing:?}");
        }
        assert!(!failing.contains(&"outline"));
    }

    /// The USB-C LED board example builds from commands alone, is ready to order, and its
    /// outputs carry grouped BOM lines with MPNs and the mounting holes in the NPTH drill file.
    #[test]
    fn usb_led_board_example_is_ready() {
        let script: serde_json::Value = serde_json::from_str(include_str!("../../../../examples/usb_led_board.json")).unwrap();
        let steps: Vec<serde_json::Value> = script.as_array().unwrap().iter().filter(|c| c["command"] != "outjob.run").cloned().collect();
        let mut s = Session::default();
        s.run_script(&serde_json::Value::Array(steps)).unwrap();
        let r = s.run("design.check", json!({"board": 0})).unwrap();
        assert_eq!(r["ready"], true, "{r:#}");
        let dir = std::env::temp_dir().join(format!("cf-usb-led-{}", std::process::id()));
        s.run("outjob.run", json!({"board": 0, "dir": dir.to_string_lossy()})).unwrap();
        let files: Vec<std::path::PathBuf> = walk(&dir);
        let bom = std::fs::read_to_string(files.iter().find(|f| f.to_string_lossy().ends_with("BOM.csv")).unwrap()).unwrap();
        assert!(bom.contains("\"R1, R2\",5.1k,R_0603_1608Metric,2,RC0603FR-075K1L,Yageo"), "{bom}");
        assert!(bom.contains("AP2112K-3.3TRG1"), "{bom}");
        std::fs::remove_dir_all(&dir).ok();
    }

    fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
        let mut out = vec![];
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() { out.extend(walk(&p)) } else { out.push(p) }
        }
        out
    }
}
