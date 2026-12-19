//! Explorer (the project's folder), Storage Manager (its git status, read-only for now) and
//! Output Jobs (the default job, run per container through `outjob.run`).

use super::heading;
use crate::shell::Shell;
use egui::{RichText, Ui};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;

pub struct Entry {
    depth: usize,
    name: String,
    dir: bool,
}

/// Git state of the project folder.
#[derive(Default)]
pub struct Git {
    dir: PathBuf,
    error: Option<String>,
    branch: String,
    changes: Vec<String>,
    log: Vec<String>,
}

/// Folders, then files, sorted by name, a few levels deep. Hidden entries and build output are skipped.
fn walk(dir: &Path, depth: usize, out: &mut Vec<Entry>) {
    if depth > 4 || out.len() > 2000 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut items: Vec<(bool, String, PathBuf)> = rd.flatten().map(|e| (e.path().is_dir(), e.file_name().to_string_lossy().into_owned(), e.path())).filter(|(_, n, _)| !n.starts_with('.') && n != "target").collect();
    items.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase())));
    for (d, name, path) in items {
        out.push(Entry { depth, name, dir: d });
        if d {
            walk(&path, depth + 1, out);
        }
    }
}

fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git").arg("-C").arg(dir).args(args).output().map_err(|e| format!("could not run git: {e}"))?;
    if out.status.success() { Ok(String::from_utf8_lossy(&out.stdout).into_owned()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_string()) }
}

fn read_git(dir: &Path) -> Git {
    let mut g = Git { dir: dir.to_path_buf(), ..Default::default() };
    match git(dir, &["rev-parse", "--abbrev-ref", "HEAD"]) {
        Ok(b) => g.branch = b.trim().to_string(),
        Err(e) => {
            g.error = Some(if e.contains("not a git repository") { "This folder is not a git repository".into() } else { e });
            return g;
        }
    }
    g.changes = git(dir, &["status", "--porcelain", "--", "."]).unwrap_or_default().lines().map(String::from).collect();
    g.log = git(dir, &["log", "-20", "--pretty=format:%h  %ar  %an  %s", "--", "."]).unwrap_or_default().lines().map(String::from).collect();
    g
}

impl Shell {
    fn pn_folder(&self) -> Option<PathBuf> {
        self.session.path.as_ref().and_then(|p| p.parent()).map(|p| if p.as_os_str().is_empty() { PathBuf::from(".") } else { p.to_path_buf() })
    }

    pub(super) fn pn_explorer(&mut self, ui: &mut Ui) {
        let Some(dir) = self.pn_folder() else {
            ui.weak("Save the project to browse its folder");
            return;
        };
        let stale = self.pn.explorer.as_ref().is_none_or(|(d, _)| *d != dir);
        let refresh = ui.horizontal(|ui| {
            ui.strong(dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| dir.display().to_string())).on_hover_text(dir.display().to_string());
            ui.small_button("Refresh").clicked()
        });
        if stale || refresh.inner {
            let mut out = vec![];
            walk(&dir, 0, &mut out);
            self.pn.explorer = Some((dir.clone(), out));
        }
        ui.separator();
        let Some((_, entries)) = &self.pn.explorer else { return };
        let open: Vec<&str> = self.docs.iter().map(|d| d.name.as_str()).collect();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for e in entries {
                ui.horizontal(|ui| {
                    ui.add_space(e.depth as f32 * 14.0);
                    let text = if e.dir { RichText::new(format!("{}/", e.name)).strong() } else { RichText::new(&e.name) };
                    // Documents open in the project are marked.
                    let text = if open.contains(&e.name.as_str()) { text.color(solidcraft_theme::Tokens::get().accent) } else { text };
                    ui.label(text);
                });
            }
            if entries.is_empty() {
                ui.weak("Empty folder");
            }
        });
    }

    pub(super) fn pn_storage(&mut self, ui: &mut Ui) {
        let Some(dir) = self.pn_folder() else {
            ui.weak("Save the project to see its revisions");
            return;
        };
        let stale = self.pn.git.as_ref().is_none_or(|g| g.dir != dir);
        let refresh = ui.horizontal(|ui| {
            ui.strong("Storage");
            ui.weak("git, read-only");
            ui.small_button("Refresh").clicked()
        });
        if stale || refresh.inner {
            self.pn.git = Some(read_git(&dir));
        }
        let Some(g) = &self.pn.git else { return };
        if let Some(e) = &g.error {
            ui.weak(e);
            return;
        }
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("Branch");
                ui.monospace(&g.branch);
            });
            heading(ui, "Changed files", Some(g.changes.len()));
            if g.changes.is_empty() {
                ui.weak("No local changes");
            }
            for c in &g.changes {
                ui.monospace(c);
            }
            ui.add_space(6.0);
            heading(ui, "History", Some(g.log.len()));
            for c in &g.log {
                ui.monospace(c);
            }
        });
    }

    pub(super) fn pn_outjobs(&mut self, ui: &mut Ui) {
        let Some(board) = self.pn_board().or_else(|| (!self.session.project.boards.is_empty()).then_some(0)) else {
            ui.weak("The project has no board to make outputs for");
            return;
        };
        if self.pn.outjob_dir.is_empty() {
            self.pn.outjob_dir = "Project Outputs".into();
        }
        let job = cf_outjob::OutJob::default_fab(&self.session.project.name);
        let mut run: Option<Option<String>> = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong(format!("{} (default job)", job.name));
                if ui.button("Run All").clicked() {
                    run = Some(None);
                }
            });
            ui.horizontal(|ui| {
                ui.label("Output folder");
                ui.text_edit_singleline(&mut self.pn.outjob_dir);
            });
            if self.session.path.is_none() {
                ui.weak("The project is not saved: a relative folder is taken from the working directory");
            }
            ui.add_space(4.0);
            for c in &job.containers {
                ui.horizontal(|ui| {
                    ui.strong(&c.name);
                    ui.weak(format!("{}{}", c.folder, if c.zip { "  (zipped)" } else { "" }));
                    if ui.small_button("Run").clicked() {
                        run = Some(Some(c.name.clone()));
                    }
                });
                for o in &c.outputs {
                    ui.horizontal(|ui| {
                        ui.add_space(16.0);
                        ui.label(if o.enabled { "on " } else { "off" });
                        ui.label(&o.name);
                        ui.weak(o.kind.id());
                    });
                }
            }
            if !self.pn.outjob_log.is_empty() {
                ui.separator();
                heading(ui, "Results", None);
                for l in &self.pn.outjob_log {
                    ui.monospace(l);
                }
            }
        });
        if let Some(only) = run {
            let mut params = json!({"board": board, "dir": self.pn.outjob_dir});
            if let Some(o) = &only {
                params["only"] = json!(o);
            }
            self.pn.outjob_log = match self.engine("outjob.run", params) {
                Some(v) => {
                    let mut log: Vec<String> = v.get("outputs").and_then(Value::as_array).into_iter().flatten().map(|o| {
                        let s = |k| o.get(k).and_then(Value::as_str).unwrap_or("");
                        let n = o.get("files").and_then(Value::as_array).map_or(0, Vec::len);
                        format!("{} / {}: {n} files in {}", s("container"), s("output"), s("path"))
                    }).collect();
                    log.extend(v.get("warnings").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(|w| format!("warning: {w}")));
                    if log.is_empty() {
                        log.push("Nothing was written".into());
                    }
                    log
                }
                None => vec![self.messages.last().cloned().unwrap_or_default()],
            };
        }
    }
}
