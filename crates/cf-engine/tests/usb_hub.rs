//! examples/usb-hub: a 4-port USB 2.0 hub test board built headless from one script. The hub's
//! symbol comes from a pin table and its QFN-36 footprint from the generator; a Blanket gives
//! every D+/D- pair the 90R class; the pairs are routed as diff pairs at the width the impedance
//! profile solves for a JLC-style 4-layer stack, skew-tuned, and the board is ready to order.

use cf_engine::Session;
use serde_json::{Value, json};

#[test]
fn usb_hub_example_is_ready_matched_and_fabbed() {
    let script: Value = serde_json::from_str(include_str!("../../../examples/usb-hub/design.json")).unwrap();
    let dir = std::env::temp_dir().join(format!("cf-usb-hub-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut steps: Vec<Value> = script.as_array().unwrap().clone();
    for c in steps.iter_mut().filter(|c| c["command"] == "project.save") {
        c["params"]["path"] = json!(dir.join("usb-hub.ccprj"));
    }
    // The last save is where the board is done; the outjob runs after it.
    let at = steps.iter().rposition(|c| c["command"] == "project.save").unwrap();
    let mut s = Session::default();
    s.run_script(&Value::Array(steps[..at].to_vec())).unwrap();

    let st = s.run("pcb.stackup", json!({"board": 0})).unwrap();
    let kinds: Vec<&str> = st["layers"].as_array().unwrap().iter().filter(|l| l["kind"] != "dielectric").map(|l| l["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["signal", "plane", "plane", "signal"], "{st:#}");

    // The blanket's profile: 90R differential on the outer layers over 0.21 mm prepreg.
    let imp = s.run("pcb.impedance", json!({"board": 0})).unwrap();
    let p = imp["profiles"].as_array().unwrap().iter().find(|p| p["name"] == "90R diff").expect("90R diff profile");
    for l in p["layers"].as_array().unwrap() {
        let z = l["z"].as_f64().unwrap();
        assert!((z - 90.0).abs() < 1.0, "{l:#}");
        let w = l["width"].as_i64().unwrap();
        assert!((250_000..320_000).contains(&w), "{l:#}");
    }

    let erc = s.run("sch.erc", json!({})).unwrap();
    assert_eq!(erc["errors"], 0, "{erc:#}");
    let drc = s.run("pcb.drc", json!({"board": 0})).unwrap();
    assert_eq!(drc["violations"].as_array().map(|v| v.len()), Some(0), "{drc:#}");

    let r = s.run("design.check", json!({"board": 0})).unwrap();
    assert_eq!(r["ready"], true, "{r:#}");
    assert_eq!(r["board"]["copper_layers"], 4, "{r:#}");
    let pairs = r["diff_pairs"].as_array().unwrap();
    let mut names: Vec<&str> = pairs.iter().map(|p| p["pair"].as_str().unwrap()).collect();
    names.sort();
    assert_eq!(names, ["DN1_D", "DN2_D", "DN3_D", "DN4_D", "UP_D"], "{r:#}");
    assert!(pairs.iter().all(|p| p["matched"] == true), "{r:#}");

    s.run_script(&Value::Array(steps[at..].to_vec())).unwrap();
    let zip = walk(&dir.join("Project Outputs")).into_iter().find(|f| f.extension().is_some_and(|e| e == "zip")).unwrap();
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(std::fs::read(&zip).unwrap())).unwrap();
    let names: Vec<String> = (0..z.len()).map(|i| z.by_index(i).unwrap().name().unwrap().to_string()).collect();
    let copper = names.iter().filter(|n| n.ends_with("_Cu.gbr")).count();
    assert_eq!(copper, 4, "{names:?}");
    assert!(names.iter().any(|n| n.ends_with("-PTH.drl")), "{names:?}");
    std::fs::remove_dir_all(&dir).ok();
}

fn walk(d: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut v = vec![];
    for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() { v.extend(walk(&p)) } else { v.push(p) }
    }
    v
}
