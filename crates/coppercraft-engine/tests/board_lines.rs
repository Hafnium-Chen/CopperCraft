//! What is drawn on a board goes on the layer it is given: plain lines and rectangles, arcs,
//! fills, regions and text, on mechanical, silkscreen, mask, paste, keep-out and copper layers.

use coppercraft_engine::Session;
use coppercraft_model::geom::{Point, mm, pt};
use coppercraft_model::pcb::{Kind, Layer, RegionKind};
use serde_json::{Value, json};

fn board() -> Session {
    let mut s = coppercraft_engine::session();
    s.run("pcb.board.add", json!({"name": "Main"})).unwrap();
    s.run("pcb.outline.rect", json!({"a": [0, 0], "b": ["50mm", "40mm"]})).unwrap();
    s
}

fn layer(k: &Kind) -> Layer {
    match k {
        Kind::Track { layer, .. } | Kind::Arc { layer, .. } | Kind::Fill { layer, .. } | Kind::Region { layer, .. } => *layer,
        Kind::Text(t) => t.layer,
        k => panic!("not a drawing: {k:?}"),
    }
}

fn items(s: &Session) -> Vec<Kind> {
    s.project.boards[0].items.iter().map(|i| i.kind.clone()).collect()
}

/// The tracks on `on`: their ends and width.
fn lines(s: &Session, on: Layer) -> Vec<(Point, Point, i64)> {
    items(s).iter().filter_map(|k| match k { Kind::Track { layer, a, b, width } if *layer == on => Some((*a, *b, *width)), _ => None }).collect()
}

/// Each drawing command, without its layer.
fn drawings() -> Vec<(&'static str, Value)> {
    vec![
        ("pcb.place.drawing_line", json!({"points": [["2mm", "2mm"], ["12mm", "2mm"], ["12mm", "8mm"]], "width": "0.2mm"})),
        ("pcb.place.rectangle", json!({"a": ["15mm", "2mm"], "b": ["25mm", "8mm"], "width": "0.2mm"})),
        ("pcb.place.arc", json!({"centre": ["5mm", "15mm"], "radius": "2mm", "start": 0, "end": 90})),
        ("pcb.place.arc.arc_edge", json!({"start": ["10mm", "14mm"], "end": ["12mm", "16mm"]})),
        ("pcb.place.arc.arc_any_angle", json!({"centre": ["17mm", "15mm"], "start": ["19mm", "15mm"], "end": ["17mm", "18mm"]})),
        ("pcb.place.arc.full_circle", json!({"centre": ["25mm", "15mm"], "radius": "2mm"})),
        ("pcb.place.fill", json!({"a": ["2mm", "20mm"], "b": ["6mm", "24mm"]})),
        ("pcb.place.region", json!({"points": [["10mm", "20mm"], ["14mm", "20mm"], ["14mm", "24mm"]]})),
        ("pcb.place.text", json!({"at": ["2mm", "28mm"], "text": "REV A"})),
        ("pcb.place.text_frame", json!({"a": ["20mm", "20mm"], "b": ["45mm", "30mm"], "text": "Read me"})),
    ]
}

#[test]
fn every_drawing_command_lands_on_the_layer_it_is_given() {
    let layers = [
        ("mechanical1", Layer::Mechanical(1)),
        ("top_silk", Layer::TopOverlay),
        ("bottom_silk", Layer::BottomOverlay),
        ("top_paste", Layer::TopPaste),
        ("bottom_solder", Layer::BottomSolder),
        ("drill_drawing", Layer::DrillDrawing),
        ("top", Layer::Copper(0)),
        ("bottom", Layer::Copper(1)),
    ];
    for (name, on) in layers {
        for (command, mut p) in drawings() {
            let mut s = board();
            (p["board"], p["layer"]) = (json!(0), json!(name));
            s.run(command, p).unwrap_or_else(|e| panic!("{command} on {name}: {e}"));
            let drawn = items(&s);
            assert!(!drawn.is_empty() && drawn.iter().all(|k| layer(k) == on), "{command} on {name}: {drawn:?}");
            assert!(s.project.boards[0].items.iter().all(|i| i.net.is_none()), "{command} on {name}: no net");
            s.run("edit.undo", json!({})).unwrap();
            assert!(items(&s).is_empty(), "{command} on {name}: one undo takes it all away");
        }
    }
}

#[test]
fn a_rectangle_is_four_lines_round_its_corners() {
    let mut s = board();
    // The corners in any order, and the default width.
    let r = s.run("pcb.place.rectangle", json!({"layer": "mechanical1", "a": ["10mm", "8mm"], "b": ["2mm", "3mm"]})).unwrap();
    assert_eq!(r["ids"].as_array().unwrap().len(), 4);
    let c = [pt(mm(2.0), mm(3.0)), pt(mm(10.0), mm(3.0)), pt(mm(10.0), mm(8.0)), pt(mm(2.0), mm(8.0))];
    let want: Vec<_> = (0..4).map(|k| (c[k], c[(k + 1) % 4], mm(0.25))).collect();
    assert_eq!(lines(&s, Layer::Mechanical(1)), want);
}

#[test]
fn text_on_the_bottom_reads_from_below() {
    for (name, mirrored) in [("mechanical1", false), ("top_solder", false), ("bottom_solder", true), ("bottom_paste", true)] {
        let mut s = board();
        s.run("pcb.place.text", json!({"at": ["10mm", "10mm"], "text": "REV A", "layer": name})).unwrap();
        assert!(matches!(&items(&s)[..], [Kind::Text(t)] if t.mirror == mirrored), "{name}");
    }
}

#[test]
fn a_line_on_the_keepout_layer_keeps_copper_out() {
    let mut s = board();
    s.run("pcb.place.drawing_line", json!({"layer": "keepout", "points": [["10mm", "2mm"], ["10mm", "20mm"]]})).unwrap();
    s.run("pcb.place.rectangle", json!({"layer": "keepout", "a": ["20mm", "2mm"], "b": ["30mm", "20mm"]})).unwrap();
    let all = items(&s);
    assert!(all.len() == 5 && all.iter().all(|k| matches!(k, Kind::Region { layer: Layer::KeepOut, kind: RegionKind::KeepOut, .. })), "{all:?}");
    s.run("pcb.place.line", json!({"board": 0, "layer": 0, "points": [["5mm", "10mm"], ["15mm", "10mm"]], "width": "0.2mm"})).unwrap();
    let report = s.run("pcb.drc", json!({"board": 0})).unwrap().to_string();
    assert!(report.contains("keep_out"), "{report}");
}

#[test]
fn a_refused_line_says_what_to_do_and_draws_nothing() {
    let mut s = board();
    s.run("pcb.stackup", json!({"board": 0, "layers": ["Top Layer", {"name": "GND", "kind": "plane"}, "Signal 2", "Bottom Layer"]})).unwrap();
    let two = json!([["1mm", "1mm"], ["5mm", "1mm"]]);
    for (command, p, why) in [
        ("pcb.place.drawing_line", json!({"points": two, "layer": "multilayer"}), "top_silk"),
        ("pcb.place.drawing_line", json!({"points": two, "layer": "GND"}), "internal plane"),
        ("pcb.place.drawing_line", json!({"points": two, "layer": "mechanical1", "width": 0}), "width above zero"),
        ("pcb.place.drawing_line", json!({"points": [["1mm", "1mm"], ["1mm", "1mm"]], "layer": "mechanical1"}), "two different `points`"),
        ("pcb.place.drawing_line", json!({"points": two, "layer": "mechanical1", "board": 4}), "no board 4"),
        ("pcb.place.rectangle", json!({"a": ["1mm", "1mm"], "b": ["1mm", "5mm"], "layer": "mechanical1"}), "two opposite corners"),
        ("pcb.place.text", json!({"at": [0, 0], "text": "A", "layer": "keepout"}), "mechanical1"),
        ("pcb.place.text", json!({"at": [0, 0], "text": "A", "layer": "GND"}), "internal plane"),
        // The track command sends a line on another layer to the right command.
        ("pcb.place.line", json!({"board": 0, "points": two, "layer": "mechanical1", "width": "0.2mm"}), "pcb.place.drawing_line"),
    ] {
        let e = s.run(command, p.clone()).unwrap_err().to_string();
        assert!(e.contains(why), "{command} {p}: {e}");
    }
    assert!(items(&s).is_empty());
}

#[test]
fn drawn_lines_survive_saving_gerbers_and_altium() {
    let mut s = board();
    let on = [("mechanical1", Layer::Mechanical(1)), ("top_silk", Layer::TopOverlay), ("top", Layer::Copper(0))];
    for (name, _) in on {
        s.run("pcb.place.drawing_line", json!({"layer": name, "points": [["2mm", "2mm"], ["12mm", "2mm"]], "width": "0.2mm"})).unwrap();
        s.run("pcb.place.rectangle", json!({"layer": name, "a": ["15mm", "5mm"], "b": ["25mm", "12mm"], "width": "0.3mm"})).unwrap();
    }
    let drawn = |s: &Session| on.map(|(_, l)| lines(s, l));
    let want = drawn(&s);
    assert!(want.iter().all(|l| l.len() == 5), "{want:?}");

    let files = coppercraft_gerber::render(&s.project.boards[0], &coppercraft_gerber::Options::default());
    for part in ["Mechanical_1", "F_Silkscreen", "F_Cu"] {
        let (_, g) = files.iter().find(|(n, _)| n.contains(part)).unwrap_or_else(|| panic!("no {part} in {:?}", files.iter().map(|f| &f.0).collect::<Vec<_>>()));
        assert!(g.matches("D01*").count() >= 5, "{part}: {g}");
    }

    let dir = std::env::temp_dir().join(format!("coppercraft-board-lines-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("lines.ccprj");
    s.run("project.save", json!({"path": file})).unwrap();
    let mut open = coppercraft_engine::session();
    open.run("project.open", json!({"path": file})).unwrap();
    assert_eq!(drawn(&open), want, "saved and opened again");

    s.run("export.altium", json!({"dir": dir.join("altium")})).unwrap();
    let project = std::fs::read_dir(dir.join("altium")).unwrap().map(|e| e.unwrap().path()).find(|p| p.extension().is_some_and(|e| e == "PrjPcb")).unwrap();
    let mut back = coppercraft_engine::session();
    back.run("project.import_altium", json!({"path": project})).unwrap();
    // Altium counts in 0.0001 mil steps, so an end may move by a nanometre or two.
    let near = |a: i64, b: i64| (a - b).abs() <= 3;
    for (got, want) in drawn(&back).iter().zip(&want) {
        assert_eq!(got.len(), want.len());
        for (g, w) in got.iter().zip(want) {
            assert!([(g.0.x, w.0.x), (g.0.y, w.0.y), (g.1.x, w.1.x), (g.1.y, w.1.y), (g.2, w.2)].iter().all(|(a, b)| near(*a, *b)), "{g:?} for {w:?}");
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
