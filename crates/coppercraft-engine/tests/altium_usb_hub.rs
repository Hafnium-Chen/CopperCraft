//! examples/usb-hub written as a new Altium project (PrjPcb, SchDoc, PcbDoc) and read back: the
//! diff pairs and their class, the impedance profile and the rules that follow it, the 4-layer
//! stack, the nets and the routing, and the schematic's blanket all come across.

use coppercraft_engine::Session;
use coppercraft_model::pcb::{Kind, Layer, StackKind};
use coppercraft_model::sch;
use serde_json::{Value, json};
use std::collections::BTreeSet;

#[test]
fn usb_hub_goes_to_altium_and_back() {
    let script: Value = serde_json::from_str(include_str!("../../../examples/usb-hub/design.json")).unwrap();
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let root = std::env::temp_dir().join(format!("coppercraft-engine-altium-hub-{}-{t}", std::process::id()));
    let dir = root.join("altium");
    std::fs::create_dir_all(&dir).unwrap();
    // The script saves (its part goes in the project library); the outjob is left out.
    let mut steps: Vec<Value> = script.as_array().unwrap().iter().filter(|s| !matches!(s["command"].as_str(), Some("project.add_template" | "outjob.run"))).cloned().collect();
    for c in steps.iter_mut().filter(|c| c["command"] == "project.save") {
        c["params"]["path"] = json!(root.join("usb-hub.ccprj"));
    }
    let mut s = coppercraft_engine::session();
    s.run_script(&Value::Array(steps)).unwrap();

    let r = s.run("export.altium", json!({"dir": dir})).unwrap();
    let files: Vec<&str> = r["files"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert_eq!(files.len(), 3, "{files:?}");
    let warnings: Vec<&str> = r["warnings"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    eprintln!("export warnings: {}", warnings.len());
    let prj = files.iter().find(|f| f.ends_with(".PrjPcb")).unwrap();
    let mut back = coppercraft_engine::session();
    let imported = back.run("project.import_altium", json!({"path": dir.join(prj)})).unwrap();
    // Its own part is not in the library after the import: the result says so, and the command it
    // names brings the part in under the id the schematic uses.
    let said = imported["warnings"].as_array().unwrap().iter().filter_map(Value::as_str).find(|w| w.contains("library.import.altium")).expect("no library warning").to_string();
    assert!(said.contains("USB2514B"), "{said}");
    assert!(back.library.get("USB2514B").is_none());
    // Every board part says which schematic part it is.
    let keys = coppercraft_connect::channels::part_keys(&coppercraft_connect::channels::parts(&back.project));
    assert!(back.project.boards[0].components.iter().all(|c| keys.get(&c.designator) == Some(&c.part)));
    back.run("project.save", json!({"path": root.join("back/back.ccprj")})).unwrap();
    back.run("library.import.altium", json!({"files": dir.join(prj)})).unwrap();
    assert!(back.library.get("USB2514B").is_some());
    let (a, b) = (&s.project.boards[0].clone(), &back.project.boards[0].clone());

    // Diff pairs and the class the blanket made.
    let pairs = |b: &coppercraft_model::pcb::Board| b.pairs.iter().map(|p| (p.name.clone(), p.positive.clone(), p.negative.clone())).collect::<BTreeSet<_>>();
    assert_eq!(a.pairs.len(), 5);
    assert_eq!(pairs(b), pairs(a));
    let class = |b: &coppercraft_model::pcb::Board| b.classes.iter().find(|c| c.name == "USB90").cloned();
    assert!(class(a).is_some());
    assert_eq!(class(b), class(a));

    // The impedance profile, and the rules scoped to the class that follow it.
    let prof = |b: &coppercraft_model::pcb::Board| b.impedance.iter().map(|p| (p.name.clone(), p.target, p.differential)).collect::<Vec<_>>();
    assert_eq!(prof(a), [("90R diff".to_string(), 90.0, true)]);
    assert_eq!(prof(b), prof(a));
    let scoped = |b: &coppercraft_model::pcb::Board| {
        b.rules.iter().filter(|r| r.scope1().contains("USB90")).map(|r| (r.kind().name().to_string(), r.name().to_string(), r.get("IMPEDANCEPROFILE").unwrap_or("").to_string())).collect::<BTreeSet<_>>()
    };
    let want = scoped(a);
    assert!(want.iter().any(|r| r.0 == "Width") && want.iter().any(|r| r.0 == "DiffPairsRouting"), "{} scoped rules", want.len());
    assert_eq!(scoped(b), want);
    // Every rule of ours comes back, the skew rules included.
    let names = |b: &coppercraft_model::pcb::Board| b.rules.iter().map(|r| r.name().to_string()).collect::<BTreeSet<_>>();
    assert!(names(a).is_subset(&names(b)), "{} of {} rules back", names(a).intersection(&names(b)).count(), names(a).len());

    // The 4-layer stack, and every dielectric's thickness and Dk. The planes come back
    // as Altium's internal planes, each in its place.
    let copper = |b: &coppercraft_model::pcb::Board| b.stack.layers.iter().filter(|l| matches!(l.kind, StackKind::Signal | StackKind::Plane)).map(|l| (l.name.clone(), l.kind)).collect::<Vec<_>>();
    assert_eq!(copper(a).iter().map(|l| l.1).collect::<Vec<_>>(), [StackKind::Signal, StackKind::Plane, StackKind::Plane, StackKind::Signal]);
    assert_eq!(copper(b), copper(a));
    // Every pour is still on its layer and net.
    let pours = |b: &coppercraft_model::pcb::Board| {
        b.items.iter().filter_map(|i| match &i.kind {
            Kind::Pour(p) => Some(format!("{} {}", b.stack.layers.iter().find(|l| l.layer == Some(p.layer)).map_or("", |l| l.name.as_str()), p.net.and_then(|n| b.nets.get(n.0 as usize)).map_or("", |n| n.name.as_str()))),
            _ => None,
        }).collect::<BTreeSet<_>>()
    };
    assert!(pours(a).iter().any(|p| p == "PWR +3V3"), "{:?}", pours(a));
    assert_eq!(pours(b), pours(a));
    assert!(warnings.iter().filter(|w| w.contains("plane")).all(|w| w.contains("PlaneConnect_Vias")), "{warnings:?}");
    let diel = |b: &coppercraft_model::pcb::Board| b.stack.layers.iter().filter(|l| l.kind == StackKind::Dielectric).map(|l| (l.thickness, l.dielectric_constant)).collect::<Vec<_>>();
    let (da, db) = (diel(a), diel(b));
    assert_eq!(da.len(), 3);
    assert_eq!(db.len(), da.len());
    for (x, y) in da.iter().zip(&db) {
        assert!((x.0 - y.0).abs() <= 3 && x.1 == y.1, "a dielectric changed");
    }

    // Nets, tracks and vias.
    let nets = |b: &coppercraft_model::pcb::Board| b.nets.iter().map(|n| n.name.clone()).filter(|n| !n.is_empty()).collect::<BTreeSet<_>>();
    assert_eq!(nets(b).len(), nets(a).len());
    assert_eq!(nets(b), nets(a));
    let count = |b: &coppercraft_model::pcb::Board, f: fn(&Kind) -> bool| b.items.iter().filter(|i| f(&i.kind)).count();
    for (what, f) in [("tracks", (|k: &Kind| matches!(k, Kind::Track { .. })) as fn(&Kind) -> bool), ("arcs", |k: &Kind| matches!(k, Kind::Arc { .. })), ("vias", |k: &Kind| matches!(k, Kind::Via(_)))] {
        assert_eq!(count(b, f), count(a, f), "{what}");
    }
    assert!(count(a, |k| matches!(k, Kind::Track { .. })) > 0 && count(a, |k| matches!(k, Kind::Via(_))) > 0);

    // Every part keeps its filled silk pin 1 mark.
    let marks = |b: &coppercraft_model::pcb::Board| b.components.iter().map(|c| (c.designator.clone(), c.footprint.items.iter().filter(|i| matches!(&i.kind, Kind::Region { layer, .. } if matches!(layer, Layer::TopOverlay | Layer::BottomOverlay))).count())).collect::<BTreeSet<_>>();
    assert!(marks(a).iter().any(|m| m.1 > 0));
    assert_eq!(marks(b), marks(a));

    // Every part on the board keeps its parameters (they come in from the schematic).
    let params = |b: &coppercraft_model::pcb::Board| {
        b.components.iter().flat_map(|c| c.params.iter().filter(|p| !p.name.starts_with('_')).map(|p| (c.designator.clone(), p.name.clone(), p.value.clone()))).collect::<BTreeSet<_>>()
    };
    let (had, got) = (params(a), params(b));
    let lost = had.difference(&got).collect::<Vec<_>>();
    assert!(!had.is_empty() && lost.is_empty(), "{} of {} lost: {:?}", lost.len(), had.len(), lost.first());
    // And writing the untouched import back does not take them for edits.
    let again = back.run("export.altium", json!({"dir": root.join("again"), "source": dir.join(prj)})).unwrap();
    assert!(!again["warnings"].to_string().contains("parameters of"), "{}", again["warnings"]);

    // Poured again, it passes the design rules as the original does.
    let errors = |s: &mut Session| {
        let r = s.run("pcb.drc", json!({"board": 0})).unwrap();
        // Silk text comes back in Altium's stroke font, whose glyphs differ from ours, so the
        // silk clearances may differ: everything electrical and mechanical must not.
        r["violations"].as_array().unwrap().iter().filter(|v| v["severity"] == "error" && !v["message"].as_str().is_some_and(|m| m.starts_with("SilkToSolderMaskClearance") || (m.starts_with("SilkToSilkClearance") && m.matches(" Text ").count() == 2))).map(|v| v["message"].to_string()).collect::<Vec<_>>()
    };
    assert_eq!(errors(&mut s), Vec::<String>::new());
    back.run("pcb.pour.repour", json!({})).unwrap();
    assert_eq!(errors(&mut back), Vec::<String>::new());

    // The blanket on the schematic, with its parameters.
    let blankets = |p: &coppercraft_model::Project| {
        p.sheets.iter().flat_map(|s| &s.items).filter_map(|i| match &i.kind {
            sch::Kind::Blanket(b) => Some((b.name.clone(), b.params.iter().map(|p| (p.name.clone(), p.value.clone())).collect::<Vec<_>>(), b.points.len())),
            _ => None,
        }).collect::<Vec<_>>()
    };
    assert_eq!(blankets(&s.project).len(), 1);
    assert_eq!(blankets(&back.project), blankets(&s.project));
    assert!(warnings.iter().all(|w| !w.contains("blanket") && !w.contains("parameter set")), "{} warnings", warnings.len());
    std::fs::remove_dir_all(&root).ok();
}
