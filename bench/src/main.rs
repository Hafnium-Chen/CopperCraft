//! `coppercraft-bench`: run the spec-to-board benchmark (see bench/README.md).

use coppercraft_bench::{Spec, score, scripted_agent, specs};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

const HELP: &str = "coppercraft-bench <command>

  run [--agent <shell command>] [--only <id>] [--out <dir>] [--specs <dir>] [--timeout <seconds>]
        build every spec's board and score it. Without --agent the scripted agent replays each
        spec's golden.json through the MCP server (proves the scorer, no model). With --agent the
        command runs once per spec in its folder under --out (default bench-out), through `sh -c`,
        with BENCH_PROMPT (a file holding the prompt), BENCH_PROJECT (where to save), BENCH_MCP_CONFIG
        (an mcp.json for the coppercraft server) and BENCH_DIR set. Writes <out>/results.json.
  score <spec dir> <project.ccprj>
        score one saved board against one spec

The coppercraft-cli binary for agents is COPPERCRAFT_CLI, else the one beside coppercraft-bench
(cargo build -p coppercraft-cli).
";

fn flag(args: &mut Vec<String>, name: &str) -> Option<String> {
    let i = args.iter().position(|a| a == name)?;
    args.remove(i);
    (i < args.len()).then(|| args.remove(i))
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let r = match args.first().map(String::as_str) {
        Some("run") => run(&mut args),
        Some("score") if args.len() == 3 => Spec::load(Path::new(&args[1])).map(|s| {
            println!("{}", serde_json::to_string_pretty(&score(&s, Path::new(&args[2])).json()).unwrap_or_default());
        }),
        _ => {
            print!("{HELP}");
            Ok(())
        }
    };
    if let Err(e) = r {
        eprintln!("coppercraft-bench: {e}");
        std::process::exit(1);
    }
}

fn cli() -> Result<PathBuf, String> {
    if let Some(p) = std::env::var_os("COPPERCRAFT_CLI") {
        return Ok(PathBuf::from(p));
    }
    let p = std::env::current_exe().map_err(|e| e.to_string())?.with_file_name(format!("coppercraft-cli{}", std::env::consts::EXE_SUFFIX));
    if p.exists() { Ok(p) } else { Err(format!("no coppercraft-cli at {}: run `cargo build -p coppercraft-cli` or set COPPERCRAFT_CLI", p.display())) }
}

fn run(args: &mut Vec<String>) -> Result<(), String> {
    let agent = flag(args, "--agent");
    let only = flag(args, "--only");
    let out = PathBuf::from(flag(args, "--out").unwrap_or_else(|| "bench-out".into()));
    let root = flag(args, "--specs").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("specs"));
    let timeout = Duration::from_secs(flag(args, "--timeout").and_then(|t| t.parse().ok()).unwrap_or(1800));
    let mut results = vec![];
    let mut total = 0.0;
    for spec in specs(&root)?.into_iter().filter(|s| only.as_deref().is_none_or(|o| o == s.id)) {
        let dir = out.join(&spec.id);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let dir = dir.canonicalize().map_err(|e| e.to_string())?;
        let project = dir.join("board").join("board.ccprj");
        let started = Instant::now();
        let ran = match &agent {
            None => spec.golden().and_then(|g| scripted_agent(&g, &project)),
            Some(cmd) => run_agent(cmd, &spec, &dir, &project, timeout),
        };
        let mut sc = score(&spec, &project);
        if let Err(e) = ran {
            sc.notes.insert(0, format!("agent: {e}"));
        }
        let mut j = sc.json();
        j["seconds"] = json!(started.elapsed().as_secs());
        println!("{:<14} {:>5.1}  nets {}/{}  drc {}  ready {}  zip {}", spec.id, sc.points, sc.nets_matched, sc.nets_total, sc.drc_violations.map_or("-".into(), |n| n.to_string()), sc.ready, sc.fab_zip.is_some());
        for n in &sc.notes {
            println!("               {n}");
        }
        total += sc.points;
        results.push(j);
    }
    if results.is_empty() {
        return Err(format!("no spec {} under {}", only.unwrap_or_default(), root.display()));
    }
    let mean = total / results.len() as f64;
    println!("mean {mean:.1} / 100 over {} specs", results.len());
    let report = json!({"agent": agent.unwrap_or_else(|| "scripted (golden.json)".into()), "mean": mean, "results": results});
    let path = out.join("results.json");
    std::fs::write(&path, serde_json::to_string_pretty(&report).unwrap_or_default()).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(())
}

/// One spec through an outside agent command; its output goes to agent.log beside the board.
fn run_agent(cmd: &str, spec: &Spec, dir: &Path, project: &Path, timeout: Duration) -> Result<(), String> {
    let cli = cli()?;
    std::fs::create_dir_all(project.parent().unwrap_or(dir)).map_err(|e| e.to_string())?;
    let prompt = dir.join("prompt.md");
    std::fs::write(&prompt, spec.prompt(project)).map_err(|e| e.to_string())?;
    let config = dir.join("mcp.json");
    let mcp: Value = json!({"mcpServers": {"coppercraft": {"command": cli, "args": ["mcp", "--project", project]}}});
    std::fs::write(&config, mcp.to_string()).map_err(|e| e.to_string())?;
    let log = std::fs::File::create(dir.join("agent.log")).map_err(|e| e.to_string())?;
    let mut child = Command::new("sh")
        .args(["-c", cmd])
        .current_dir(dir)
        .env("BENCH_PROMPT", &prompt)
        .env("BENCH_PROJECT", project)
        .env("BENCH_MCP_CONFIG", &config)
        .env("BENCH_DIR", dir)
        .stdout(log.try_clone().map_err(|e| e.to_string())?)
        .stderr(log)
        .spawn()
        .map_err(|e| format!("could not start the agent: {e}"))?;
    let start = Instant::now();
    loop {
        if let Some(st) = child.try_wait().map_err(|e| e.to_string())? {
            return if st.success() { Ok(()) } else { Err(format!("the agent exited with {st} (see agent.log)")) };
        }
        if start.elapsed() > timeout {
            let _ = child.kill();
            return Err(format!("the agent took longer than {} s and was stopped", timeout.as_secs()));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}
