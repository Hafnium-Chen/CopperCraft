//! Storage Manager > Releases: make a release (vcs.release: check, run the output job into
//! Project Outputs/<name>, commit and tag) and list the ones made, each with Open Outputs.

use super::Shell;
use eframe::egui;
use serde_json::json;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct State {
    /// The folder the list below was read for.
    dir: Option<PathBuf>,
    list: Vec<Release>,
    /// The release being typed.
    name: String,
    notes: String,
    /// Put the cursor in the name field next frame (Project > Version Control > Release).
    pub focus: bool,
    /// A release made by the screenshot hook (`release:<name>`).
    pub press: Option<String>,
}

struct Release {
    name: String,
    short: String,
    date: String,
    notes: String,
    dir: PathBuf,
    exists: bool,
}

/// Show a folder in the system's file browser.
fn open_folder(dir: &Path) -> std::io::Result<()> {
    let program = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    std::process::Command::new(program).arg(dir).spawn().map(drop)
}

impl Shell {
    fn releases_read(&mut self, dir: &Path) {
        let list = self.session.run("vcs.releases", json!({})).ok().and_then(|v| v["releases"].as_array().cloned()).unwrap_or_default();
        let st = &mut self.fm.release;
        st.dir = Some(dir.to_path_buf());
        st.list = list
            .iter()
            .map(|r| Release {
                name: r["name"].as_str().unwrap_or("?").into(),
                short: r["short"].as_str().unwrap_or("").into(),
                date: r["date"].as_str().unwrap_or("").chars().take(16).collect::<String>().replace('T', " "),
                notes: r["notes"].as_str().unwrap_or("").lines().next().unwrap_or("").into(),
                dir: PathBuf::from(r["dir"].as_str().unwrap_or("")),
                exists: r["exists"].as_bool().unwrap_or(false),
            })
            .collect();
    }

    /// The Releases section. True after a release, so the panel rereads history.
    pub(super) fn release_rows(&mut self, ui: &mut egui::Ui, dir: &Path) -> bool {
        if self.fm.release.dir.as_deref() != Some(dir) {
            self.releases_read(dir);
        }
        let mut go = self.fm.release.press.take().map(|n| (n, String::new()));
        let mut open = None;
        ui.strong(format!("Releases ({})", self.fm.release.list.len()));
        ui.horizontal(|ui| {
            let st = &mut self.fm.release;
            let r = ui.add(egui::TextEdit::singleline(&mut st.name).hint_text("v1.0").desired_width(70.0));
            if std::mem::take(&mut st.focus) {
                r.request_focus();
            }
            ui.add(egui::TextEdit::singleline(&mut st.notes).hint_text("Notes (optional)").desired_width(180.0));
            let tip = "Check the design is ready, run the output job into Project Outputs/<name>, save those files as a revision and tag it. Commit your work first.";
            if ui.add_enabled(!st.name.trim().is_empty(), egui::Button::new("Release")).on_hover_text(tip).clicked() {
                go = Some((st.name.trim().to_string(), st.notes.trim().to_string()));
            }
        });
        for r in &self.fm.release.list {
            ui.horizontal(|ui| {
                let b = ui.add_enabled(r.exists, egui::Button::new("Open Outputs").small()).on_hover_text(r.dir.display().to_string()).on_disabled_hover_text("That folder was deleted; its files are still in the tagged revision");
                if b.clicked() {
                    open = Some(r.dir.clone());
                }
                ui.label(format!("{}  {}  {}  {}", r.name, r.short, r.date, r.notes));
            });
        }
        ui.add_space(4.0);
        if let Some(d) = open
            && let Err(e) = open_folder(&d)
        {
            self.messages.push(format!("could not open {}: {e}", d.display()));
        }
        let Some((name, notes)) = go else { return false };
        let mut params = json!({"name": name});
        if !notes.is_empty() {
            params["notes"] = json!(notes);
        }
        let done = self.engine("vcs.release", params).is_some();
        if done {
            (self.fm.release.name, self.fm.release.notes) = (String::new(), String::new());
        }
        self.releases_read(dir);
        done
    }
}
