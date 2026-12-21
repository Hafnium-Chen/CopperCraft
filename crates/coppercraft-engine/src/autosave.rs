//! Autosave for crash recovery. Unsaved work is written now and then, in the normal text
//! format, to `.coppercraft/autosave/<project>/` beside the project (git ignores it), or to the
//! app's data folder for a project never saved. Saving the project clears it; opening a project
//! whose autosave is newer than its files offers it back (`project.recover`).

use crate::Session;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Where Coppercraft keeps its own files: `~/Library/Application Support/Coppercraft` on macOS,
/// `%APPDATA%\Coppercraft` on Windows, `$XDG_DATA_HOME/coppercraft` (or `~/.local/share`) elsewhere.
pub fn app_data() -> PathBuf {
    let env = |k| std::env::var_os(k).map(PathBuf::from);
    let home = env("HOME").or_else(|| env("USERPROFILE")).unwrap_or_else(std::env::temp_dir);
    if cfg!(target_os = "macos") {
        home.join("Library/Application Support/Coppercraft")
    } else if cfg!(windows) {
        env("APPDATA").unwrap_or(home).join("Coppercraft")
    } else {
        env("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local/share")).join("coppercraft")
    }
}

/// The autosave folder for the project saved at `path`, or for unsaved work when `None`.
pub fn dir_for(path: Option<&Path>) -> PathBuf {
    match path.and_then(|p| coppercraft_model::file::locate(p).ok()) {
        Some(file) => {
            let stem = file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "project".into());
            file.parent().unwrap_or(Path::new(".")).join(".coppercraft").join("autosave").join(stem)
        }
        None => app_data().join("autosave").join("unsaved"),
    }
}

/// Write the session's project to its autosave folder. Returns the autosave's .ccprj.
pub fn write(s: &Session) -> Result<PathBuf, String> {
    let dir = dir_for(s.path.as_deref());
    std::fs::create_dir_all(&dir).map_err(|e| format!("autosave to {}: {e}", dir.display()))?;
    // The folder ignores itself, so git never sees it even without our .gitignore line.
    if let Some(top) = dir.ancestors().find(|a| a.file_name().is_some_and(|n| n == ".coppercraft")) {
        let ignore = top.join(".gitignore");
        if !ignore.exists() {
            let _ = std::fs::write(ignore, "*\n");
        }
    }
    coppercraft_model::file::save(&s.project, &dir.join("autosave.ccprj")).map_err(|e| format!("autosave to {}: {e}", dir.display()))
}

/// Remove the autosave for `path` (after a save, or when the user discards it).
pub fn clear(path: Option<&Path>) {
    let _ = std::fs::remove_dir_all(dir_for(path));
}

/// An autosave waiting to be recovered.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Pending {
    pub autosave: PathBuf,
    /// Seconds since the Unix epoch.
    pub saved_at: u64,
}

fn modified(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// The autosave for `path` if there is one newer than the project's own files.
pub fn pending(path: Option<&Path>) -> Option<Pending> {
    let file = dir_for(path).join("autosave.ccprj");
    let dir = file.parent()?;
    let saved = std::fs::read_dir(dir).ok()?.filter_map(|e| modified(&e.ok()?.path())).max()?;
    if let Some(project) = path.and_then(|p| coppercraft_model::file::locate(p).ok()) {
        let folder = project.parent().unwrap_or(Path::new("."));
        let newest = std::fs::read_dir(folder).ok()?.filter_map(|e| {
            let p = e.ok()?.path();
            p.extension().is_some_and(|x| x == "ccprj" || x == "ccsch" || x == "ccpcb").then(|| modified(&p)).flatten()
        }).max();
        if newest.is_some_and(|n| n >= saved) {
            return None;
        }
    }
    file.exists().then(|| Pending { autosave: file, saved_at: saved.duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) })
}

/// When to autosave: every `every` or every `commands` changes, whichever comes first, and
/// only while there are unsaved changes.
pub struct Timer {
    last: std::time::Instant,
    edits: u64,
    pub every: std::time::Duration,
    pub commands: u64,
}

impl Default for Timer {
    fn default() -> Self {
        Timer { last: std::time::Instant::now(), edits: 0, every: std::time::Duration::from_secs(60), commands: 20 }
    }
}

impl Timer {
    /// Autosave if due. Returns the file written, or the error to show.
    /// Count from now: as after a save, or when another project is opened.
    pub fn reset(&mut self, s: &Session) {
        self.last = std::time::Instant::now();
        self.edits = s.edits;
    }

    pub fn tick(&mut self, s: &Session) -> Option<Result<PathBuf, String>> {
        if s.edits < self.edits {
            self.reset(s);
        }
        let changed = s.edits != self.edits;
        let due = changed && (self.last.elapsed() >= self.every || s.edits >= self.edits + self.commands);
        if !s.dirty || !due {
            return None;
        }
        self.last = std::time::Instant::now();
        self.edits = s.edits;
        Some(write(s))
    }
}
