//! The session the GUI, the CLI and agents (MCP) all drive. Everything that changes a design is a
//! command: an id, JSON params checked against the command's own types, and a JSON result. A
//! command that changes the project is one undo step. Headless and windowed sessions are the same
//! object, so a script that works in one works in the other.

use cf_model::Project;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub mod autosave;
pub mod commands;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("unknown command `{0}`")]
    Unknown(String),
    #[error("{command}: bad params: {msg}")]
    Params { command: String, msg: String },
    #[error("{0}")]
    Refused(String),
    #[error("{0} is coming soon")]
    Soon(String),
}

pub type Result<T> = std::result::Result<T, Error>;

/// What a command is, for menus, help, scripts and MCP tool lists.
pub struct Command {
    pub id: &'static str,
    pub title: &'static str,
    pub help: &'static str,
    /// An example of its params, shown to agents as the shape to send.
    pub example: fn() -> Value,
    /// Whether it changes the project (and so makes an undo step).
    pub edits: bool,
    pub run: fn(&mut Session, Value) -> Result<Value>,
}

/// A selected object: a schematic item or board item / component, by id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "in", rename_all = "snake_case")]
pub enum Sel {
    Sheet { sheet: usize, id: u64 },
    Board { board: usize, id: u64 },
}

pub struct Session {
    pub project: Project,
    pub path: Option<std::path::PathBuf>,
    pub selection: Vec<Sel>,
    undo: Vec<(String, Project, Vec<cf_parts::Part>)>,
    redo: Vec<(String, Project, Vec<cf_parts::Part>)>,
    /// Changes since the last save.
    pub dirty: bool,
    /// Counts every change to the project (commands, undo, redo), for autosave.
    pub edits: u64,
    registry: Vec<&'static Command>,
    /// Parts to place from: the built-ins plus loaded libraries.
    pub library: cf_parts::Library,
    /// Ids of the library parts that came from this project's parts/ folder.
    pub project_parts: Vec<String>,
    /// Parts open in the symbol and footprint editor (`part.*` commands). Undo covers them as it
    /// does the project.
    pub editing: Vec<cf_parts::Part>,
    /// The .ccpart file each part opened by path came from (part.save writes it back there).
    pub part_files: std::collections::HashMap<String, std::path::PathBuf>,
}

impl Default for Session {
    fn default() -> Self {
        Session::new(Project::new("Untitled"))
    }
}

impl Session {
    pub fn new(project: Project) -> Session {
        let mut s = Session { project, path: None, selection: vec![], undo: vec![], redo: vec![], dirty: false, edits: 0, registry: commands::all(), library: cf_parts::Library::default(), project_parts: vec![], editing: vec![], part_files: Default::default() };
        s.refresh_stamp();
        s
    }

    /// Fill in what title blocks show by themselves: the revision from version control and the
    /// date of the last save or commit. Opening, saving and committing call it.
    pub fn refresh_stamp(&mut self) {
        let mut stamp = commands::frame_stamp(self.path.as_deref(), self.dirty);
        stamp.files = cf_model::file::doc_names(&self.project, self.path.as_deref()).sheets;
        self.project.stamp = stamp;
    }

    /// Swap in another project, keeping the library; history and selection start over.
    pub fn replace(&mut self, project: Project, path: Option<std::path::PathBuf>) {
        self.project = project;
        self.path = path;
        self.load_project_parts();
        self.selection.clear();
        self.dirty = false;
        self.reset_history();
        self.refresh_stamp();
    }

    /// The folder this project keeps its own parts in, once it has a path.
    pub fn parts_dir(&self) -> Option<std::path::PathBuf> {
        let p = self.path.as_ref()?;
        let dir = if p.is_dir() { p.clone() } else { p.parent()?.to_path_buf() };
        Some(if dir.as_os_str().is_empty() { std::path::PathBuf::from("parts") } else { dir.join("parts") })
    }

    /// Put one project part into the library, replacing an older one with the same id.
    pub fn add_project_part(&mut self, part: cf_parts::Part) {
        self.library.parts.retain(|p| !(self.project_parts.contains(&p.id) && p.id == part.id));
        if !self.project_parts.contains(&part.id) {
            self.project_parts.push(part.id.clone());
        }
        self.library.parts.push(part);
    }

    /// Reload the parts/ folder beside the project (and forget the previous project's parts).
    pub fn load_project_parts(&mut self) {
        let old = std::mem::take(&mut self.project_parts);
        self.library.parts.retain(|p| !old.contains(&p.id));
        if let Some(dir) = self.parts_dir().filter(|d| d.is_dir())
            && let Ok(parts) = cf_parts::load_dir(&dir)
        {
            for p in parts {
                self.add_project_part(p);
            }
        }
    }

    pub fn commands(&self) -> &[&'static Command] {
        &self.registry
    }

    pub fn command(&self, id: &str) -> Option<&'static Command> {
        self.registry.iter().copied().find(|c| c.id == id)
    }

    /// Run one command. On error the project is left as it was.
    pub fn run(&mut self, id: &str, params: Value) -> Result<Value> {
        let cmd = self.command(id).ok_or_else(|| Error::Unknown(id.into()))?;
        if !cmd.edits {
            return (cmd.run)(self, params);
        }
        let (before, parts) = (self.project.clone(), self.editing.clone());
        match (cmd.run)(self, params) {
            Ok(v) => {
                if self.project != before || self.editing != parts {
                    self.undo.push((cmd.title.to_string(), before, parts));
                    self.redo.clear();
                    self.dirty = true;
                    self.edits += 1;
                }
                Ok(v)
            }
            Err(e) => {
                (self.project, self.editing) = (before, parts);
                Err(e)
            }
        }
    }

    /// Run a script: a JSON array of `{"command": id, "params": {...}}`. Stops at the first
    /// failure and says which step it was; earlier steps stay applied (undo them one by one).
    pub fn run_script(&mut self, script: &Value) -> Result<Vec<Value>> {
        let steps = script.as_array().ok_or_else(|| Error::Refused("a script is a JSON array of steps".into()))?;
        let mut out = vec![];
        for (i, step) in steps.iter().enumerate() {
            let id = step.get("command").and_then(Value::as_str).ok_or_else(|| Error::Refused(format!("step {}: no `command`", i + 1)))?;
            let params = step.get("params").cloned().unwrap_or(json!({}));
            out.push(self.run(id, params).map_err(|e| Error::Refused(format!("step {} ({id}): {e}", i + 1)))?);
        }
        Ok(out)
    }

    pub fn undo(&mut self) -> Option<String> {
        let (title, mut before, parts) = self.undo.pop()?;
        (before.stamp, before.templates) = (self.project.stamp.clone(), self.project.templates.clone());
        let now = (std::mem::replace(&mut self.project, before), std::mem::replace(&mut self.editing, parts));
        self.redo.push((title.clone(), now.0, now.1));
        self.dirty = true;
        self.edits += 1;
        Some(title)
    }

    pub fn redo(&mut self) -> Option<String> {
        let (title, mut after, parts) = self.redo.pop()?;
        (after.stamp, after.templates) = (self.project.stamp.clone(), self.project.templates.clone());
        let now = (std::mem::replace(&mut self.project, after), std::mem::replace(&mut self.editing, parts));
        self.undo.push((title.clone(), now.0, now.1));
        self.dirty = true;
        self.edits += 1;
        Some(title)
    }

    pub fn can_undo(&self) -> Option<&str> {
        self.undo.last().map(|(t, ..)| t.as_str())
    }

    pub fn can_redo(&self) -> Option<&str> {
        self.redo.last().map(|(t, ..)| t.as_str())
    }

    /// Titles of the changes that can be undone (oldest first) and redone (next first).
    pub fn history(&self) -> (Vec<&str>, Vec<&str>) {
        (self.undo.iter().map(|u| u.0.as_str()).collect(), self.redo.iter().rev().map(|r| r.0.as_str()).collect())
    }

    /// Start a new history, as after opening a file.
    pub fn reset_history(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.dirty = false;
    }
}

/// Parse a command's params into its own type, with a message that names the command.
pub fn params<T: DeserializeOwned>(command: &str, v: Value) -> Result<T> {
    serde_json::from_value(v).map_err(|e| Error::Params { command: command.into(), msg: e.to_string() })
}
