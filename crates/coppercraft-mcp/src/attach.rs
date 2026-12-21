//! Attach mode (`coppercraft-cli mcp --attach`): the tools drive the open Coppercraft window over
//! its loopback control channel (SolidCraft's `solidcraft-control`: JSON lines behind a per-launch
//! token), so the person watches each command land and can undo it in the app. The window answers
//! `command.run {id, params}`, `command.script {steps}` and `project.get {}`.

use serde_json::{Value, json};
use solidcraft_control::Effect;
use solidcraft_control::auth::App;
use solidcraft_control::client::{Connection, Request};
use std::ffi::OsString;
use std::path::PathBuf;

/// Coppercraft's control channel: token files in `<data folder>/control`, environment
/// `COPPERCRAFT_CONTROL_DIR` / `_TOKEN` / `_PORT`, first port 27879 (SolidCraft's is 27878).
pub const APP: App = App { name: "Coppercraft", data_dir, env, utc: |s| format!("{s} s after 1970-01-01 UTC"), default_port: 27879 };

/// The per-user data folder: `~/Library/Application Support/Coppercraft` on macOS,
/// `%APPDATA%\Coppercraft` on Windows, `$XDG_DATA_HOME/coppercraft` (or `~/.local/share`) elsewhere.
pub fn data_dir() -> Option<PathBuf> {
    let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    if cfg!(target_os = "macos") {
        Some(var("HOME")?.join("Library/Application Support/Coppercraft"))
    } else if cfg!(windows) {
        Some(var("APPDATA")?.join("Coppercraft"))
    } else {
        var("XDG_DATA_HOME").or_else(|| var("HOME").map(|h| h.join(".local/share"))).map(|d| d.join("coppercraft"))
    }
}

fn env(name: &str) -> Option<OsString> {
    std::env::var_os(format!("COPPERCRAFT_{name}"))
}

/// A connection to the open window.
pub struct Attached {
    conn: Connection,
}

impl Attached {
    /// The window listening on `port`, else on `COPPERCRAFT_CONTROL_PORT`, else the one started
    /// last. `token` overrides the token file (tests). Nothing is sent until the first call.
    pub fn new(port: Option<u16>, token: Option<&str>) -> Result<Self, String> {
        let port = port
            .or_else(|| env("CONTROL_PORT").and_then(|p| p.to_str()?.trim().parse().ok()))
            .or_else(|| APP.read_current_port())
            .ok_or("no CopperCraft window to attach to: start the app first (it listens for agents on 127.0.0.1), or leave out --attach to work without a window")?;
        Ok(Attached { conn: Connection::new(APP, &format!("127.0.0.1:{port}"), token) })
    }

    /// One request to the window; its result, or what went wrong and what to do.
    pub fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let mut r = Request::new(method, params);
        if method == "project.get" {
            (r.effect, r.read_only) = (Effect::ReadsOnly, true);
        }
        self.conn.call(r).map_err(|e| e.to_string())
    }

    /// The window's design as it is now.
    pub fn project(&mut self) -> Result<coppercraft_model::Project, String> {
        let v = self.call("project.get", json!({}))?;
        serde_json::from_value(v["project"].clone()).map_err(|e| format!("the window sent a design this build cannot read ({e}); use the same CopperCraft build for the app and the CLI"))
    }
}
