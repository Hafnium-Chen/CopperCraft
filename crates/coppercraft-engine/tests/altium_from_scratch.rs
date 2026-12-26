//! A design made here, written as new Altium files and read back: the same parts, pads, nets and
//! copper come across.

use coppercraft_model::pcb::Kind;
use coppercraft_model::sch;
use serde_json::{Value, json};
use std::collections::BTreeSet;

fn temp(name: &str) -> std::path::PathBuf {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("coppercraft-engine-{name}-{}-{t}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Every pad of a board as (designator, pad, net name).
fn pads(p: &coppercraft_model::Project) -> BTreeSet<(String, String, String)> {
    let b = &p.boards[0];
    let net = |n: Option<coppercraft_model::pcb::NetId>| n.and_then(|n| b.nets.get(n.0 as usize)).map(|n| n.name.clone()).unwrap_or_default();
    b.components
        .iter()
        .flat_map(|c| c.footprint.items.iter().filter_map(move |it| match &it.kind {
            Kind::Pad(pad) => Some((c.designator.clone(), pad.name.clone(), net(it.net))),
            _ => None,
        }))
        .collect()
}

fn count(p: &coppercraft_model::Project, f: fn(&Kind) -> bool) -> usize {
    p.boards[0].items.iter().filter(|i| f(&i.kind)).count()
}

#[test]
fn usb_led_board_goes_to_altium_and_back() {
    let script: Value = serde_json::from_str(include_str!("../../../examples/usb_led_board.json")).unwrap();
    let steps: Vec<Value> = script.as_array().unwrap().iter().filter(|s| !matches!(s["command"].as_str(), Some("project.save" | "project.add_template" | "outjob.run"))).cloned().collect();
    let mut s = coppercraft_engine::session();
    s.run_script(&Value::Array(steps)).unwrap();
    s.run("pcb.class.set", json!({"board": 0, "name": "Power", "nets": ["GND", "VBUS"]})).unwrap();
    // A differential pair on two of the board's nets.
    {
        let b = &mut s.project.boards[0];
        let names: Vec<String> = b.nets.iter().map(|n| n.name.clone()).filter(|n| !n.is_empty() && n != "GND").take(2).collect();
        assert_eq!(names.len(), 2);
        b.pairs = vec![coppercraft_model::pcb::DiffPair { name: "USB".into(), positive: names[0].clone(), negative: names[1].clone() }];
    }
    // Two board cutouts: a slot and a round hole.
    {
        use coppercraft_model::geom::{Arc, pt};
        use coppercraft_model::pcb::Edge;
        let mm = |v: f64| (v * 1e6) as i64;
        let c = [pt(mm(2.0), mm(2.0)), pt(mm(6.0), mm(2.0)), pt(mm(6.0), mm(3.0)), pt(mm(2.0), mm(3.0))];
        let slot = (0..4).map(|k| Edge::Line { a: c[k], b: c[(k + 1) % 4] }).collect();
        let hole = vec![Edge::Arc { arc: Arc { centre: pt(mm(10.0), mm(4.0)), radius: mm(1.5), start: 0.0, sweep: 360.0 } }];
        s.project.boards[0].cutouts = vec![slot, hole];
    }
    // 3D bodies: an extruded block on the first part, a STEP model on the second and on any part
    // on the bottom side.
    {
        use coppercraft_model::geom::pt;
        use coppercraft_model::pcb::{Body, Layer, ModelPlacement};
        let model = coppercraft_model::Id(0xC0FFEE);
        s.project.models.push(coppercraft_model::Model::new(model, "part.step".into(), b"ISO-10303-21;\nHEADER;\nENDSEC;\nEND-ISO-10303-21;\n".repeat(50)));
        let square = vec![pt(-700_000, -400_000), pt(700_000, -400_000), pt(700_000, 400_000), pt(-700_000, 400_000)];
        let b = &mut s.project.boards[0];
        let bottom = b.components.iter().position(|c| c.placement.mirror);
        for (i, c) in b.components.iter_mut().enumerate() {
            let with_model = i == 1 || Some(i) == bottom;
            if i != 0 && !with_model {
                continue;
            }
            c.footprint.bodies = vec![Body {
                model: with_model.then_some(model),
                layer: Layer::Mechanical(13),
                outline: square.clone(),
                standoff: 101_600,
                height: 899_160,
                params: vec![],
                placement: with_model.then_some(ModelPlacement { offset: pt(250_000, -125_000), angle: 30.0, rotation: [90.0, 0.0, 180.0], dz: 50_800, ..Default::default() }),
                file: String::new(),
                origin: None,
            }];
        }
    }
    let dir = temp("altium-new");
    let r = s.run("export.altium", json!({"dir": dir})).unwrap();
    let files: Vec<&str> = r["files"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert_eq!(files.len(), 3, "{files:?}");
    let prj = files.iter().find(|f| f.ends_with(".PrjPcb")).unwrap();

    let mut back = coppercraft_engine::session();
    back.run("project.import_altium", json!({"path": dir.join(prj)})).unwrap();
    let (a, b) = (&s.project, &back.project);
    assert_eq!(b.sheets.len(), 1);
    assert_eq!(b.boards.len(), 1);
    let parts = |p: &coppercraft_model::Project| -> BTreeSet<(String, usize, Vec<String>)> {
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
    let wires = |p: &coppercraft_model::Project| p.sheets[0].items.iter().filter(|i| matches!(i.kind, sch::Kind::Wire { .. })).count();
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
    // The cutouts come back where they were (the reader takes the plain outline, arcs as chords).
    let bbox = |c: &Vec<coppercraft_model::pcb::Edge>| {
        let pts: Vec<coppercraft_model::geom::Point> = c.iter().flat_map(|e| match e {
            coppercraft_model::pcb::Edge::Line { a, b } => vec![*a, *b],
            coppercraft_model::pcb::Edge::Arc { arc } => (0..36).map(|k| coppercraft_model::geom::Point::polar(arc.centre, arc.radius, arc.start + arc.sweep * k as f64 / 36.0)).collect(),
        }).collect();
        let (xs, ys): (Vec<i64>, Vec<i64>) = pts.iter().map(|p| (p.x, p.y)).unzip();
        [*xs.iter().min().unwrap(), *ys.iter().min().unwrap(), *xs.iter().max().unwrap(), *ys.iter().max().unwrap()]
    };
    assert_eq!(b.boards[0].cutouts.len(), 2);
    for (x, y) in a.boards[0].cutouts.iter().zip(&b.boards[0].cutouts) {
        let (p, q) = (bbox(x), bbox(y));
        assert!(p.iter().zip(&q).all(|(u, v)| (u - v).abs() < 20_000), "cutout {p:?} came back as {q:?}");
    }
    // Net classes and every rule of a kind Altium numbers come across with its priority, in the
    // file's own order; the reader adds disabled stand-ins, last, for kinds the file has no rule of.
    // Kinds with no Altium number are named in a warning.
    assert_eq!(b.boards[0].classes, a.boards[0].classes);
    assert_eq!(b.boards[0].pairs, a.boards[0].pairs);
    assert!(r["warnings"].as_array().unwrap().iter().all(|w| !w.as_str().unwrap_or("").contains("ifferential")), "{}", r["warnings"]);
    let written: Vec<&coppercraft_model::rules::Rule> = a.boards[0].rules.iter().filter(|r| r.kind().rules6_code().is_some()).collect();
    assert!(!written.is_empty());
    // A rule made here for one object has no second scope, which Altium's files give as `All`.
    assert!(written.iter().any(|r| r.scope2().is_empty()));
    let written_as: Vec<_> = written.iter().map(|r| (*r).clone().with_scopes()).collect();
    let mut written: Vec<_> = written_as.iter().collect();
    let key = |r: &coppercraft_model::rules::Rule| (r.kind().name().to_string(), r.name().to_string(), r.enabled(), r.priority(), r.scope1().to_string(), r.scope2().to_string());
    let mut back: Vec<_> = b.boards[0].rules.iter().take(written.len()).collect();
    for v in [&mut written, &mut back] {
        v.sort_by_key(|r| (r.kind().name().to_string(), r.priority()));
    }
    assert_eq!(back.iter().map(|r| key(r)).collect::<Vec<_>>(), written.iter().map(|r| key(r)).collect::<Vec<_>>());
    for (x, y) in written.iter().zip(back) {
        // Altium has the table by object type in every clearance rule, empty when there is none.
        let mut x = (*x).clone();
        if x.kind() == coppercraft_model::rules::RuleKind::Clearance && x.get("OBJECTCLEARANCES").is_none() {
            x.set("OBJECTCLEARANCES", "");
        }
        assert_eq!(x.values(), y.values(), "rule {} values", x.name());
    }
    let left: Vec<String> = a.boards[0].rules.iter().filter(|r| r.kind().rules6_code().is_none()).map(|r| r.kind().name().to_string()).collect();
    let rule_warnings: Vec<&str> = r["warnings"].as_array().unwrap().iter().filter_map(Value::as_str).filter(|w| w.contains("rule")).collect();
    assert_eq!(rule_warnings.len(), usize::from(!left.is_empty()), "{}", r["warnings"]);
    assert!(left.iter().all(|k| rule_warnings[0].contains(k.as_str())), "{rule_warnings:?}");
    // Bodies come back on their parts, the model embedded once with the same STEP data.
    assert!(r["warnings"].as_array().unwrap().iter().all(|w| !w.as_str().unwrap_or("").contains("3D")), "{}", r["warnings"]);
    assert_eq!(b.models.len(), 1);
    assert_eq!(b.models[0].step, a.models[0].step);
    let mut seen = 0;
    for c in a.boards[0].components.iter().filter(|c| !c.footprint.bodies.is_empty()) {
        let d = b.boards[0].components.iter().find(|x| x.designator == c.designator).unwrap();
        assert_eq!(d.footprint.bodies.len(), 1, "{} bodies", c.designator);
        let (x, y) = (&c.footprint.bodies[0], &d.footprint.bodies[0]);
        assert_eq!((y.layer, y.standoff, y.height, y.model.is_some()), (x.layer, x.standoff, x.height, x.model.is_some()), "{}", c.designator);
        assert_eq!(y.outline.len(), x.outline.len(), "{}", c.designator);
        assert!(x.outline.iter().zip(&y.outline).all(|(p, q)| (*p - *q).length() < 10.0), "{} body outline", c.designator);
        if let (Some(p), Some(q)) = (x.placement, y.placement) {
            assert!((p.offset - q.offset).length() < 10.0, "{} model offset", c.designator);
            let turn = (p.angle - q.angle).rem_euclid(360.0);
            assert!(turn < 1e-3 || turn > 360.0 - 1e-3, "{} model angle {} came back {}", c.designator, p.angle, q.angle);
            assert_eq!((p.rotation, p.dz), (q.rotation, q.dz), "{}", c.designator);
        }
        seen += 1;
    }
    assert!(seen >= 2);
    // The board parts still link to their schematic parts (Altium's unique ids).
    let ids: BTreeSet<String> = b.sheets[0].items.iter().filter_map(|i| match &i.kind {
        sch::Kind::Component(c) => Some(c.unique_id.clone()),
        _ => None,
    }).collect();
    for c in &b.boards[0].components {
        assert!(ids.contains(c.unique_id.trim_start_matches('\\')), "{} has no schematic part", c.designator);
    }
}

/// Pads that no solder mask rule covers open in Altium as in our Gerbers: the file gets a rule.
#[test]
fn a_board_without_a_mask_rule_gets_one_in_altium() {
    use coppercraft_model::expansion::{Expansions, MASK_GROWTH};
    use coppercraft_model::pcb::RuleKind;
    for ruled in [true, false] {
        let mut s = coppercraft_engine::session();
        s.run("pcb.board.add", json!({"name": "M"})).unwrap();
        s.run("pcb.outline.rect", json!({"a": [0, 0], "b": ["20mm", "10mm"]})).unwrap();
        s.run("pcb.place.pad", json!({"board": 0, "at": ["5mm", "5mm"], "size": ["1mm", "1mm"]})).unwrap();
        if !ruled {
            s.project.boards[0].rules.retain(|r| r.kind() != RuleKind::SolderMaskExpansion);
        }
        let dir = temp("altium-mask-rule");
        let r = s.run("export.altium", json!({"dir": dir})).unwrap();
        assert_eq!(r["warnings"].to_string().contains("SolderMaskDefault"), !ruled, "{r}");
        let prj = r["files"].as_array().unwrap().iter().filter_map(Value::as_str).find(|f| f.ends_with(".PrjPcb")).unwrap();
        let mut back = coppercraft_engine::session();
        back.run("project.import_altium", json!({"path": dir.join(prj)})).unwrap();
        let b = &back.project.boards[0];
        let pad = b.items.iter().find(|i| matches!(i.kind, Kind::Pad(_))).unwrap();
        assert_eq!(Expansions::of(b).of_item(pad, None).mask, Some(MASK_GROWTH));
        assert_eq!(b.rules.iter().filter(|r| r.kind() == RuleKind::SolderMaskExpansion && r.enabled()).count(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
