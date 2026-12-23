//! Tools > Teardrops and Tools > Via Stitching/Shielding on examples/usb-4layer: the new copper
//! is in the Gerbers and DRC stays clean.

use coppercraft_engine::Session;
use serde_json::{Value, json};

fn board() -> Session {
    let script: Value = serde_json::from_str(include_str!("../../../examples/usb-4layer/design.json")).unwrap();
    let steps = script.as_array().unwrap();
    let at = steps.iter().position(|c| c["command"] == "project.save").unwrap();
    let mut s = coppercraft_engine::session();
    s.run_script(&Value::Array(steps[..at].to_vec())).unwrap();
    s
}

fn drc_clean(s: &mut Session) {
    let drc = s.run("pcb.drc", json!({"board": 0})).unwrap();
    assert_eq!(drc["violations"].as_array().map(|v| v.len()), Some(0), "{drc:#}");
}

/// Regions (G36 blocks) on the top copper Gerber.
fn top_regions(s: &Session) -> usize {
    let files = coppercraft_gerber::render(&s.project.boards[0], &Default::default());
    let (_, top) = files.iter().find(|(n, _)| n.ends_with("F_Cu.gbr")).unwrap();
    top.matches("G36").count()
}

#[test]
fn teardrops_are_added_plotted_and_removed() {
    let mut s = board();
    let before = top_regions(&s);
    let r = s.run("pcb.teardrops", json!({"board": 0})).unwrap();
    let added = r["added"].as_u64().unwrap();
    assert!(added >= 6, "{r:#}");
    drc_clean(&mut s);
    assert!(top_regions(&s) > before, "teardrops are not on the top copper Gerber");
    // Running it again replaces them rather than doubling up.
    let again = s.run("pcb.teardrops", json!({"board": 0})).unwrap();
    assert_eq!(again["removed"].as_u64(), Some(added), "{again:#}");
    assert_eq!(again["added"].as_u64(), Some(added), "{again:#}");
    let gone = s.run("pcb.teardrops", json!({"board": 0, "action": "remove"})).unwrap();
    assert_eq!(gone["removed"].as_u64(), Some(added));
    assert_eq!(top_regions(&s), before);
    // Vias only, on one net.
    let v = s.run("pcb.teardrops", json!({"board": 0, "objects": ["vias"], "nets": ["GND"]})).unwrap();
    assert!(v["added"].as_u64().unwrap() > 0 && v["added"].as_u64().unwrap() < added, "{v:#}");
    let e = s.run("pcb.teardrops", json!({"board": 0, "objects": ["pins"]})).unwrap_err().to_string();
    assert!(e.contains("\"vias\""), "{e}");
}

#[test]
fn stitching_and_shielding_vias_keep_drc_clean_and_come_out_again() {
    let mut s = board();
    let vias = |s: &Session| s.project.boards[0].items.iter().filter(|i| matches!(i.kind, coppercraft_model::pcb::Kind::Via(_))).count();
    let n0 = vias(&s);
    let r = s.run("pcb.via_stitch", json!({"board": 0, "net": "GND", "grid": "3mm"})).unwrap();
    let added = r["added"].as_u64().unwrap() as usize;
    assert!(added >= 20, "{r:#}");
    assert_eq!(vias(&s), n0 + added);
    drc_clean(&mut s);
    // A fence of GND vias along the USB pair.
    let p = s.run("pcb.via_shield", json!({"board": 0, "net": "GND", "nets": ["USB_D+", "USB_D-"], "pitch": "1.5mm"})).unwrap();
    assert!(p["added"].as_u64().unwrap() > 0, "{p:#}");
    drc_clean(&mut s);
    let added = added + p["added"].as_u64().unwrap() as usize;
    let gone = s.run("pcb.via_stitch.remove", json!({"board": 0, "net": "GND"})).unwrap();
    assert!(gone["removed"].as_u64().unwrap() as usize >= added, "{gone:#}");
    assert_eq!(vias(&s), n0, "routed vias stay");
    drc_clean(&mut s);
    // Refusals say what to do.
    let e = s.run("pcb.via_stitch", json!({"board": 0, "net": "GND", "grid": "0.3mm"})).unwrap_err().to_string();
    assert!(e.contains("grid larger"), "{e}");
    let e = s.run("pcb.via_stitch", json!({"board": 0, "net": "NOPE"})).unwrap_err().to_string();
    assert!(e.contains("no net NOPE"), "{e}");
}

