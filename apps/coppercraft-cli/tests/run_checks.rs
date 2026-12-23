//! `coppercraft-cli run` says what the script's check steps found, and `--strict` turns errors
//! into a failing exit status.

use std::process::Command;

fn run(script: &str, strict: bool) -> (bool, String) {
    let dir = std::env::temp_dir().join(format!("coppercraft-run-checks-{}-{strict}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("steps.json");
    std::fs::write(&file, script).unwrap();
    let mut c = Command::new(env!("CARGO_BIN_EXE_coppercraft-cli"));
    c.arg("run").arg(&file);
    if strict {
        c.arg("--strict");
    }
    let out = c.output().unwrap();
    std::fs::remove_dir_all(&dir).ok();
    (out.status.success(), String::from_utf8_lossy(&out.stderr).into_owned())
}

#[test]
fn a_run_lists_what_its_check_steps_found_and_strict_fails_on_errors() {
    // A board with an outline and nothing else: design.check cannot call it ready.
    let broken = r#"[
        {"command": "pcb.board.add", "params": {"name": "B"}},
        {"command": "pcb.outline.rect", "params": {"board": 0, "a": [0, 0], "b": ["30mm", "20mm"]}},
        {"command": "pcb.place.line", "params": {"board": 0, "layer": 0, "net": "A", "points": [["5mm", "5mm"], ["15mm", "5mm"]], "width": "0.2mm"}},
        {"command": "pcb.place.line", "params": {"board": 0, "layer": 0, "net": "B", "points": [["10mm", "2mm"], ["10mm", "8mm"]], "width": "0.2mm"}},
        {"command": "pcb.drc", "params": {"board": 0}}
    ]"#;
    let (ok, text) = run(broken, false);
    assert!(ok, "{text}");
    assert!(text.contains("5 steps ok"), "{text}");
    let line = text.lines().find(|l| l.starts_with("step 5 pcb.drc: ")).unwrap_or_else(|| panic!("no line for the DRC step: {text}"));
    assert!(!line.contains(": 0 errors"), "{line}");
    let (ok, text) = run(broken, true);
    assert!(!ok && text.contains("--strict: step 5 (pcb.drc) found errors"), "{text}");

    let clean = r#"[
        {"command": "pcb.board.add", "params": {"name": "B"}},
        {"command": "pcb.outline.rect", "params": {"board": 0, "a": [0, 0], "b": ["30mm", "20mm"]}},
        {"command": "pcb.drc", "params": {"board": 0}}
    ]"#;
    let (ok, text) = run(clean, true);
    assert!(ok, "{text}");
    assert_eq!(text.trim(), "3 steps ok");
}
