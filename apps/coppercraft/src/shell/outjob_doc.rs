//! Output Job files as documents, as in Altium: listed in the Projects tree (Settings > Output Job
//! Files), and opening one gives it a document tab whose body is the Output Job editor. The header
//! names the job and its fab and has Generate All; under it a readiness strip says whether the board
//! can be ordered (each check jumps to its problems). Outputs are listed by what they are for
//! (Fabrication, Assembly, Documentation, Report, Validation, Export) with a data source picker and
//! an Enabled box; double-click one (or Configure) to change its settings. The output containers sit
//! on the right as cards that say where their files go and how their last run went, and a wire runs
//! from each output to the container it writes into: point at either end (or select it) to light
//! up the pair, and drag an output's port onto another card to make it write there.

use super::dialog::{Part, Popup, Size, button, keep_focus, main_button};
use super::{DocKind, Shell, icons, jobs::Job, panels::PART_DOC};
use coppercraft_outjob::{Container, Kind, OutJob, Output};
use egui::{Align, Color32, Layout, RichText, Sense, Ui, vec2};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

mod canvas;
mod paint;
mod settings;
mod words;
use paint::*;
pub(super) use paint::{mark, primary, reveal, warn_icon};
use settings::*;
use words::*;
pub(super) use words::category;

/// Output Job tabs use indices from here up (above the part editor's), so nothing that reads
/// sheets or boards mistakes one for a document of the project.
pub(super) const OUTJOB_DOC: usize = PART_DOC + PART_DOC / 2;
const _: () = assert!(OUTJOB_DOC > PART_DOC);

/// Where the problems of a readiness check are listed when you click it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Go {
    Drc,
    Erc,
    Check,
}

/// One check of the readiness strip.
#[derive(Clone, Debug)]
struct Ready {
    label: String,
    ok: bool,
    go: Go,
}

/// What the last run wrote: each file (a zip counts once, with how many files are in it) and the warnings.
#[derive(Clone, Default)]
struct Done {
    files: Vec<(PathBuf, usize)>,
    warnings: Vec<String>,
    error: Option<String>,
}

/// One setting in the Configure window, as it is edited.
#[derive(Clone, Debug, PartialEq)]
enum Field {
    Bool(bool),
    Num(f64),
    Text(String),
    /// A list of numbers, typed comma separated.
    Nums(String),
    /// A list of names, typed comma separated.
    Words(String),
    Choice(String, &'static [&'static str]),
}

/// The open Configure window: which output, and its settings as they were and as edited.
struct Config {
    job: PathBuf,
    output: String,
    title: String,
    fields: Vec<(String, Field, Value)>,
    /// Opened by Gerber Setup: the Large dialog (NC Drill Setup and the Output Job's Configure are Medium).
    large: bool,
}

/// What a readiness check is of: the edit count, the board and the variant (empty for the base design).
type Checked = (u64, usize, String);

/// The open Output Job tabs, by file, and what the last run wrote.
struct State {
    open: Vec<PathBuf>,
    /// The name being typed for a new Custom output job.
    naming: Option<String>,
    board: usize,
    log: Vec<String>,
    done: Option<Done>,
    /// The readiness strip, and whether it is for a JLC job.
    ready: Option<((Checked, bool), Vec<Ready>)>,
    /// The check the readiness strip waits for, and what it is of.
    checking: Option<(Checked, Job<Value>)>,
    config: Option<Config>,
    /// The output picked in the table ("Container/Output"), for Properties.
    selected: Option<(PathBuf, String)>,
    /// The open Rename window: job, output ("Container/Output", or the container's name when the
    /// flag is set) and the name as typed.
    rename: Option<(PathBuf, String, String, bool)>,
    /// The container picked on the right, by name.
    focus: Option<(PathBuf, String)>,
    /// The container whose card or outputs the pointer was over last frame.
    hot: Option<usize>,
    /// Each container's last run: job, container, when (seconds since the epoch) and whether it worked.
    runs: Vec<(PathBuf, String, u64, bool)>,
    /// The board's Gerber layer names (`F_Cu`), for (edit count, board).
    layers: Option<((u64, usize), Vec<String>)>,
}

static STATE: Mutex<State> = Mutex::new(State { open: vec![], board: 0, log: vec![], done: None, ready: None, checking: None, config: None, naming: None, selected: None, rename: None, layers: None, focus: None, hot: None, runs: vec![] });

fn state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    f(&mut STATE.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Whether the readiness strip is still being worked out.
pub(super) fn checking() -> bool {
    state(|s| s.checking.is_some())
}

/// Drop what was worked out from the project as it was.
pub(super) fn forget() {
    state(|s| (s.ready, s.checking, s.layers) = (None, None, None));
}

/// The project's folder: beside its .ccprj (or the folder it was saved as).
pub(super) fn project_dir(path: Option<&Path>) -> Option<PathBuf> {
    path.map(|p| if p.is_dir() { p.to_path_buf() } else { p.parent().map(Path::to_path_buf).unwrap_or_default() })
}

/// The .ccoutjob files in the project's folder, sorted by name.
pub(super) fn list(dir: Option<&Path>) -> Vec<PathBuf> {
    // Panels ask every frame: read the folder again only when its modification time changes
    // (adding, removing or renaming a file changes it).
    type Listing = Option<(PathBuf, std::time::SystemTime, Vec<PathBuf>)>;
    static LAST: Mutex<Listing> = Mutex::new(None);
    let Some(d) = dir else { return vec![] };
    let stamp = std::fs::metadata(d).and_then(|m| m.modified()).ok();
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let (Some(t), Some((p, at, files))) = (stamp, last.as_ref())
        && p == d
        && *at == t
    {
        return files.clone();
    }
    let files = OutJob::files_in(d);
    *last = stamp.map(|t| (d.to_path_buf(), t, files.clone()));
    files
}

fn stem(p: &Path) -> String {
    p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
}

pub(super) fn oj_path(index: usize) -> Option<PathBuf> {
    state(|s| s.open.get(index.checked_sub(OUTJOB_DOC)?).map(|p| p.clone()))
}

/// The document tabs of the open Output Jobs in the project in `dir`; tabs of files that are gone
/// or belong to another project close.
pub(super) fn docs(dir: Option<&Path>) -> Vec<(String, DocKind, usize)> {
    state(|s| {
        s.open.retain(|p| p.is_file() && p.parent() == dir);
        s.open.iter().enumerate().map(|(i, p)| (stem(p), DocKind::Schematic, OUTJOB_DOC + i)).collect()
    })
}

/// What the last Run All or Generate wrote, for the Output Jobs panel too.
pub(super) fn log() -> Vec<String> {
    state(|s| s.log.clone())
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

    /// Dev hook (`outjob:<file>|<Container/Output>`): open the job and, when an output is named, its Configure window.
    pub(super) fn dev_outjob(&mut self, spec: &str) {
        let (file, output) = spec.split_once('|').map_or((spec, None), |(f, o)| (f, Some(o)));
        let path = PathBuf::from(file.trim());
        self.open_outjob(path.clone());
        let Some(output) = output.map(str::trim) else { return };
        let Some(job) = std::fs::read_to_string(&path).ok().and_then(|t| OutJob::parse(&t).ok()) else { return };
        let found = job.containers.iter().flat_map(|c| c.outputs.iter().map(move |o| (c, o))).find(|(c, o)| format!("{}/{}", c.name, o.name) == output);
        if let Some((_, o)) = found {
            let settings = serde_json::to_value(&o.kind).ok().map(|v| v["settings"].clone()).unwrap_or(Value::Null);
            let title = format!("{}: {}", o.name, kind_title(&o.kind));
            state(|s| s.config = Some(Config { job: path, output: output.into(), title, fields: fields(&settings), large: false }));
        }
    }

    /// Project > Output Jobs: open the project's first Output Job file in its tab, or add the default job
    /// when there is none.
    pub(super) fn show_output_jobs(&mut self) {
        match list(project_dir(self.session.path.as_deref()).as_deref()).into_iter().next() {
            Some(f) => self.open_outjob(f),
            None => self.new_outjob(),
        }
    }

    /// File > New > Output Job File: write the default job (fabrication zip, assembly, documentation)
    /// as `<project>.ccoutjob` beside the project, numbered if that name is taken, and open it.
    pub(super) fn new_outjob(&mut self) {
        let Some(dir) = project_dir(self.session.path.as_deref()) else {
            self.messages.push("Save the project first: an Output Job is a file in the project folder".into());
            return;
        };
        match OutJob::create_default_in(&dir, &self.session.project.name) {
            Ok(path) => {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.open_outjob(path);
                self.messages.push(format!("  {name} added to the project: press Generate All to write the files to Project Outputs"));
            }
            Err(e) => self.messages.push(format!("could not write the Output Job in {}: {e}", dir.display())),
        }
    }

    /// Output Job from Template > Custom: ask what to call it.
    pub(super) fn oj_ask_name(&mut self) {
        if project_dir(self.session.path.as_deref()).is_none() {
            self.messages.push("Save the project first: an Output Job is a file in the project folder".into());
            return;
        }
        state(|s| s.naming = Some("Custom".into()));
    }

    pub(super) fn oj_name_window(&mut self, ctx: &egui::Context) {
        let Some(mut name) = state(|s| s.naming.clone()) else { return };
        let t = solidcraft_theme::Tokens::get();
        let (mut ok, mut cancel) = (false, false);
        let shown = Popup { id: "outjob_custom", title: "Custom Output Job", subtitle: "", size: Size::Small }.show(ctx, |ui, part| match part {
            Part::Body => {
                ui.label("Name");
                let mut field = egui::TextEdit::singleline(&mut name).desired_width(f32::INFINITY).show(ui);
                keep_focus(ui, &field.response);
                // The offered name is selected, so typing replaces it.
                if field.response.gained_focus() {
                    let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(name.chars().count()));
                    field.state.cursor.set_char_range(Some(all));
                    field.state.store(ui.ctx(), field.response.id);
                }
                ui.label(RichText::new("A job for any fab: Gerbers, drill, BOM, pick and place and drawings. Change its outputs afterwards.").color(t.text_dim).size(t.font_small));
            }
            Part::Buttons => {
                ok |= main_button(ui, "Create", true).clicked();
                cancel |= button(ui, "Cancel").clicked();
            }
            Part::Status => {}
        });
        ok |= shown.enter;
        state(|s| s.naming = (!ok && !cancel && !shown.close).then(|| name.clone()));
        if ok && let Some(v) = self.engine("template.outjob.custom", json!({"name": name})) {
            self.opened_template(&v);
        }
    }

    /// Fabrication Outputs > Gerber Setup / NC Drill Setup: the settings of that output in the project's
    /// Output Job (added when missing), in the same Configure window the Output Job document uses.
    pub(super) fn output_setup(&mut self, kind: &str) {
        let Some(r) = self.engine("outjob.setup", json!({"kind": kind})) else { return };
        let (Some(job), Some(output)) = (r["job"].as_str(), r["output"].as_str()) else { return };
        let title = if kind == "gerber" { "Gerber Setup" } else { "NC Drill Setup" }.to_string();
        state(|s| s.config = Some(Config { job: PathBuf::from(job), output: output.to_string(), title, fields: fields(&r["settings"]), large: kind == "gerber" }));
    }

    /// After File > New > Output Job from Template: open the job that was added.
    pub(super) fn opened_template(&mut self, result: &Value) {
        if let Some(job) = result["job"].as_str() {
            let dir = project_dir(self.session.path.as_deref()).unwrap_or_default();
            self.open_outjob(dir.join(job));
            self.messages.push(format!("  {job} is open: press Generate All to write the files to Project Outputs"));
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

    /// Run `job` (None: the default job) for the chosen board into the project's output folder
    /// (Preferences > Outputs); `only` names one container or output.
    pub(super) fn oj_run(&mut self, job: Option<&Path>, only: Option<&str>) {
        let board = state(|s| s.board).min(self.session.project.boards.len().saturating_sub(1));
        let mut params = json!({"board": board});
        if let Some(p) = &self.session.path {
            params["dir"] = json!(super::prefs::output_dir(p));
        }
        if let Some(p) = job {
            params["job"] = json!(p);
        }
        if let Some(o) = only {
            params["only"] = json!(o);
        }
        let (job, only) = (job.map(Path::to_path_buf), only.map(String::from));
        self.engine_job("outjob.run", params, move |shell, v| shell.oj_run_done(job.as_deref(), only.as_deref(), v));
    }

    fn oj_run_done(&mut self, job: Option<&Path>, only: Option<&str>, result: Option<Value>) {
        let (log, done, wrote) = match result {
            Some(v) => {
                let mut log: Vec<String> = v.get("outputs").and_then(Value::as_array).into_iter().flatten().map(|o| {
                    let s = |k| o.get(k).and_then(Value::as_str).unwrap_or("");
                    let n = o.get("files").and_then(Value::as_array).map_or(0, Vec::len);
                    format!("{} / {}: {n} files in {}", s("container"), s("output"), s("path"))
                }).collect();
                log.extend(v.get("warnings").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(|w| format!("warning: {w}")));
                if log.is_empty() {
                    log.push("Nothing was written (every output is off)".into());
                }
                let (files, warnings) = written(&v);
                let mut wrote: Vec<String> = vec![];
                for c in v["outputs"].as_array().into_iter().flatten().filter_map(|o| o["container"].as_str()) {
                    if !wrote.iter().any(|w| w == c) {
                        wrote.push(c.into());
                    }
                }
                (log, Done { files, warnings, error: None }, wrote)
            }
            None => {
                let e = self.messages.last().cloned().unwrap_or_default();
                (vec![e.clone()], Done { error: Some(e), ..Done::default() }, vec![])
            }
        };
        // Each container's last run, for the badge on its card: the containers that wrote files
        // passed; on an error the one asked for (or, for the whole job, every one) failed.
        if let Some(job) = job {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
            let (names, ok): (Vec<String>, bool) = match &done.error {
                None => (wrote, true),
                Some(_) => match only {
                    Some(o) => (vec![o.split('/').next().unwrap_or(o).to_string()], false),
                    None => (std::fs::read_to_string(job).ok().and_then(|t| OutJob::parse(&t).ok()).map(|j| j.containers.into_iter().map(|c| c.name).collect()).unwrap_or_default(), false),
                },
            };
            state(|s| {
                for n in names {
                    s.runs.retain(|r| !(r.0 == job && r.1 == n));
                    s.runs.push((job.to_path_buf(), n, now, ok));
                }
            });
        }
        state(|s| (s.log, s.done) = (log, Some(done)));
    }

    /// Show the document of `kind` and `index` (a board or a sheet).
    fn oj_show_doc(&mut self, kind: DocKind, index: usize) {
        if let Some(d) = self.docs.iter().position(|d| d.kind == kind && d.index == index) {
            self.active = d;
            self.home.active = false;
        }
    }

    /// The readiness strip for `board` built as `variant`, worked out again only after an edit. The check can take
    /// seconds, so it runs in the background and the strip is empty until it is done.
    fn oj_readiness(&mut self, ctx: &egui::Context, board: usize, jlc: bool, variant: &str) -> Vec<Ready> {
        let of: Checked = (self.session.edits, board, variant.to_string());
        let key = (of.clone(), jlc);
        if let Some(r) = state(|s| s.ready.as_ref().filter(|(k, _)| *k == key).map(|(_, r)| r.clone())) {
            return r;
        }
        let check = state(|s| {
            if s.checking.as_ref().is_none_or(|(at, _)| *at != of) {
                let mut copy = self.session.clone();
                let ask = json!({"board": board, "variant": variant});
                s.checking = Some((of, Job::start("Check Design for Fabrication", ctx, move |_| copy.run("design.check", ask).unwrap_or(Value::Null))));
            }
            let done = s.checking.as_mut().and_then(|(_, job)| job.poll_done())?;
            s.checking = None;
            Some(done.unwrap_or(Value::Null))
        });
        let Some(check) = check else { return vec![] };
        let lcsc: Option<Vec<String>> = jlc.then(|| {
            let mut l: Vec<String> = self.session.project.boards.get(board).into_iter().flat_map(|b| b.components.iter()).filter(|c| !c.designator.starts_with("FID") && coppercraft_model::param(&c.params, "LCSC").unwrap_or("").trim().is_empty()).map(|c| c.designator.clone()).collect();
            l.sort();
            l
        });
        let r = readiness(&check, lcsc.as_deref());
        state(|s| s.ready = Some((key, r.clone())));
        r
    }


    /// Edit > Undo and Redo with an Output Job tab active: its own file's last change.
    pub(super) fn oj_undo(&mut self, redo: bool) {
        if let Some(path) = self.oj_active() {
            self.engine(if redo { "outjob.redo" } else { "outjob.undo" }, json!({"job": path}));
        }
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
    fn outputs_are_grouped_as_altium_groups_them_with_a_source_and_no_raw_ids() {
        let job = OutJob::default_fab("p");
        let by: Vec<(&str, &str)> = job.containers.iter().flat_map(|c| c.outputs.iter()).map(|o| (o.name.as_str(), category(&o.kind))).collect();
        for (name, cat) in [("Gerber", "Fabrication"), ("Drill", "Fabrication"), ("Fab Drawing", "Fabrication"), ("Pick and Place", "Assembly"), ("Assembly Drawing", "Assembly"), ("Schematic", "Documentation"), ("Bill of Materials", "Report")] {
            assert!(by.contains(&(name, cat)), "{name} in {cat}: {by:?}");
        }
        for o in job.containers.iter().flat_map(|c| &c.outputs) {
            assert!(!kind_title(&o.kind).contains('_'), "{}", kind_title(&o.kind));
            assert!(CATEGORIES.contains(&category(&o.kind)), "{}", o.name);
        }
        assert!(!Kind::SchematicPdf(Some(Default::default())).from_board() && Kind::Step.from_board());
        assert_eq!(category(&Kind::Step), "Export");
        assert!(add_choices("Export").any(|c| *c == ("STEP 3D Model", Some("step"))));
        let fab = &job.containers[0];
        assert_eq!(destination(fab, "Project Outputs", "LED Board", "LED", ""), format!("Project Outputs/Fab/LED_Board-{}.zip", coppercraft_outjob::today()));
    }

    #[test]
    fn a_release_offers_only_outputs_that_can_be_made() {
        let offered = || ["Fabrication", "Assembly", "Documentation", "Report", "Validation", "Export"].map(|c| add_choices(c).map(|c| c.1).collect::<Vec<_>>());
        let all = offered();
        assert_eq!(all.iter().flatten().filter(|k| k.is_none()).count(), 6);
        let _view = crate::shell::soon::release_view::set();
        let made = all.map(|c| c.into_iter().filter(Option::is_some).collect::<Vec<_>>());
        assert_eq!(offered(), made);
        assert!(made.iter().all(|c| !c.is_empty()));
    }

    #[test]
    fn a_variant_picker_that_names_none_says_which_is_built() {
        let mut job = OutJob::default_fab("p");
        let bom = |j: &OutJob| j.containers.iter().flat_map(|c| &c.outputs).find(|o| matches!(o.kind, Kind::Bom(_))).unwrap().clone();
        let o = bom(&job);
        assert_eq!(follows(&job, None, Some("Lite")), "[Current Variant] (Lite)");
        assert_eq!(follows(&job, Some(&o), None), "[Current Variant] (base design)");
        job.variant = Some("Full".into());
        assert_eq!(follows(&job, Some(&o), Some("Lite")), "[Job Variant] (Full)");
        assert_eq!(follows(&job, None, Some("Lite")), "[Current Variant] (Lite)", "what the choice would mean");
        job.variant = Some(String::new());
        assert_eq!(follows(&job, Some(&o), Some("Lite")), "[Job Variant] (base design)");
        assert_eq!(destination(&coppercraft_outjob::Container { folder: "{variant}".into(), ..job.containers[0].clone() }, "O", "p", "b", job.builds(None, Some("Lite")).unwrap_or("")), "O/.zip");
    }

    #[test]
    fn the_readiness_strip_names_what_stops_an_order() {
        let check = json!({"checks": [
            {"name": "drc", "count": 0, "details": []},
            {"name": "erc", "count": 2, "details": [{"message": "a"}, {"message": "b"}]},
            {"name": "unrouted", "count": 1, "details": ["GND"]},
            {"name": "mpn", "count": 0, "details": []},
        ]});
        let r = readiness(&check, Some(&["J1".to_string()]));
        let labels: Vec<(&str, bool)> = r.iter().map(|r| (r.label.as_str(), r.ok)).collect();
        assert_eq!(labels, [("DRC clean", true), ("2 ERC errors", false), ("1 connection unrouted", false), ("Every part has an MPN", true), ("1 part without an LCSC number: J1", false)]);
        assert_eq!(r[1].go, Go::Erc);
        assert_eq!(readiness(&check, None).len(), 4, "no LCSC check for a job that is not for JLCPCB");
    }

    #[test]
    fn results_list_each_file_once_and_a_zip_as_one_file() {
        let v = json!({"outputs": [
            {"container": "Fab", "output": "Gerber", "path": "/p/Project Outputs/Fab/x.zip", "files": ["a.gtl", "a.gbl"]},
            {"container": "Fab", "output": "Drill", "path": "/p/Project Outputs/Fab/x.zip", "files": ["a.drl"]},
            {"container": "Asm", "output": "BOM", "path": "/p/Project Outputs/Asm", "files": ["bom.csv"]},
        ], "warnings": ["J1 has no LCSC number", "J1 has no LCSC number"]});
        let (files, warnings) = written(&v);
        assert_eq!(files, [(PathBuf::from("/p/Project Outputs/Fab/x.zip"), 3), (PathBuf::from("/p/Project Outputs/Asm/bom.csv"), 0)]);
        assert_eq!(warnings, ["J1 has no LCSC number"]);
    }

    #[test]
    fn configure_edits_only_the_settings_that_changed() {
        let settings = json!({"units": "mm", "jlcpcb": true, "file": "", "columns": ["Designator", "Mid X"], "mask_expansion_mm": 0.05, "mechanical": null});
        let mut f = fields(&settings);
        assert!(changed(&f).is_empty(), "{:?}", changed(&f));
        assert_eq!(setting_label("mask_expansion_mm"), "Mask expansion (mm)");
        for (k, field, _) in f.iter_mut() {
            match (k.as_str(), field) {
                ("units", Field::Choice(s, c)) => {
                    assert_eq!(*c, ["mm", "mil"]);
                    *s = "mil".into();
                }
                ("columns", Field::Words(s)) => *s = "Designator, Layer".into(),
                _ => {}
            }
        }
        let c = changed(&f);
        assert_eq!(Value::Object(c), json!({"units": "mil", "columns": ["Designator", "Layer"]}));
    }
}
