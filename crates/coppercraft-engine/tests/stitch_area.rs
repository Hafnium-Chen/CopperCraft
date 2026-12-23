//! Add Stitching to Net limited to an area, with the params the app's dialog sends (blank via
//! sizes come as null and take the net's via rule).

use coppercraft_engine::Session;
use coppercraft_model::pcb::Kind;
use serde_json::{Value, json};

#[test]
fn stitching_stays_inside_the_picked_area() {
    let script: Value = serde_json::from_str(include_str!("../../../examples/usb-4layer/design.json")).unwrap();
    let steps = script.as_array().unwrap();
    let at = steps.iter().position(|c| c["command"] == "project.save").unwrap();
    let mut s = coppercraft_engine::session();
    s.run_script(&Value::Array(steps[..at].to_vec())).unwrap();
    let at = |s: &Session, ids: &Value| -> Vec<(i64, i64)> {
        let ids: Vec<u64> = ids.as_array().unwrap().iter().map(|i| i.as_u64().unwrap()).collect();
        s.project.boards[0].items.iter().filter(|i| ids.contains(&i.id.0)).filter_map(|i| match &i.kind {
            Kind::Via(v) => Some((v.at.x, v.at.y)),
            _ => None,
        }).collect()
    };
    let p = json!({"board": 0, "net": "GND", "grid": "2mm", "diameter": null, "hole": null});
    let all = s.run("pcb.via_stitch", p.clone()).unwrap();
    let every = at(&s, &all["ids"]);
    s.undo().unwrap();
    // The lower left quarter of where the whole-board stitching went.
    let (x0, x1) = (every.iter().map(|p| p.0).min().unwrap(), every.iter().map(|p| p.0).max().unwrap());
    let (y0, y1) = (every.iter().map(|p| p.1).min().unwrap(), every.iter().map(|p| p.1).max().unwrap());
    let (xm, ym) = ((x0 + x1) / 2, (y0 + y1) / 2);
    let mut q = p;
    // Corners in either order, as two clicks give them.
    q["area"] = json!([[xm, ym], [x0 - 1000, y0 - 1000]]);
    let some = s.run("pcb.via_stitch", q).unwrap();
    let part = at(&s, &some["ids"]);
    assert!(!part.is_empty() && part.len() < every.len(), "{} of {}", part.len(), every.len());
    assert!(part.iter().all(|&(x, y)| x <= xm && y <= ym), "a via outside the area: {part:?}");
    let drc = s.run("pcb.drc", json!({"board": 0})).unwrap();
    assert_eq!(drc["violations"].as_array().map(|v| v.len()), Some(0), "{drc:#}");
}
