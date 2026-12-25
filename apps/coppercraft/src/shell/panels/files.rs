//! Explorer (the project's folder), Storage Manager (revisions through the `vcs.*` commands) and
//! the Output Job runner (the default job, run per container through `outjob.run`).

use crate::shell::panel_parts::{list, section};
use crate::shell::panel_rows::Row;
use crate::shell::{DocKind, Shell, gerber_doc, outjob_doc};
use egui::Ui;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub struct Entry {
    depth: usize,
    name: String,
    path: PathBuf,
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
    sel: Option<coppercraft_engine::Sel>,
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
        out.push(Entry { depth, name, path: path.clone(), dir: d });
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
        // Documents open in the project are marked.
        let open: Vec<PathBuf> = self.docs.iter().map(|d| dir.join(&d.name)).collect();
        let mut clicked = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            list(ui, entries.len(), |ui, i| {
                let e = &entries[i];
                let row = Row { depth: e.depth, strong: e.dir, note: if open.contains(&e.path) { "open" } else { "" }, ..Row::new(None, &e.name) };
                let tip = || if e.dir { e.path.display().to_string() } else { format!("{}\nClick to open it. A file this app cannot open is shown in its folder", e.path.display()) };
                if row.show(ui, ui.id().with(&e.path), tip).clicked() && !e.dir {
                    clicked = Some(e.path.clone());
                }
            });
            if entries.is_empty() {
                ui.weak("Empty folder");
            }
        });
        if let Some(path) = clicked {
            self.pn_open_file(&dir, path);
        }
    }

    /// Open a file of the project's folder in its tab. One this app has no tab for is shown in its
    /// folder, not started: a project from someone else can hold a program.
    fn pn_open_file(&mut self, dir: &Path, path: PathBuf) {
        let names = self.pn_names();
        let at = |names: &[String]| names.iter().position(|n| dir.join(n) == path);
        if let Some(i) = at(&names.sheets) {
            self.pn_open_doc(DocKind::Schematic, i);
        } else if let Some(i) = at(&names.boards) {
            self.pn_open_doc(DocKind::Pcb, i);
        } else if outjob_doc::list(Some(dir)).contains(&path) {
            self.open_outjob(path);
        } else if gerber_doc::is_fab(&path) {
            self.gv_open(path);
        } else {
            outjob_doc::reveal(&path);
        }
    }

    /// Read status and history through vcs.status and vcs.log (not logged in Messages).
    pub(in crate::shell) fn pn_read_vcs(&mut self, dir: PathBuf) {
        self.pn.marks.git_changed();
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
        self.remote_row(ui, &dir);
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
                section(ui, "History", Some(g.log.len()), None);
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
                section(ui, "Changed files", Some(g.changes.len()), None);
                if g.unsaved {
                    ui.weak("The design or an open part has edits not yet saved (Commit saves them)");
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
            self.engine_job("vcs.commit", json!({"message": message}), move |shell, done| {
                if done.is_some() && let Some(g) = &mut shell.pn.git {
                    g.message.clear();
                }
                shell.pn_read_vcs(dir);
            });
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::{dialog, home, new_project};
    use egui::{Event, Rect, vec2};

    fn frame(ctx: &egui::Context, s: &mut Shell, events: Vec<Event>) -> Vec<(String, Rect)> {
        let screen_rect = Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(320.0, 700.0)));
        let mut out = ctx.run_ui(egui::RawInput { screen_rect, events, focused: true, ..Default::default() }, |ui| s.pn_explorer(ui));
        out.textures_delta.clear();
        out.shapes.iter().filter_map(|c| if let egui::Shape::Text(t) = &c.shape { Some((t.galley.text().to_string(), t.visual_bounding_rect())) } else { None }).collect()
    }

    #[test]
    fn a_click_in_explorer_opens_the_file() {
        let dir = std::env::temp_dir().join(format!("coppercraft-explorer-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(dir.join("notes")).unwrap();
        let ctx = egui::Context::default();
        let mut s = Shell::new(&ctx, None);
        let example = home::EXAMPLES.iter().find(|e| e.path.contains("led-board")).unwrap();
        s.session = new_project::session_from(&new_project::script(example.source)).unwrap();
        s.engine("project.save_as", json!({"path": dir.join("led.ccprj")})).unwrap();
        for name in ["run-me.command", "Fab.ccoutjob", "notes/copy.ccpcb"] {
            std::fs::write(dir.join(name), "").unwrap();
        }
        let names = s.pn_names();
        s.pn_close_all();
        let mut click = |s: &mut Shell, name: &str| {
            let at = frame(&ctx, s, vec![]).iter().find(|t| t.0 == name).unwrap_or_else(|| panic!("no row {name}")).1.center();
            frame(&ctx, s, vec![Event::PointerMoved(at)]);
            for pressed in [true, false] {
                frame(&ctx, s, vec![Event::PointerButton { pos: at, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE }]);
            }
            s.docs[s.active].name.clone()
        };
        assert_eq!(click(&mut s, &names.boards[0]), names.boards[0]);
        assert_eq!(click(&mut s, &names.sheets[0]), names.sheets[0]);
        assert_eq!(click(&mut s, "Fab.ccoutjob"), "Fab");
        dialog::take_log();
        // Neither a program nor a board the project does not list opens: both are shown in their folder.
        for (name, path) in [("run-me.command", "run-me.command"), ("copy.ccpcb", "notes/copy.ccpcb")] {
            assert_eq!(click(&mut s, name), "Fab");
            assert_eq!(dialog::take_log(), [format!("would show {}", dir.join(path).display())]);
        }
        std::fs::remove_dir_all(&dir).ok();
    }
}
