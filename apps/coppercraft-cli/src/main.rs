//! coppercraft-cli: the same commands as the app, without a window.

use cf_engine::Session;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::process::ExitCode;

const HELP: &str = "coppercraft-cli <command>

  run <script.json> [--open <project>] [--save <project>]
        run a command script (a JSON array of {command, params})
  do <command> [params-json] [--open <project>] [--save <project>]
        run one command
  commands [--json]          list every command (with example params as JSON)
  netlist <project>          the schematic's nets
  mcp [--project <project>] [--core]
        serve MCP over stdio for agents (--core lists only the five core tools)

A <project> is a .ccprj (its .ccsch/.ccpcb documents sit beside it); --save also takes a
folder. --open also reads a lone .ccsch/.ccpcb.
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Pull `--name value` out of the arguments.
fn flag(args: &mut Vec<String>, name: &str) -> Option<String> {
    let i = args.iter().position(|a| a == name)?;
    args.remove(i);
    (i < args.len()).then(|| args.remove(i))
}

fn session(open: Option<String>) -> Result<Session, String> {
    let mut s = Session::default();
    if let Some(p) = open {
        let project = cf_model::file::open(std::path::Path::new(&p)).map_err(|e| format!("{p}: {e}"))?;
        s.replace(project, Some(PathBuf::from(p)));
    }
    Ok(s)
}

fn finish(s: &mut Session, save: Option<String>) -> Result<(), String> {
    if let Some(p) = save {
        let out = s.run("project.save", json!({"path": p})).map_err(|e| e.to_string())?;
        eprintln!("saved {}", out["path"].as_str().unwrap_or(&p));
    }
    Ok(())
}

fn run(mut args: Vec<String>) -> Result<(), String> {
    let open = flag(&mut args, "--open");
    let save = flag(&mut args, "--save");
    let json_out = args.iter().any(|a| a == "--json");
    args.retain(|a| a != "--json");
    let Some(cmd) = args.first().cloned() else {
        print!("{HELP}");
        return Ok(());
    };
    match cmd.as_str() {
        "run" => {
            let path = args.get(1).ok_or("run needs a script file")?;
            let script: Value = serde_json::from_str(&std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?).map_err(|e| format!("{path}: {e}"))?;
            let mut s = session(open)?;
            let out = s.run_script(&script).map_err(|e| e.to_string())?;
            eprintln!("{} steps ok", out.len());
            if json_out {
                println!("{}", serde_json::to_string_pretty(&out).unwrap());
            }
            finish(&mut s, save)
        }
        "do" => {
            let id = args.get(1).ok_or("do needs a command id")?;
            let params: Value = match args.get(2) {
                Some(p) => serde_json::from_str(p).map_err(|e| format!("params: {e}"))?,
                None => json!({}),
            };
            let mut s = session(open)?;
            let out = s.run(id, params).map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&out).unwrap());
            finish(&mut s, save)
        }
        "commands" => {
            let s = Session::default();
            if json_out {
                let all: Vec<Value> = s.commands().iter().map(|c| json!({"id": c.id, "title": c.title, "help": c.help, "edits": c.edits, "example": (c.example)()})).collect();
                println!("{}", serde_json::to_string_pretty(&all).unwrap());
            } else {
                for c in s.commands() {
                    println!("{:<28} {}", c.id, c.help);
                }
            }
            Ok(())
        }
        "netlist" => {
            let s = session(args.get(1).cloned().or(open))?;
            let n = cf_connect::netlist(&s.project);
            if json_out {
                println!("{}", serde_json::to_string_pretty(&n).unwrap());
            } else {
                for net in &n.nets {
                    println!("{:<16} {}", net.name, net.pins.iter().map(|p| format!("{}.{}", p.designator, p.pin)).collect::<Vec<_>>().join(" "));
                }
                for w in &n.warnings {
                    eprintln!("warning: {w}");
                }
            }
            Ok(())
        }
        "mcp" => {
            let project = flag(&mut args, "--project").map(PathBuf::from);
            cf_mcp::serve_stdio(project.as_deref(), args.iter().any(|a| a == "--core"))
        }
        "help" | "--help" | "-h" => {
            print!("{HELP}");
            Ok(())
        }
        other => Err(format!("unknown command `{other}`\n\n{HELP}")),
    }
}
