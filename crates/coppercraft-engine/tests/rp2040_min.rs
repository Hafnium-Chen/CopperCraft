//! examples/rp2040-min: a 2-layer RP2040 board built from real parts (USB-C, ESD, LDO, QSPI flash,
//! crystal, buttons, SWD header), routed with pcb commands and a GND pour on both layers. DRC is
//! clean and the fab zip opens. The only blocking check left is the MPN of the 15 pF load caps and
//! the crystal, which the starter library has no datasheet-backed number for.

use coppercraft_engine::Session;
use serde_json::{Value, json};

#[test]
#[ignore = "slow (about 6 min in debug): run with --ignored"]
fn rp2040_min_example_is_clean_and_exports() {
    let script: Value = serde_json::from_str(include_str!("../../../examples/rp2040-min/design.json")).unwrap();
    let dir = std::env::temp_dir().join(format!("coppercraft-rp2040-min-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut steps: Vec<Value> = script.as_array().unwrap().clone();
    for c in steps.iter_mut().filter(|c| c["command"] == "project.save") {
        c["params"]["path"] = json!(dir.join("rp2040-min.ccprj"));
    }
    let at = steps.iter().position(|c| c["command"] == "project.save").unwrap();
    let mut s = Session::default();
    s.run_script(&Value::Array(steps[..at].to_vec())).unwrap();

    let st = s.run("pcb.stackup", json!({"board": 0})).unwrap();
    assert_eq!(st["copper_layers"], 2, "{st:#}");
    let drc = s.run("pcb.drc", json!({"board": 0})).unwrap();
    assert_eq!(drc["violations"].as_array().map(|v| v.len()), Some(0), "{drc:#}");

    let r = s.run("design.check", json!({"board": 0})).unwrap();
    let failing: Vec<(&str, bool)> = r["checks"].as_array().unwrap().iter().filter(|c| c["ok"] == false).map(|c| (c["name"].as_str().unwrap(), c["blocking"] == true)).collect();
    let blocking: Vec<&str> = failing.iter().filter(|f| f.1).map(|f| f.0).collect();
    assert_eq!(blocking, ["mpn"], "{r:#}");
    let mpn = r["checks"].as_array().unwrap().iter().find(|c| c["name"] == "mpn").unwrap();
    assert_eq!(mpn["details"], json!(["C2", "C3", "X1"]), "{mpn:#}");
    let unrouted = r["checks"].as_array().unwrap().iter().find(|c| c["name"] == "unrouted").unwrap();
    assert_eq!(unrouted["count"], 0, "{unrouted:#}");

    s.run_script(&Value::Array(steps[at..].to_vec())).unwrap();
    let zip = walk(&dir.join("Project Outputs")).into_iter().find(|f| f.extension().is_some_and(|e| e == "zip")).unwrap();
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(std::fs::read(&zip).unwrap())).unwrap();
    let names: Vec<String> = (0..z.len()).map(|i| z.by_index(i).unwrap().name().unwrap().to_string()).collect();
    assert_eq!(names.iter().filter(|n| n.ends_with("_Cu.gbr")).count(), 2, "{names:?}");
    assert!(names.iter().any(|n| n.ends_with("-PTH.drl")), "{names:?}");

    // gerbonara (when this machine has it) must read every file in the zip without complaint.
    let unpack = dir.join("fab");
    std::fs::create_dir_all(&unpack).unwrap();
    for i in 0..z.len() {
        let mut f = z.by_index(i).unwrap();
        let full = f.name().unwrap().to_string();
        let name = std::path::Path::new(&full).file_name().unwrap().to_owned();
        let mut out = std::fs::File::create(unpack.join(name)).unwrap();
        std::io::copy(&mut f, &mut out).unwrap();
    }
    let py = "import sys\nfrom gerbonara import LayerStack\ns = LayerStack.open(sys.argv[1])\nassert len(s.copper_layers) == 2, len(s.copper_layers)\n";
    match std::process::Command::new("python3").args(["-c", py]).arg(&unpack).output() {
        Ok(o) if String::from_utf8_lossy(&o.stderr).contains("No module named 'gerbonara'") => eprintln!("gerbonara not installed: skipping the gerbonara read of the fab zip"),
        Ok(o) => assert!(o.status.success(), "gerbonara could not read the fab files: {}", String::from_utf8_lossy(&o.stderr)),
        Err(_) => eprintln!("python3 not found: skipping the gerbonara read of the fab zip"),
    }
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
