//! The window's control channel for agents (`coppercraft-cli mcp --attach`): a loopback server
//! (`solidcraft-control`, token in `<data folder>/control/<port>.token`) whose requests run here,
//! on the open design, so the person watches them land and can undo them. Requests:
//! `command.run {id, params}`, `command.script {steps}` and `project.get {}`.
//!
//! It listens on 127.0.0.1:27879 (or the next free port) unless `COPPERCRAFT_CONTROL=0`;
//! `COPPERCRAFT_CONTROL_PORT` asks for exactly one port. Automated runs (screenshots) listen only
//! when a port is given.

use super::Shell;
use coppercraft_mcp::attach::APP;
use eframe::egui;
use serde_json::{Value, json};
use solidcraft_control::server::{self, Hub, Protocol, Summary};
use solidcraft_control::{ControlRequest, Effect, auth};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

#[derive(Default)]
pub struct State {
    started: bool,
    requests: Option<Receiver<ControlRequest>>,
    /// The port and token files to take away at exit.
    files: Option<(u16, String)>,
}

impl Drop for State {
    fn drop(&mut self) {
        if let Some((port, token)) = &self.files {
            if let Some(path) = APP.token_path(*port) {
                auth::remove_token_file(&path, token);
            }
            APP.remove_current_port(*port, token);
        }
    }
}

struct Coppercraft;

impl Protocol for Coppercraft {
    fn summary(&self, method: &str, p: &Value) -> Summary {
        let effect = if method == "project.get" { Effect::ReadsOnly } else { Effect::Changes };
        let what = match p["id"].as_str() {
            Some(id) => format!("`{method}` ({id})"),
            None => format!("`{method}`"),
        };
        Summary { what, effect, command: None, steps: p["steps"].as_array().map(Vec::len), long: method == "command.script" }
    }
    fn document(&self) -> &'static str {
        "design"
    }
    fn change_event(&self) -> &'static str {
        "design.changed"
    }
    fn revision_method(&self) -> &'static str {
        "project.get"
    }
    fn docs(&self) -> &'static str {
        "crates/coppercraft-mcp/src/attach.rs"
    }
    fn capabilities(&self) -> Value {
        json!({"version": crate::version(), "methods": ["command.run", "command.script", "project.get"]})
    }
    fn is_read_only(&self, method: &str, _: &Value) -> bool {
        method == "project.get"
    }
}

/// Start listening; the port, or why not.
fn listen(ctx: &egui::Context) -> Result<(u16, String, Receiver<ControlRequest>), String> {
    let exact = std::env::var("COPPERCRAFT_CONTROL_PORT").ok().and_then(|p| p.trim().parse::<u16>().ok());
    let token = APP.env_token().or_else(server::new_token).ok_or("no random token available")?;
    let listener = match exact {
        Some(port) => std::net::TcpListener::bind(("127.0.0.1", port)),
        None => auth::bind_with_fallback(APP.default_port, auth::PORT_TRIES),
    }
    .map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    if let Some(path) = APP.token_path(port) {
        APP.write_token_file(&path, &token).map_err(|e| format!("could not write the token file {}: {e}", path.display()))?;
    }
    APP.write_current_port(port).map_err(|e| e.to_string())?;
    let (tx, rx) = channel();
    let wake = ctx.clone();
    let hub = Arc::new(Hub::new(Coppercraft, move || wake.request_repaint(), 32 << 20));
    hub.listen(listener, token.clone(), tx, false).map_err(|e| e.to_string())?;
    Ok((port, token, rx))
}

impl Shell {
    /// Once a frame: start listening on the first, then run the requests that came in.
    pub(super) fn control_frame(&mut self, ctx: &egui::Context) {
        if !self.fm.control.started {
            self.fm.control.started = true;
            let automated = super::recovery::automated();
            let off = std::env::var("COPPERCRAFT_CONTROL").is_ok_and(|v| v == "0");
            if !off && (!automated || std::env::var_os("COPPERCRAFT_CONTROL_PORT").is_some()) {
                match listen(ctx) {
                    Ok((port, token, rx)) => {
                        self.fm.control.requests = Some(rx);
                        self.fm.control.files = Some((port, token));
                        eprintln!("coppercraft: agents can attach on 127.0.0.1:{port} (coppercraft-cli mcp --attach)");
                    }
                    Err(e) => self.messages.push(format!("agents cannot attach to this window: {e} (set COPPERCRAFT_CONTROL_PORT to another port)")),
                }
            }
        }
        let Some(rx) = &self.fm.control.requests else { return };
        let requests: Vec<ControlRequest> = rx.try_iter().collect();
        for req in requests {
            req.started.store(true, std::sync::atomic::Ordering::Relaxed);
            let reply = match self.control_request(&req.method, &req.params) {
                Ok(v) => json!({"ok": true, "result": v}),
                Err(e) => json!({"ok": false, "error": e}),
            };
            let _ = req.reply.send(reply);
        }
    }

    fn control_request(&mut self, method: &str, p: &Value) -> Result<Value, String> {
        match method {
            "command.run" => {
                let id = p["id"].as_str().ok_or("`id` is required, e.g. \"pcb.route\"")?;
                let params = if p["params"].is_null() { json!({}) } else { p["params"].clone() };
                let replaces_project = Self::replaces_project(id, &params);
                let r = self.session.run(id, params);
                if r.is_ok() && replaces_project {
                    self.clear_design_findings();
                }
                let title = self.session.command(id).map(|c| c.title).unwrap_or(id);
                match &r {
                    Ok(v) => self.messages.push(format!("Agent: {title}: {}", super::short(v))),
                    Err(e) => self.messages.push(format!("Agent: {id}: {e}")),
                }
                self.rebuild_docs();
                r.map_err(|e| e.to_string())
            }
            "command.script" => {
                let replaces_project = p["steps"].as_array().into_iter().flatten().any(|step| {
                    step["command"].as_str().is_some_and(|id| Self::replaces_project(id, &step["params"]))
                });
                let r = self.session.run_script(&p["steps"]);
                // A failing script can still have replaced the project in an earlier step.
                if replaces_project {
                    self.clear_design_findings();
                }
                self.rebuild_docs();
                match r {
                    Ok(out) => {
                        self.messages.push(format!("Agent: ran {} steps", out.len()));
                        Ok(json!({"steps": out.len(), "results": out}))
                    }
                    Err(e) => {
                        self.messages.push(format!("Agent: script stopped: {e}"));
                        Err(e.to_string())
                    }
                }
            }
            "project.get" => Ok(json!({"project": self.session.project, "path": self.session.path, "dirty": self.session.dirty})),
            m => Err(format!("unknown method `{m}`: the window answers command.run, command.script and project.get")),
        }
    }
}
