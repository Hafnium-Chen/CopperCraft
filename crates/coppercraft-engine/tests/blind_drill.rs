//! A blind via is never drilled right through: IPC-2581 and the output job give its span its own
//! drill layer and file.

use coppercraft_engine::Session;
use coppercraft_model::geom::{mm, pt};
use coppercraft_model::pcb::{Edge, Item, Kind, Layer, StackKind, StackLayer, Via};
use serde_json::json;

#[test]
fn blind_vias_keep_their_span_in_ipc2581_and_output_jobs() {
    let mut s = Session::default();
    s.run("pcb.board.add", json!({"name": "T"})).unwrap();
    let id = s.project.new_id();
    let b = &mut s.project.boards[0];
    let c = [pt(0, 0), pt(mm(30.0), 0), pt(mm(30.0), mm(20.0)), pt(0, mm(20.0))];
    b.outline = (0..4).map(|i| Edge::Line { a: c[i], b: c[(i + 1) % 4] }).collect();
    b.stack.layers = [(0, "Top"), (2, "In1"), (3, "In2"), (1, "Bottom")].into_iter().map(|(i, n)| StackLayer { layer: Some(Layer::Copper(i)), name: n.into(), kind: StackKind::Signal, thickness: 35_000, material: String::new(), dielectric_constant: None }).collect();
    let via = Via { at: pt(mm(8.0), mm(3.0)), diameter: mm(0.6), hole: mm(0.3), from: Layer::Copper(0), to: Layer::Copper(2) };
    b.items.push(Item { id, origin: None, net: None, kind: Kind::Via(via) }.into());

    let dir = std::env::temp_dir().join(format!("cc-blind-drill-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    s.run("export.ipc2581", json!({"path": dir.join("t.xml")})).unwrap();
    let xml = std::fs::read_to_string(dir.join("t.xml")).unwrap();
    assert!(xml.contains("<Layer name=\"Drill_L1-L2\" layerFunction=\"DRILL\"") && xml.contains("<Span fromLayer=\"Top\" toLayer=\"In1\"/>"), "no span layer");
    assert!(xml.contains("<LayerFeature layerRef=\"Drill_L1-L2\">") && !xml.contains("<LayerFeature layerRef=\"Drill\">"));

    let r = s.run("outjob.run", json!({"dir": dir.join("job")})).unwrap().to_string();
    assert!(r.contains("-L1-L2.drl"), "{r}");
    std::fs::remove_dir_all(&dir).ok();
}
