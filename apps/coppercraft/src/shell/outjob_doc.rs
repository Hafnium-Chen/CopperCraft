//! Output Job files as documents, as in Altium: listed in the Projects tree (Settings > Output Job
//! Files), and opening one gives it a document tab whose body is the Output Job editor. Outputs are
//! grouped by what they are for (Fabrication, Assembly, Documentation, Report), each with an
//! Enabled checkbox; the output containers on the right each have Generate, and Run All runs them all.

use super::{DocKind, Shell, panels::PART_DOC};
use cf_outjob::{Kind, OutJob};
use egui::Ui;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Output Job tabs use indices from here up (above the part editor's), so nothing that reads
/// sheets or boards mistakes one for a document of the project.
pub(super) const OUTJOB_DOC: usize = PART_DOC + PART_DOC / 2;
const _: () = assert!(OUTJOB_DOC > PART_DOC);

/// The open Output Job tabs, by file, and what the last run wrote.
struct State {
    open: Vec<PathBuf>,
    dir: String,
    board: usize,
    log: Vec<String>,
}

static STATE: Mutex<State> = Mutex::new(State { open: vec![], dir: String::new(), board: 0, log: vec![] });

fn state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    f(&mut STATE.lock().unwrap_or_else(|e| e.into_inner()))
}

/// The project's folder: beside its .ccprj (or the folder it was saved as).
pub(super) fn project_dir(path: Option<&Path>) -> Option<PathBuf> {
    path.map(|p| if p.is_dir() { p.to_path_buf() } else { p.parent().map(Path::to_path_buf).unwrap_or_default() })
}

/// The .ccoutjob files in the project's folder, sorted by name.
pub(super) fn list(dir: Option<&Path>) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = dir.and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "ccoutjob")).collect();
    files.sort();
    files
}

fn stem(p: &Path) -> String {
    p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
}

/// The document tabs of the open Output Jobs in the project in `dir`; tabs of files that are gone
/// or belong to another project close.
pub(super) fn docs(dir: Option<&Path>) -> Vec<(String, DocKind, usize)> {
    state(|s| {
        s.open.retain(|p| p.is_file() && p.parent() == dir);
        s.open.iter().enumerate().map(|(i, p)| (stem(p), DocKind::Schematic, OUTJOB_DOC + i)).collect()
    })
}

/// Window > Close All Documents.
pub(super) fn close_all() {
    state(|s| s.open.clear());
}

/// What the last Run All or Generate wrote, for the Output Jobs panel too.
pub(super) fn log() -> Vec<String> {
    state(|s| s.log.clone())
}

/// The editor's grouping of an output, as Altium's OutJob editor: what the output is for.
pub(super) fn category(kind: &Kind) -> &'static str {
    match kind {
        Kind::Gerber(_) | Kind::NcDrill(_) | Kind::GerberJob(_) | Kind::FabNotes(_) | Kind::FabDrawingPdf | Kind::Ipc2581 | Kind::OdbPlusPlus => "Fabrication",
        Kind::PickAndPlace(_) | Kind::AssemblyPdf => "Assembly",
        Kind::SchematicPdf | Kind::Step => "Documentation",
        Kind::Bom(_) | Kind::Netlist(_) | Kind::Unsupported { .. } => "Report",
    }
}

const CATEGORIES: [&str; 4] = ["Fabrication", "Assembly", "Documentation", "Report"];

/// What a click in the editor asked for, done after it is drawn.
enum Act {
    Enable(String, bool),
    Run(Option<String>),
    /// Set the variant of one output ("Container/Output") or, with none, of the whole job.
    Variant(Option<String>, String),
}

/// A variant picker: `none` is the choice that names no variant. Returns the pick when it changes.
fn variant_combo(ui: &mut Ui, id: String, current: Option<&str>, none: &str, names: &[String]) -> Option<String> {
    let mut pick = None;
    egui::ComboBox::from_id_salt(id).selected_text(current.unwrap_or(none)).show_ui(ui, |ui| {
        if ui.selectable_label(current.is_none(), none).clicked() && current.is_some() {
            pick = Some(String::new());
        }
        for n in names {
            if ui.selectable_label(current == Some(n.as_str()), n).clicked() && current != Some(n.as_str()) {
                pick = Some(n.clone());
            }
        }
    });
    pick
}

impl Shell {
    /// Open `job` in its own document tab (or show its tab if it is open).
    pub(super) fn open_outjob(&mut self, job: PathBuf) {
        let i = state(|s| s.open.iter().position(|p| *p == job).unwrap_or_else(|| {
            s.open.push(job);
            s.open.len() - 1
        }));
        self.rebuild_docs();
        if let Some(d) = self.docs.iter().position(|d| d.index == OUTJOB_DOC + i) {
            self.active = d;
            self.home.active = false;
            self.tool = super::tools::Tool::Select;
        }
    }

    /// After File > New > Output Job from Template: open the job that was added.
    pub(super) fn opened_template(&mut self, result: &Value) {
        if let Some(job) = result["job"].as_str() {
            let dir = project_dir(self.session.path.as_deref()).unwrap_or_default();
            self.open_outjob(dir.join(job));
            self.messages.push(format!("  {job} is open: press Run All to write the files to Project Outputs"));
        }
    }

    /// The Output Job file of the active tab, if it is one.
    fn oj_active(&self) -> Option<PathBuf> {
        let d = self.docs.get(self.active).filter(|d| d.index >= OUTJOB_DOC)?;
        state(|s| s.open.get(d.index - OUTJOB_DOC).cloned())
    }

    /// Whether the tab at `i` is an Output Job.
    pub(super) fn oj_is(&self, i: usize) -> bool {
        self.docs.get(i).is_some_and(|d| d.index >= OUTJOB_DOC)
    }

    /// Close the Output Job tab at `i`; the file stays in the project.
    pub(super) fn oj_close(&mut self, i: usize) {
        if let Some(k) = self.docs.get(i).and_then(|d| d.index.checked_sub(OUTJOB_DOC)) {
            state(|s| (k < s.open.len()).then(|| s.open.remove(k)));
            self.rebuild_docs();
        }
    }

    /// Run `job` (None: the default job) for the chosen board; `only` names one container or output.
    pub(super) fn oj_run(&mut self, job: Option<&Path>, only: Option<&str>) {
        let (board, dir) = state(|s| {
            if s.dir.is_empty() {
                s.dir = super::prefs::get().output_dir;
            }
            (s.board, s.dir.clone())
        });
        let mut params = json!({"board": board.min(self.session.project.boards.len().saturating_sub(1)), "dir": dir});
        if let Some(p) = job {
            params["job"] = json!(p);
        }
        if let Some(o) = only {
            params["only"] = json!(o);
        }
        let log = match self.engine("outjob.run", params) {
            Some(v) => {
                super::gerber_doc::offer(&v);
                let mut log: Vec<String> = v.get("outputs").and_then(Value::as_array).into_iter().flatten().map(|o| {
                    let s = |k| o.get(k).and_then(Value::as_str).unwrap_or("");
                    let n = o.get("files").and_then(Value::as_array).map_or(0, Vec::len);
                    format!("{} / {}: {n} files in {}", s("container"), s("output"), s("path"))
                }).collect();
                log.extend(v.get("warnings").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(|w| format!("warning: {w}")));
                if log.is_empty() {
                    log.push("Nothing was written (every output is off)".into());
                }
                log
            }
            None => vec![self.messages.last().cloned().unwrap_or_default()],
        };
        state(|s| s.log = log);
    }

    /// The editor area of an Output Job tab. Returns false when the active tab is not one.
    pub(super) fn oj_canvas(&mut self, ui: &mut Ui) -> bool {
        let Some(path) = self.oj_active() else { return false };
        let t = solidcraft_theme::Tokens::get();
        let full = ui.available_rect_before_wrap();
        ui.painter().rect_filled(full, 0.0, t.file_background);
        // The editor sits in the part of the document area no panel covers.
        let area = super::docking::uncovered().map(|f| f.intersect(full)).filter(|r| r.width() > 300.0 && r.height() > 200.0).unwrap_or(full).shrink(8.0);
        ui.allocate_rect(full, egui::Sense::hover());
        let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(area));
        let job = std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| OutJob::parse(&t).map_err(|e| e.to_string()));
        let mut act = None;
        let variants: Vec<String> = self.session.project.variants.iter().map(|v| v.name.clone()).collect();
        egui::ScrollArea::vertical().id_salt("outjob-editor").auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.heading(stem(&path));
                ui.weak(path.display().to_string());
            });
            let job = match job {
                Ok(j) => j,
                Err(e) => {
                    ui.colored_label(t.error, format!("{} could not be read: {e}. Fix the file or add it again from File > New > Output Job from Template", path.display()));
                    return;
                }
            };
            ui.horizontal(|ui| {
                let boards: Vec<String> = self.session.project.boards.iter().map(|b| b.name.clone()).collect();
                state(|s| {
                    if s.dir.is_empty() {
                        s.dir = super::prefs::get().output_dir;
                    }
                    if boards.len() > 1 {
                        ui.label("Board");
                        egui::ComboBox::from_id_salt("outjob-board").selected_text(boards.get(s.board).cloned().unwrap_or_default()).show_ui(ui, |ui| {
                            for (i, b) in boards.iter().enumerate() {
                                ui.selectable_value(&mut s.board, i, b);
                            }
                        });
                    }
                    ui.label("Output folder");
                    ui.text_edit_singleline(&mut s.dir);
                });
                if !variants.is_empty() {
                    ui.label("Variant").on_hover_text("The variant the BOM, pick and place and assembly drawing build; an output can choose its own below");
                    if let Some(v) = variant_combo(ui, "outjob-variant".into(), job.variant.as_deref(), "[Active Variant]", &variants) {
                        act = Some(Act::Variant(None, v));
                    }
                }
                if ui.button("Run All").on_hover_text("Generate every container's enabled outputs").clicked() {
                    act = Some(Act::Run(None));
                }
            });
            if self.session.project.boards.is_empty() {
                ui.colored_label(t.error, "The project has no board to make outputs for: add one with File > New > PCB");
            }
            ui.separator();
            ui.columns(2, |cols| {
                for cat in CATEGORIES {
                    let of: Vec<_> = job.containers.iter().flat_map(|c| c.outputs.iter().map(move |o| (c, o))).filter(|(_, o)| category(&o.kind) == cat).collect();
                    if of.is_empty() {
                        continue;
                    }
                    cols[0].strong(format!("{cat} Outputs"));
                    for (c, o) in of {
                        cols[0].horizontal(|ui| {
                            let mut on = o.enabled;
                            if ui.checkbox(&mut on, &o.name).on_hover_text("Enabled: off skips this output when its container runs").changed() {
                                act = Some(Act::Enable(format!("{}/{}", c.name, o.name), on));
                            }
                            ui.weak(format!("{}  in {}", o.kind.id(), c.name));
                            if !variants.is_empty() && matches!(o.kind, Kind::Bom(_) | Kind::PickAndPlace(_) | Kind::AssemblyPdf | Kind::Ipc2581) {
                                let name = format!("{}/{}", c.name, o.name);
                                if let Some(v) = variant_combo(ui, format!("outjob-variant-{name}"), o.variant.as_deref(), "[Job Variant]", &variants) {
                                    act = Some(Act::Variant(Some(name), v));
                                }
                            }
                        });
                    }
                    cols[0].add_space(6.0);
                }
                cols[1].strong("Output Containers");
                for c in &job.containers {
                    let on = c.outputs.iter().filter(|o| o.enabled).count();
                    cols[1].group(|ui| {
                        ui.horizontal(|ui| {
                            ui.strong(&c.name);
                            if ui.button("Generate").on_hover_text(format!("Write {}'s enabled outputs", c.name)).clicked() {
                                act = Some(Act::Run(Some(c.name.clone())));
                            }
                        });
                        ui.weak(format!("{}{}", c.folder, if c.zip { "  (zipped)" } else { "" }));
                        ui.weak(format!("{on} of {} outputs enabled", c.outputs.len()));
                    });
                }
            });
            let log = log();
            if !log.is_empty() {
                ui.separator();
                ui.strong("Results");
                for l in &log {
                    ui.monospace(l);
                }
                super::gerber_doc::preview_buttons(ui);
            }
        });
        match act {
            Some(Act::Enable(output, on)) => {
                self.engine("outjob.enable", json!({"job": path, "output": output, "enabled": on}));
            }
            Some(Act::Run(only)) => self.oj_run(Some(&path), only.as_deref()),
            Some(Act::Variant(output, variant)) => {
                self.engine("outjob.set_variant", json!({"job": path, "output": output, "variant": variant}));
            }
            None => {}
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outjobs_are_listed_from_the_project_folder_and_their_tabs_close_with_the_file() {
        let dir = std::env::temp_dir().join(format!("cc-outjob-list-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for f in ["B.ccoutjob", "A.ccoutjob", "Main.ccsch"] {
            std::fs::write(dir.join(f), "").unwrap();
        }
        let files = list(project_dir(Some(&dir.join("P.ccprj"))).as_deref());
        let names: Vec<String> = files.iter().map(|p| stem(p)).collect();
        assert_eq!(names, ["A", "B"]);
        state(|s| s.open = vec![files[1].clone(), PathBuf::from("/elsewhere/C.ccoutjob")]);
        let tabs: Vec<(String, usize)> = docs(Some(&dir)).into_iter().map(|(n, _, i)| (n, i)).collect();
        assert_eq!(tabs, [("B".to_string(), OUTJOB_DOC)]);
        std::fs::remove_file(&files[1]).unwrap();
        assert!(docs(Some(&dir)).is_empty());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn outputs_are_grouped_as_altium_groups_them() {
        let job = OutJob::default_fab("p");
        let by: Vec<(&str, &str)> = job.containers.iter().flat_map(|c| c.outputs.iter()).map(|o| (o.name.as_str(), category(&o.kind))).collect();
        for (name, cat) in [("Gerber", "Fabrication"), ("Drill", "Fabrication"), ("Fab Drawing", "Fabrication"), ("Pick and Place", "Assembly"), ("Assembly Drawing", "Assembly"), ("Schematic", "Documentation"), ("Bill of Materials", "Report")] {
            assert!(by.contains(&(name, cat)), "{name} in {cat}: {by:?}");
        }
    }
}
