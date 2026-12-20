//! A design made here, written as new Altium files and read back: the same parts, pads, nets and
//! copper come across.

use cf_engine::Session;
use cf_model::pcb::Kind;
use cf_model::sch;
use serde_json::{Value, json};
use std::collections::BTreeSet;

fn temp(name: &str) -> std::path::PathBuf {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("cf-engine-{name}-{}-{t}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Every pad of a board as (designator, pad, net name).
fn pads(p: &cf_model::Project) -> BTreeSet<(String, String, String)> {
    let b = &p.boards[0];
    let net = |n: Option<cf_model::pcb::NetId>| n.and_then(|n| b.nets.get(n.0 as usize)).map(|n| n.name.clone()).unwrap_or_default();
    b.components
        .iter()
        .flat_map(|c| c.footprint.items.iter().filter_map(move |it| match &it.kind {
            Kind::Pad(pad) => Some((c.designator.clone(), pad.name.clone(), net(it.net))),
            _ => None,
        }))
        .collect()
}

fn count(p: &cf_model::Project, f: fn(&Kind) -> bool) -> usize {
    p.boards[0].items.iter().filter(|i| f(&i.kind)).count()
}

#[test]
fn usb_led_board_goes_to_altium_and_back() {
    let script: Value = serde_json::from_str(include_str!("../../../examples/usb_led_board.json")).unwrap();
    let steps: Vec<Value> = script.as_array().unwrap().iter().filter(|s| !matches!(s["command"].as_str(), Some("project.save" | "project.add_template" | "outjob.run"))).cloned().collect();
    let mut s = Session::default();
    s.run_script(&Value::Array(steps)).unwrap();
    let dir = temp("altium-new");
    let r = s.run("export.altium", json!({"dir": dir})).unwrap();
    let files: Vec<&str> = r["files"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert_eq!(files.len(), 3, "{files:?}");
    let prj = files.iter().find(|f| f.ends_with(".PrjPcb")).unwrap();

    let mut back = Session::default();
    back.run("project.import_altium", json!({"path": dir.join(prj)})).unwrap();
    let (a, b) = (&s.project, &back.project);
    assert_eq!(b.sheets.len(), 1);
    assert_eq!(b.boards.len(), 1);
    let parts = |p: &cf_model::Project| -> BTreeSet<(String, usize, Vec<String>)> {
        p.sheets[0]
            .items
            .iter()
            .filter_map(|i| match &i.kind {
                sch::Kind::Component(c) => Some((c.designator.clone(), c.symbol.pins.len(), c.footprints.clone())),
                _ => None,
            })
            .collect()
    };
    assert_eq!(parts(b), parts(a));
    let wires = |p: &cf_model::Project| p.sheets[0].items.iter().filter(|i| matches!(i.kind, sch::Kind::Wire { .. })).count();
    assert_eq!(wires(b), wires(a));

    assert_eq!(b.boards[0].components.len(), a.boards[0].components.len());
    assert_eq!(pads(b), pads(a));
    for f in [|k: &Kind| matches!(k, Kind::Track { .. }), |k: &Kind| matches!(k, Kind::Via(_)), |k: &Kind| matches!(k, Kind::Pour(_))] {
        assert_eq!(count(b, f), count(a, f));
    }
    // Every part lands where it was, within Altium's 0.0001 mil.
    for c in &a.boards[0].components {
        let d = b.boards[0].components.iter().find(|x| x.designator == c.designator).unwrap();
        assert!((d.placement.at - c.placement.at).length() < 10.0, "{} moved", c.designator);
        assert_eq!((d.placement.rotation, d.placement.mirror), (c.placement.rotation, c.placement.mirror), "{}", c.designator);
    }
    // The board parts still link to their schematic parts (Altium's unique ids).
    let ids: BTreeSet<String> = b.sheets[0].items.iter().filter_map(|i| match &i.kind {
        sch::Kind::Component(c) => Some(c.unique_id.clone()),
        _ => None,
    }).collect();
    for c in &b.boards[0].components {
        assert!(ids.contains(c.unique_id.trim_start_matches('\\')), "{} has no schematic part", c.designator);
    }
}
