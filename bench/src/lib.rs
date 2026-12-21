//! The spec-to-board benchmark (M1.6.5). Each spec in `bench/specs/<id>/` is one paragraph a
//! person might write (`spec.md`), the nets the board must have (`reference.json`) and a known-good
//! command list (`golden.json`). An agent gets the paragraph and Coppercraft's MCP server; the
//! board it saves is scored out of 100:
//!
//! - netlist, 40: each reference net (its pins, by designator and pin number) found as one net of
//!   the schematic, names aside;
//! - DRC, 20: `pcb.drc` finds no violations;
//! - ready, 20: `design.check` says the board can be ordered;
//! - fab zip, 20: a zip under the project folder holds copper Gerbers and a drill file.
//!
//! The scripted agent replays `golden.json` through the MCP server (in-process, over the same
//! JSON-RPC lines a real client sends), which is how the tests prove the scorer works without a
//! model.

use coppercraft_engine::Session;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The points for each part of the score.
pub const NETLIST: f64 = 40.0;
pub const DRC: f64 = 20.0;
pub const READY: f64 = 20.0;
pub const FAB: f64 = 20.0;

/// One benchmark spec.
pub struct Spec {
    pub id: String,
    pub dir: PathBuf,
    /// The paragraph.
    pub text: String,
    /// Reference nets: name and sorted pins ("R1.2").
    pub nets: Vec<(String, BTreeSet<String>)>,
}

impl Spec {
    pub fn load(dir: &Path) -> Result<Spec, String> {
        let read = |f: &str| std::fs::read_to_string(dir.join(f)).map_err(|e| format!("{}: {e}", dir.join(f).display()));
        let text = read("spec.md")?;
        let r: Value = serde_json::from_str(&read("reference.json")?).map_err(|e| format!("{}/reference.json: {e}", dir.display()))?;
        let nets = r["nets"]
            .as_object()
            .ok_or_else(|| format!("{}/reference.json needs {{\"nets\": {{name: [pins]}}}}", dir.display()))?
            .iter()
            .map(|(n, pins)| (n.clone(), pins.as_array().into_iter().flatten().filter_map(|p| p.as_str().map(String::from)).collect()))
            .collect();
        let id = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        Ok(Spec { id, dir: dir.to_path_buf(), text, nets })
    }

    /// The known-good command list.
    pub fn golden(&self) -> Result<Value, String> {
        let p = self.dir.join("golden.json");
        serde_json::from_str(&std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?).map_err(|e| format!("{}: {e}", p.display()))
    }

    /// What the agent is told: the paragraph, then where to save and how to finish.
    pub fn prompt(&self, project: &Path) -> String {
        format!(
            "{}\n\nBuild this board with the CopperCraft MCP tools (start with skill_reference {{\"topic\": \"workflow\"}}). \
             Save the project to {} (project_save {{\"path\": ...}}). When the board is routed, check it with pcb_drc and \
             design_check, then add the JLCPCB output job (project_add_template {{\"kind\": \"outjob\", \"name\": \"JLCPCB\"}}) \
             and run it (outjob_run {{\"board\": 0, \"dir\": \"Project Outputs\", \"job\": \"JLCPCB.ccoutjob\"}}). Save again at the end.",
            self.text.trim(),
            project.display()
        )
    }
}

/// Every spec under `specs`, by id.
pub fn specs(root: &Path) -> Result<Vec<Spec>, String> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(root).map_err(|e| format!("{}: {e}", root.display()))?.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.join("spec.md").exists()).collect();
    dirs.sort();
    dirs.iter().map(|d| Spec::load(d)).collect()
}

/// The steps that finish a board: save, add the JLCPCB job, run it, save.
pub fn finish_steps(project: &Path) -> Value {
    json!([
        {"command": "project.save", "params": {"path": project}},
        {"command": "project.add_template", "params": {"kind": "outjob", "name": "JLCPCB"}},
        {"command": "outjob.run", "params": {"board": 0, "dir": "Project Outputs", "job": "JLCPCB.ccoutjob"}},
        {"command": "project.save", "params": {}}
    ])
}

/// The scripted agent: `steps` then [`finish_steps`], sent through the MCP server as a client
/// would (initialize, then `run_script` tool calls). The error of the first failed call.
pub fn scripted_agent(steps: &Value, project: &Path) -> Result<(), String> {
    let mut lines = vec![
        json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "coppercraft-bench", "version": "0"}}}),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
    ];
    for (i, s) in [steps.clone(), finish_steps(project)].into_iter().enumerate() {
        lines.push(json!({"jsonrpc": "2.0", "id": i + 1, "method": "tools/call", "params": {"name": "run_script", "arguments": {"steps": s}}}));
    }
    let input: String = lines.iter().map(|l| format!("{l}\n")).collect();
    let mut server = coppercraft_mcp::server(None, false)?;
    let mut out = Vec::new();
    server.serve(std::io::Cursor::new(input), &mut out).map_err(|e| e.to_string())?;
    for line in String::from_utf8_lossy(&out).lines() {
        let v: Value = serde_json::from_str(line).map_err(|e| format!("MCP reply is not JSON ({e}): {line}"))?;
        if v.get("error").is_some() || v["result"]["isError"] == json!(true) {
            let text = v["result"]["content"][0]["text"].as_str().map(String::from).unwrap_or_else(|| v["error"].to_string());
            return Err(format!("MCP call {} failed: {text}", v["id"]));
        }
    }
    Ok(())
}

/// The score of one board.
#[derive(Debug, Clone, Default)]
pub struct Score {
    pub spec: String,
    /// Reference nets found, of all.
    pub nets_matched: usize,
    pub nets_total: usize,
    /// Each reference net not found: its name, the pins it should have, and the nets those pins are on.
    pub net_misses: Vec<Value>,
    /// None when DRC could not run (no board).
    pub drc_violations: Option<usize>,
    pub ready: bool,
    /// What design.check says still blocks, when not ready.
    pub blocking: Vec<String>,
    pub fab_zip: Option<PathBuf>,
    pub notes: Vec<String>,
    pub points: f64,
}

impl Score {
    pub fn json(&self) -> Value {
        json!({
            "spec": self.spec, "points": (self.points * 10.0).round() / 10.0,
            "netlist": {"matched": self.nets_matched, "total": self.nets_total, "misses": self.net_misses},
            "drc_violations": self.drc_violations, "ready": self.ready, "blocking": self.blocking,
            "fab_zip": self.fab_zip, "notes": self.notes,
        })
    }
}

/// Score the board saved at `project` against `spec`. A missing or unreadable project scores 0
/// with a note saying why.
pub fn score(spec: &Spec, project: &Path) -> Score {
    let mut sc = Score { spec: spec.id.clone(), nets_total: spec.nets.len(), ..Default::default() };
    let mut s = Session::default();
    if let Err(e) = s.run("project.open", json!({"path": project})) {
        sc.notes.push(format!("could not open {}: {e}", project.display()));
        return sc;
    }
    // Netlist: each reference net must be exactly one schematic net's pins.
    let netlist = coppercraft_connect::netlist(&s.project);
    let nets: Vec<BTreeSet<String>> = netlist.nets.iter().map(|n| n.pins.iter().map(|p| format!("{}.{}", p.designator, p.pin)).collect()).collect();
    for (name, pins) in &spec.nets {
        if nets.iter().any(|n| n == pins) {
            sc.nets_matched += 1;
        } else {
            let on: BTreeSet<String> = pins
                .iter()
                .map(|p| {
                    let (d, n) = p.split_once('.').unwrap_or((p, ""));
                    netlist.net_of(d, n).map_or_else(|| format!("{p}: missing"), |net| format!("{p}: {net}"))
                })
                .collect();
            sc.net_misses.push(json!({"net": name, "pins": pins, "found": on}));
        }
    }
    if s.project.boards.is_empty() {
        sc.notes.push("the project has no board".into());
    } else {
        match s.run("pcb.drc", json!({"board": 0})) {
            Ok(v) => sc.drc_violations = Some(v["violations"].as_array().map_or(0, Vec::len)),
            Err(e) => sc.notes.push(format!("pcb.drc: {e}")),
        }
        match s.run("design.check", json!({"board": 0})) {
            Ok(v) => {
                sc.ready = v["ready"] == json!(true);
                if !sc.ready {
                    sc.blocking = v["checks"].as_array().into_iter().flatten().filter(|c| c["blocking"] == json!(true) && c["ok"] != json!(true)).map(|c| c["name"].as_str().unwrap_or("?").to_string()).collect();
                }
            }
            Err(e) => sc.notes.push(format!("design.check: {e}")),
        }
    }
    let dir = project.parent().unwrap_or(Path::new("."));
    match fab_zip(dir) {
        Ok(z) => sc.fab_zip = Some(z),
        Err(e) => sc.notes.push(e),
    }
    let frac = if sc.nets_total == 0 { 1.0 } else { sc.nets_matched as f64 / sc.nets_total as f64 };
    sc.points = NETLIST * frac + if sc.drc_violations == Some(0) { DRC } else { 0.0 } + if sc.ready { READY } else { 0.0 } + if sc.fab_zip.is_some() { FAB } else { 0.0 };
    sc
}

/// A zip under `dir` (not in .git) holding copper Gerbers and a drill file.
fn fab_zip(dir: &Path) -> Result<PathBuf, String> {
    let mut zips = vec![];
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() && e.file_name() != ".git" {
                todo.push(p);
            } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("zip")) {
                zips.push(p);
            }
        }
    }
    if zips.is_empty() {
        return Err("no fab zip under the project folder (outjob.run makes one)".into());
    }
    zips.sort();
    let mut seen = vec![];
    for z in zips {
        let names: Vec<String> = std::fs::File::open(&z)
            .ok()
            .and_then(|f| zip::ZipArchive::new(f).ok())
            .map(|a| a.file_names().flatten().map(|n| n.to_ascii_lowercase()).collect())
            .unwrap_or_default();
        let copper = names.iter().any(|n| [".gtl", ".gbl", "_cu.gbr", "copper"].iter().any(|x| n.ends_with(x) || n.contains(x)));
        let drill = names.iter().any(|n| [".drl", ".xln", ".exc"].iter().any(|x| n.ends_with(x)) || n.contains("drill"));
        if copper && drill {
            return Ok(z);
        }
        seen.push(format!("{} ({} files)", z.display(), names.len()));
    }
    Err(format!("no zip with copper Gerbers and a drill file: {}", seen.join(", ")))
}
