//! Explorer (the project's folder), Storage Manager (revisions through the `vcs.*` commands) and
//! Output Jobs (the default job, run per container through `outjob.run`).

use super::heading;
use crate::shell::Shell;
use egui::{RichText, Ui};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub struct Entry {
    depth: usize,
    name: String,
    dir: bool,
}

/// Version control state of the project folder, from the `vcs.*` commands.
#[derive(Default)]
pub struct Git {
    dir: PathBuf,
    /// Why there is nothing to show (no repository yet, or git failed).
    error: Option<String>,
    branch: String,
    unsaved: bool,
    /// (status, path) of files that differ from the last revision.
    changes: Vec<(String, String)>,
    log: Vec<Revision>,
    /// The revision whose change list is shown, and that list or why there is none.
    open: Option<(String, Result<Vec<Change>, String>)>,
    /// The Save Revision message being typed.
    message: String,
}

pub struct Revision {
    id: String,
    short: String,
    message: String,
    author: String,
    date: String,
}

pub struct Change {
    change: String,
    summary: String,
    sel: Option<cf_engine::Sel>,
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

    /// Read status and history through vcs.status and vcs.log (not logged in Messages).
    fn pn_read_vcs(&mut self, dir: PathBuf) {
        let message = self.pn.git.take().map(|g| g.message).unwrap_or_default();
        let mut g = Git { dir, message, ..Default::default() };
        match self.session.run("vcs.status", json!({})) {
            Err(e) => g.error = Some(e.to_string()),
            Ok(v) => {
                g.branch = v["branch"].as_str().unwrap_or("").to_string();
                g.unsaved = v["unsaved"].as_bool().unwrap_or(false);
                g.changes = v["files"].as_array().into_iter().flatten().map(|f| (f["status"].as_str().unwrap_or("").to_string(), f["path"].as_str().unwrap_or("").to_string())).collect();
                let log = self.session.run("vcs.log", json!({"limit": 50})).unwrap_or_default();
                let text = |c: &Value, k: &str| c[k].as_str().unwrap_or("").to_string();
                g.log = log["commits"].as_array().into_iter().flatten().map(|c| Revision { id: text(c, "id"), short: text(c, "short"), message: text(c, "message"), author: text(c, "author"), date: text(c, "date").replacen('T', " ", 1).chars().take(16).collect() }).collect();
            }
        }
        self.pn.git = Some(g);
    }

    /// What revision `id` changed, from vcs.diff against its parent.
    fn pn_revision_changes(&mut self, id: &str, first: bool) -> Result<Vec<Change>, String> {
        if first {
            return Err("The first revision: everything in it was added".into());
        }
        let v = self.session.run("vcs.diff", json!({"from": format!("{id}~1"), "to": id})).map_err(|e| e.to_string())?;
        Ok(v["changes"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|c| Change { change: c["change"].as_str().unwrap_or("").to_string(), summary: c["summary"].as_str().unwrap_or("").to_string(), sel: serde_json::from_value(c["sel"].clone()).ok() })
            .collect())
    }

    pub(super) fn pn_storage(&mut self, ui: &mut Ui) {
        let Some(dir) = self.pn_folder() else {
            ui.weak("Save the project to keep its revisions");
            return;
        };
        let stale = self.pn.git.as_ref().is_none_or(|g| g.dir != dir);
        let refresh = ui.horizontal(|ui| {
            ui.strong("Storage");
            ui.small_button("Refresh").clicked()
        });
        if stale || refresh.inner {
            self.pn_read_vcs(dir.clone());
        }
        if self.remote_row(ui, &dir) {
            self.pn_read_vcs(dir.clone());
        }
        let Some(g) = &mut self.pn.git else { return };
        let (mut init, mut commit, mut show, mut pick, mut compare) = (false, None, None, None, None::<String>);
        if let Some(e) = &g.error {
            ui.weak(e);
            if ui.button("Start Version Control").on_hover_text("Make this folder a git repository so every saved revision is kept").clicked() {
                init = true;
            }
        } else {
            ui.horizontal(|ui| {
                ui.label("Branch");
                ui.monospace(&g.branch);
            });
            ui.add_space(4.0);
            ui.strong("Save Revision");
            ui.horizontal(|ui| {
                let r = ui.add(egui::TextEdit::singleline(&mut g.message).hint_text("What changed").desired_width(220.0));
                let go = ui.add_enabled(!g.message.trim().is_empty(), egui::Button::new("Commit")).on_hover_text("Save the project and record every file in its folder as a revision").clicked();
                if go || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !g.message.trim().is_empty()) {
                    commit = Some(g.message.trim().to_string());
                }
            });
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                heading(ui, "History", Some(g.log.len()));
                let last = g.log.len().saturating_sub(1);
                for (i, r) in g.log.iter().enumerate() {
                    let open = g.open.as_ref().is_some_and(|(id, _)| *id == r.id);
                    let row = ui
                        .horizontal(|ui| {
                            if ui.small_button("Compare").on_hover_text("Show the design as it is now against this revision").clicked() {
                                compare = Some(r.id.clone());
                            }
                            ui.selectable_label(open, format!("{}  {}  {}  {}", r.short, r.date, r.author, r.message)).on_hover_text("Show what this revision changed")
                        })
                        .inner;
                    if row.clicked() {
                        show = Some((r.id.clone(), open, i == last && g.log.len() < 50));
                    }
                    if open && let Some((_, list)) = &g.open {
                        match list {
                            Err(e) => {
                                ui.weak(format!("    {e}"));
                            }
                            Ok(v) if v.is_empty() => {
                                ui.weak("    No design changes (other files only)");
                            }
                            Ok(v) => {
                                for c in v {
                                    let text = format!("    {}  {}", c.change, c.summary);
                                    match c.sel {
                                        Some(sel) => {
                                            if ui.selectable_label(false, text).on_hover_text("Select it").clicked() {
                                                pick = Some(sel);
                                            }
                                        }
                                        None => {
                                            ui.label(text);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                ui.add_space(6.0);
                heading(ui, "Changed files", Some(g.changes.len()));
                if g.unsaved {
                    ui.weak("The design has edits not yet saved (Commit saves them)");
                }
                if g.changes.is_empty() {
                    ui.weak("Nothing changed since the last revision");
                }
                for (status, path) in &g.changes {
                    ui.horizontal(|ui| {
                        ui.weak(status);
                        ui.monospace(path);
                    });
                }
            });
        }
        if let Some(rev) = compare {
            self.compare_start(&rev);
        }
        if init {
            self.engine("vcs.init", json!({}));
            self.pn_read_vcs(dir.clone());
        }
        if let Some(message) = commit {
            if self.engine("vcs.commit", json!({"message": message})).is_some()
                && let Some(g) = &mut self.pn.git
            {
                g.message.clear();
            }
            self.pn_read_vcs(dir);
        }
        if let Some((id, was_open, first)) = show {
            let list = if was_open { None } else { Some((id.clone(), self.pn_revision_changes(&id, first))) };
            if let Some(g) = &mut self.pn.git {
                g.open = list;
            }
        }
        if let Some(sel) = pick {
            self.pn_select(vec![sel]);
        }
    }

    pub(super) fn pn_outjobs(&mut self, ui: &mut Ui) {
        let Some(board) = self.pn_board().or_else(|| (!self.session.project.boards.is_empty()).then_some(0)) else {
            ui.weak("The project has no board to make outputs for");
            return;
        };
        if self.pn.outjob_dir.is_empty() {
            self.pn.outjob_dir = super::super::prefs::get().output_dir;
        }
        // The project's own .ccoutjob files (File > New > Output Job from Template), else the default job.
        let dir = self.session.path.as_deref().map(|p| if p.is_dir() { p.to_path_buf() } else { p.parent().map(|d| d.to_path_buf()).unwrap_or_default() });
        let mut files: Vec<std::path::PathBuf> = dir.and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "ccoutjob")).collect();
        files.sort();
        let pick_id = egui::Id::unique("outjob-pick");
        let mut pick: Option<std::path::PathBuf> = ui.data(|d| d.get_temp::<Option<std::path::PathBuf>>(pick_id)).unwrap_or_else(|| files.first().cloned());
        if pick.as_ref().is_some_and(|p| !files.contains(p)) {
            pick = files.first().cloned();
        }
        let name_of = |p: &std::path::Path| p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let job = match &pick {
            Some(p) => match std::fs::read_to_string(p).map_err(|e| e.to_string()).and_then(|t| cf_outjob::OutJob::parse(&t).map_err(|e| e.to_string())) {
                Ok(j) => j,
                Err(e) => {
                    ui.colored_label(egui::Color32::from_rgb(0xE0, 0x6C, 0x6C), format!("{}: {e}", p.display()));
                    cf_outjob::OutJob::default_fab(&self.session.project.name)
                }
            },
            None => cf_outjob::OutJob::default_fab(&self.session.project.name),
        };
        let mut run: Option<Option<String>> = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("Job");
                let shown = pick.as_deref().map_or_else(|| format!("{} (default job)", job.name), name_of);
                egui::ComboBox::from_id_salt("outjob-job").selected_text(shown).show_ui(ui, |ui| {
                    for f in &files {
                        ui.selectable_value(&mut pick, Some(f.clone()), name_of(f));
                    }
                    ui.selectable_value(&mut pick, None, "Default job (Gerbers, drill, BOM, pick and place, PDFs)");
                });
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
        ui.data_mut(|d| d.insert_temp(pick_id, pick.clone()));
        if let Some(only) = run {
            let mut params = json!({"board": board, "dir": self.pn.outjob_dir});
            if let Some(p) = &pick {
                params["job"] = json!(p);
            }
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
