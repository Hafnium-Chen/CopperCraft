//! Free pads (pads with no component: test points, mounting holes, fiducial-style pads) go to
//! Altium and back, both written from scratch and written back over the Altium originals.

use coppercraft_engine::Session;
use coppercraft_model::pcb::{Kind, Layer, PadShape};
use serde_json::{Value, json};

fn temp(name: &str) -> std::path::PathBuf {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("coppercraft-engine-{name}-{}-{t}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A free pad as (name, x, y, size x, size y, angle, shape, layer, hole, plated, net).
type Free = (String, i64, i64, i64, i64, i64, PadShape, Layer, Option<i64>, bool, String);

fn free_pads(s: &Session) -> Vec<Free> {
    let b = &s.project.boards[0];
    let net = |n: Option<coppercraft_model::pcb::NetId>| n.and_then(|n| b.nets.get(n.0 as usize)).map(|n| n.name.clone()).unwrap_or_default();
    let mut v: Vec<Free> = b
        .items
        .iter()
        .filter_map(|it| match &it.kind {
            Kind::Pad(p) => Some((p.name.clone(), p.at.x, p.at.y, p.size.x, p.size.y, p.angle.round() as i64, p.shape, p.layer, p.hole.as_ref().map(|h| h.diameter), p.hole.as_ref().is_some_and(|h| h.plated), net(it.net))),
            _ => None,
        })
        .collect();
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}

/// Same pads, with lengths within 3 nm: Altium stores 1/10000 mil, so 3mm comes back 2999999.
fn same(a: &[Free], b: &[Free]) {
    assert_eq!(a.len(), b.len(), "{a:?}\n{b:?}");
    let near = |x: i64, y: i64| (x - y).abs() <= 3;
    for (p, q) in a.iter().zip(b) {
        let ok = p.0 == q.0 && near(p.1, q.1) && near(p.2, q.2) && near(p.3, q.3) && near(p.4, q.4) && (p.5, p.6, p.7, p.9, &p.10) == (q.5, q.6, q.7, q.9, &q.10) && p.8.is_some() == q.8.is_some() && near(p.8.unwrap_or(0), q.8.unwrap_or(0));
        assert!(ok, "{p:?} came back as {q:?}");
    }
}

fn export(s: &mut Session, name: &str) -> std::path::PathBuf {
    let dir = temp(name);
    let r = s.run("export.altium", json!({"dir": dir})).unwrap();
    let prj = r["files"].as_array().unwrap().iter().filter_map(Value::as_str).find(|f| f.ends_with(".PrjPcb")).unwrap().to_string();
    dir.join(prj)
}

fn import(prj: &std::path::Path) -> Session {
    let mut back = coppercraft_engine::session();
    back.run("project.import_altium", json!({"path": prj})).unwrap();
    back
}

#[test]
fn free_pads_go_to_altium_and_back() {
    let script: Value = serde_json::from_str(include_str!("../../../examples/usb_led_board.json")).unwrap();
    let steps: Vec<Value> = script.as_array().unwrap().iter().filter(|s| !matches!(s["command"].as_str(), Some("project.save" | "project.add_template" | "outjob.run"))).cloned().collect();
    let mut s = coppercraft_engine::session();
    s.run_script(&Value::Array(steps)).unwrap();
    // An SMD test point on the bottom on GND, a plated mounting pad on VBUS, a turned
    // rectangle with no net and a row of three numbered test points.
    s.run("pcb.place.pad", json!({"board": 0, "at": ["3mm", "3mm"], "size": ["1.2mm", "1.2mm"], "layer": "bottom", "name": "TP1", "net": "GND"})).unwrap();
    s.run("pcb.place.pad", json!({"board": 0, "at": ["15mm", "4mm"], "size": ["5mm", "5mm"], "hole": "3.2mm", "name": "MH1", "net": "VBUS"})).unwrap();
    s.run("pcb.place.pad", json!({"board": 0, "at": ["8mm", "2mm"], "size": ["2mm", "1mm"], "shape": "rect", "angle": 90, "name": "FID"})).unwrap();
    s.run("pcb.place.pad_array", json!({"board": 0, "at": ["4mm", "8mm"], "count": 3, "pitch": ["2.54mm", "0mm"], "size": ["1.7mm", "1.7mm"], "hole": "1mm", "prefix": "TP", "net": "GND"})).unwrap();
    let ours = free_pads(&s);
    // The example already has four unplated mounting holes (MH) of its own.
    let names: Vec<&str> = ours.iter().map(|p| p.0.as_str()).filter(|n| *n != "MH").collect();
    assert_eq!(names, ["FID", "MH1", "TP1", "TP2", "TP3", "TP4"], "{ours:?}");

    // Written from scratch and read back: every free pad, exactly.
    let prj = export(&mut s, "free-pads-new");
    let mut back = import(&prj);
    same(&free_pads(&back), &ours);

    // Written back over those files: one pad moved and put on another net, one new pad.
    {
        let b = &mut back.project.boards[0];
        let vbus = b.nets.iter().position(|n| n.name == "VBUS").unwrap();
        let tp1 = b.items.iter_mut().find(|it| matches!(&it.kind, Kind::Pad(p) if p.name == "TP1")).unwrap();
        tp1.net = Some(coppercraft_model::pcb::NetId(vbus as u32));
        if let Kind::Pad(p) = &mut tp1.kind {
            p.at.x += 1_000_000;
            p.net = Some(coppercraft_model::pcb::NetId(vbus as u32));
        }
    }
    back.run("pcb.place.pad", json!({"board": 0, "at": ["20mm", "3mm"], "size": ["1mm", "1mm"], "name": "TP9", "net": "GND"})).unwrap();
    let edited = free_pads(&back);
    let prj2 = export(&mut back, "free-pads-back");
    let again = import(&prj2);
    same(&free_pads(&again), &edited);
    let tp1 = edited.iter().find(|p| p.0 == "TP1").unwrap();
    assert!((tp1.1 - 4_000_000).abs() <= 3 && tp1.10 == "VBUS", "{tp1:?}");
    assert!(edited.iter().any(|p| p.0 == "TP9" && p.10 == "GND"));
}
