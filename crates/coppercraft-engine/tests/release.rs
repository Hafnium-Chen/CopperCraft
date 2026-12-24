//! vcs.release refuses until the work is saved, committed and design.check is ready, then runs
//! the output job into Project Outputs/<name>/, commits those files and tags release/<name>.

use coppercraft_engine::Session;
use serde_json::{Value, json};

fn refusal(s: &mut Session, params: Value) -> String {
    s.run("vcs.release", params).expect_err("should be refused").to_string()
}

fn files(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    std::fs::read_dir(dir).unwrap().flatten().flat_map(|e| if e.path().is_dir() { files(&e.path()) } else { vec![e.path()] }).collect()
}

#[test]
fn a_release_commits_its_outputs_and_tags_them() {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("coppercraft-engine-release-{}-{t}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("led.ccprj");

    // The routed LED board from the benchmark: everything but the copper first.
    let golden: Value = serde_json::from_str(include_str!("../../../bench/specs/led/golden.json")).unwrap();
    let steps = golden.as_array().unwrap();
    let routing = |st: &&Value| st["command"].as_str().is_some_and(|c| c.starts_with("pcb.route") || c == "pcb.place.line" || c == "pcb.place.via");
    let mut s = coppercraft_engine::session();
    s.run_script(&json!(steps.iter().filter(|st| !routing(st)).collect::<Vec<_>>())).unwrap();
    assert!(refusal(&mut s, json!({"name": "v1"})).contains("not been saved"));

    s.run("project.save", json!({"path": file})).unwrap();
    assert!(refusal(&mut s, json!({"name": "v1"})).contains("commit them first"));
    s.run("vcs.commit", json!({"message": "Placed"})).unwrap();
    let e = refusal(&mut s, json!({"name": "v1"}));
    assert!(e.contains("design.check is not ready") && e.contains("unrouted"), "{e}");
    assert!(!dir.join("Project Outputs/v1").exists(), "a refused release writes nothing");

    s.run_script(&json!(steps.iter().filter(routing).collect::<Vec<_>>())).unwrap();
    assert!(refusal(&mut s, json!({"name": "v1"})).contains("unsaved edits"));
    s.run("vcs.commit", json!({"message": "Routed"})).unwrap();
    assert!(refusal(&mut s, json!({"name": "v 1"})).contains("only letters, digits"));

    let r = s.run("vcs.release", json!({"name": "v1", "notes": "First order"})).unwrap();
    assert_eq!(r["tag"], "release/v1");
    assert!(r["files"].as_u64().unwrap() > 0, "{r}");
    let out = dir.join("Project Outputs/v1");
    let zip = files(&out).into_iter().find(|p| p.extension().is_some_and(|x| x == "zip")).expect("a fab zip");
    assert!(s.run("vcs.status", json!({})).unwrap()["files"].as_array().unwrap().is_empty(), "the outputs are committed");
    let repo = coppercraft_vcs::open(&file).unwrap();
    let rel = zip.strip_prefix(&dir).unwrap().components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
    assert_eq!(repo.read_at("release/v1", &rel).unwrap(), std::fs::read(&zip).unwrap());
    assert!(refusal(&mut s, json!({"name": "v1"})).contains("already a release"));

    // With an output job in the project, the release runs it.
    s.run("project.add_template", json!({"kind": "outjob", "name": "JLCPCB"})).unwrap();
    s.run("vcs.commit", json!({"message": "JLCPCB job"})).unwrap();
    let r = s.run("vcs.release", json!({"name": "v2"})).unwrap();
    assert_eq!(r["job"], "JLCPCB.ccoutjob");

    let list = s.run("vcs.releases", json!({})).unwrap();
    let names: Vec<&str> = list["releases"].as_array().unwrap().iter().map(|x| x["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["v2", "v1"]);
    let v1 = &list["releases"][1];
    assert_eq!((v1["notes"].as_str(), v1["exists"].as_bool()), (Some("First order"), Some(true)));

    // Open part edits are saved first, so the release holds them; one that cannot be saved stops it.
    let part = coppercraft_parts::Part { id: "OWN".into(), mpn: String::new(), ..s.library.get("RES-0603").unwrap().clone() };
    coppercraft_parts::cclib::merge_into(&dir.join("led.cclib"), [part]).unwrap();
    s.load_project_parts();
    s.run("vcs.commit", json!({"message": "Own part"})).unwrap();
    s.run("part.open", json!({"part": "OWN"})).unwrap();
    s.run("part.pin.set", json!({"part": "OWN", "pin": "1", "name": "IN"})).unwrap();
    s.run("part.new", json!({"id": "NO-PINS"})).unwrap();
    let e = refusal(&mut s, json!({"name": "parts"}));
    assert!(e.contains("nothing was released") && e.contains("NO-PINS") && e.contains("part.close"), "{e}");
    assert!(!dir.join("Project Outputs/parts").exists());
    s.run("part.close", json!({"part": "NO-PINS"})).unwrap();
    s.run("vcs.discard", json!({})).unwrap();
    s.run("part.pin.set", json!({"part": "OWN", "pin": "1", "name": "INPUT"})).unwrap();
    let r = s.run("vcs.release", json!({"name": "parts"})).unwrap();
    assert_eq!(r["parts_saved"], json!(["OWN"]), "{r}");
    let released = String::from_utf8(repo.read_at("release/parts", "led.cclib").unwrap()).unwrap();
    assert!(released.contains("INPUT"), "the edit is in the released revision");
    assert_eq!(s.run("vcs.status", json!({})).unwrap()["files"], json!([]));

    // A project opened by a relative path releases into its own folder too. (The only test in
    // this file, so changing the working folder is safe.)
    std::env::set_current_dir(dir.parent().unwrap()).unwrap();
    let mut s = coppercraft_engine::session();
    s.run("project.open", json!({"path": format!("{}/led.ccprj", dir.file_name().unwrap().to_string_lossy())})).unwrap();
    s.run("vcs.release", json!({"name": "v3"})).unwrap();
    assert!(dir.join("Project Outputs/v3").is_dir() && !dir.join(dir.file_name().unwrap()).exists());
    std::fs::remove_dir_all(&dir).ok();
}
