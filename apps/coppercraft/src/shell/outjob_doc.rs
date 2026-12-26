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

/// The editor's grouping of an output, as Altium's OutJob editor: what the output is for.
pub(super) fn category(kind: &Kind) -> &'static str {
    kind.category()
}

const CATEGORIES: [&str; 6] = ["Fabrication", "Assembly", "Documentation", "Report", "Validation", "Export"];

/// The outputs "Add New ... Output" offers in a category, as Altium's menu: the name, and the kind
/// id `outjob.output.add` takes, or None for one not built yet (shown with a Soon badge, or not at all in a release).
fn add_choices(category: &str) -> impl Iterator<Item = &'static (&'static str, Option<&'static str>)> {
    let all: &[(&str, Option<&str>)] = match category {
        "Fabrication" => &[("Gerber Files", Some("gerber")), ("NC Drill Files", Some("nc_drill")), ("Gerber X2 Job File", Some("gerber_job")), ("Fabrication Notes", Some("fab_notes")), ("Fabrication Drawing", Some("fab_drawing_pdf")), ("IPC-2581 File", Some("ipc2581")), ("ODB++ Files", None)],
        "Assembly" => &[("Pick and Place Files", Some("pick_and_place")), ("Assembly Drawing", Some("assembly_pdf"))],
        "Documentation" => &[("Schematic Prints", Some("schematic_pdf")), ("PCB Prints", None), ("3D PDF", None)],
        "Report" => &[("Bill of Materials", Some("bom")), ("Netlist", Some("netlist")), ("Net Length Report", None)],
        "Validation" => &[("Design Rules Check", Some("drc_report")), ("Electrical Rules Check", Some("erc_report")), ("Design Check", Some("design_check"))],
        "Export" => &[("STEP 3D Model", Some("step")), ("Parasolid", None), ("Simulation Netlist", None)],
        _ => &[],
    };
    all.iter().filter(|c| c.1.is_some() || super::soon::shown())
}

/// What an output is, in words (the raw id stays in its tooltip).
fn kind_title(kind: &Kind) -> String {
    match kind {
        Kind::Gerber(_) => "Gerber files".into(),
        Kind::NcDrill(_) => "NC drill files".into(),
        Kind::GerberJob(_) => "Gerber X2 job file".into(),
        Kind::FabNotes(_) => "Fabrication notes".into(),
        Kind::FabDrawingPdf => "Fabrication drawing (PDF)".into(),
        Kind::Ipc2581 => "IPC-2581 file".into(),
        Kind::OdbPlusPlus => "ODB++ files".into(),
        Kind::PickAndPlace(_) => "Pick and place file".into(),
        Kind::AssemblyPdf => "Assembly drawing (PDF)".into(),
        Kind::SchematicPdf(_) => "Schematic prints (PDF)".into(),
        Kind::Step => "3D model (STEP)".into(),
        Kind::Bom(_) => "Bill of materials".into(),
        Kind::Netlist(_) => "Netlist".into(),
        Kind::DrcReport => "Design rule check report (HTML)".into(),
        Kind::ErcReport => "Electrical rule check report (HTML)".into(),
        Kind::DesignCheck => "Design check report (HTML)".into(),
        Kind::Unsupported { type_name } => format!("{type_name} (CopperCraft cannot make this yet)"),
    }
}

/// The painted icon of an output.
fn kind_icon(kind: &Kind) -> &'static str {
    match kind {
        Kind::Gerber(_) | Kind::Ipc2581 | Kind::OdbPlusPlus => "board",
        Kind::NcDrill(_) => "via",
        Kind::GerberJob(_) => "job",
        Kind::FabNotes(_) => "notes",
        Kind::FabDrawingPdf => "dimension",
        Kind::PickAndPlace(_) => "part",
        Kind::AssemblyPdf => "drawing",
        Kind::SchematicPdf(_) => "schematic",
        Kind::Step => "polygon",
        Kind::Bom(_) => "table",
        Kind::Netlist(_) => "net",
        Kind::DrcReport => "route",
        Kind::ErcReport => "wire",
        Kind::DesignCheck => "job",
        Kind::Unsupported { .. } => "select",
    }
}

/// The painted icon of a written file, by its extension.
fn file_icon(p: &Path) -> &'static str {
    match p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).as_deref() {
        Some("zip") => "board",
        Some("pdf") => "drawing",
        Some("csv" | "xlsx" | "tsv") => "table",
        Some("drl" | "txt") if p.to_string_lossy().contains("drill") => "via",
        Some("step" | "stp") => "polygon",
        Some("xml" | "cvg") => "board",
        Some("html" | "htm") => "job",
        _ => "text",
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// "J1, R3 and 2 more", for the first of `count` names.
fn names(list: &[String], count: usize) -> String {
    let shown: Vec<&str> = list.iter().take(4).map(String::as_str).collect();
    let more = count.saturating_sub(4);
    if more > 0 { format!("{} and {more} more", shown.join(", ")) } else { shown.join(", ") }
}

/// The readiness strip from `design.check`'s result; `lcsc` lists the parts without an LCSC number
/// when the job is for JLCPCB.
fn readiness(check: &Value, lcsc: Option<&[String]>) -> Vec<Ready> {
    let by = |n: &str| check["checks"].as_array().into_iter().flatten().find(|c| c["name"] == n).cloned().unwrap_or(Value::Null);
    let count = |c: &Value| c["count"].as_u64().unwrap_or(0) as usize;
    let mut out = vec![];
    let drc = by("drc");
    out.push(Ready { label: if count(&drc) == 0 { "DRC clean".into() } else { plural(count(&drc), "DRC violation", "DRC violations") }, ok: count(&drc) == 0, go: Go::Drc });
    let erc = by("erc");
    out.push(Ready { label: if count(&erc) == 0 { "ERC clean".into() } else { plural(count(&erc), "ERC error", "ERC errors") }, ok: count(&erc) == 0, go: Go::Erc });
    let un = by("unrouted");
    out.push(Ready { label: if count(&un) == 0 { "All nets routed".into() } else { format!("{} unrouted", plural(count(&un), "connection", "connections")) }, ok: count(&un) == 0, go: Go::Drc });
    let mpn = by("mpn");
    let missing = count(&mpn);
    let mpn: Vec<String> = mpn["details"].as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect();
    out.push(Ready { label: if missing == 0 { "Every part has an MPN".into() } else { format!("{} without an MPN: {}", plural(missing, "part", "parts"), names(&mpn, missing)) }, ok: missing == 0, go: Go::Check });
    if let Some(l) = lcsc {
        out.push(Ready { label: if l.is_empty() { "Every part has an LCSC number".into() } else { format!("{} without an LCSC number: {}", plural(l.len(), "part", "parts"), names(l, l.len())) }, ok: l.is_empty(), go: Go::Check });
    }
    out
}

/// The files a run wrote (a zip once, with its file count) and its warnings, from `outjob.run`'s result.
fn written(v: &Value) -> (Vec<(PathBuf, usize)>, Vec<String>) {
    let mut files: Vec<(PathBuf, usize)> = vec![];
    for o in v["outputs"].as_array().into_iter().flatten() {
        let path = PathBuf::from(o["path"].as_str().unwrap_or(""));
        let inside: Vec<&str> = o["files"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        if path.extension().is_some_and(|e| e == "zip") {
            match files.iter_mut().find(|f| f.0 == path) {
                Some(f) => f.1 += inside.len(),
                None => files.push((path, inside.len())),
            }
        } else {
            for f in inside {
                let p = path.join(f);
                if !files.iter().any(|x| x.0 == p) {
                    files.push((p, 0));
                }
            }
        }
    }
    let mut warnings: Vec<String> = vec![];
    for w in v["warnings"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        if !warnings.iter().any(|x| x == w) {
            warnings.push(w.to_string());
        }
    }
    (files, warnings)
}

/// A file name template with the job's names filled in, as the run fills them.
fn expand(t: &str, project: &str, board: &str, variant: &str) -> String {
    let clean = |s: &str| -> String { s.chars().map(|c| if c.is_alphanumeric() || "-_.".contains(c) { c } else { '_' }).collect() };
    t.replace("{project}", &clean(project)).replace("{board}", &clean(board)).replace("{variant}", &clean(variant)).replace("{date}", &coppercraft_outjob::today())
}

/// Where a container's files go, in plain words: "Project Outputs/Fab/LED-2026-12-20.zip".
fn destination(c: &Container, outputs: &str, project: &str, board: &str, variant: &str) -> String {
    format!("{outputs}/{}{}", expand(&c.folder, project, board, variant), if c.zip { ".zip" } else { "/" })
}

/// A setting's name in words: "mask_expansion_mm" is "Mask expansion (mm)".
fn setting_label(key: &str) -> String {
    let named = match key {
        "include_hover_notes" => "Include component parameters and net information (hover notes)",
        "include_bookmarks" => "Include bookmarks (sheets, parts and nets)",
        "stem" => "File name stem",
        "file" => "File name",
        "layers" => "Layers",
        "exclude" => "Leave out layers",
        "mechanical" => "Mechanical layers",
        "jlcpcb" => "JLCPCB layout",
        "group" => "Group identical parts",
        "group_by" => "Group by",
        "include_not_fitted" => "List parts not fitted",
        "sort" => "Sort by (Column, Column desc)",
        "units" => "Units",
        "format" => "Format",
        "columns" => "Columns",
        _ => "",
    };
    if !named.is_empty() {
        return named.into();
    }
    let (base, unit) = key.strip_suffix("_mm").map_or((key, ""), |b| (b, " (mm)"));
    let mut s = base.replace('_', " ");
    if let Some(f) = s.get(..1) {
        s = f.to_uppercase() + &s[1..];
    }
    s + unit
}

/// The fields of the Configure window for an output's settings (as `outjob.output.set` takes them).
fn fields(settings: &Value) -> Vec<(String, Field, Value)> {
    let list = |a: &[Value]| a.iter().map(|v| v.as_str().map(String::from).unwrap_or_else(|| v.to_string())).collect::<Vec<_>>().join(", ");
    settings.as_object().into_iter().flatten().map(|(k, v)| {
        let f = match (k.as_str(), v) {
            ("units", Value::String(s)) => Field::Choice(s.clone(), &["mm", "mil"]),
            ("format", Value::String(s)) => Field::Choice(s.clone(), &["csv", "xlsx", "pdf", "tsv", "html"]),
            (_, Value::Bool(b)) => Field::Bool(*b),
            (_, Value::Number(n)) => Field::Num(n.as_f64().unwrap_or(0.0)),
            ("mechanical", Value::Null) => Field::Nums(String::new()),
            (_, Value::Array(a)) if !a.is_empty() && a.iter().all(Value::is_number) || k == "mechanical" => Field::Nums(list(a)),
            (_, Value::Array(a)) => Field::Words(list(a)),
            (_, Value::String(s)) => Field::Text(s.clone()),
            (_, other) => Field::Text(other.to_string()),
        };
        (k.clone(), f, v.clone())
    }).collect()
}

/// The value a field sends to `outjob.output.set`.
fn field_value(f: &Field) -> Value {
    let parts = |s: &str| s.split(',').map(str::trim).filter(|x| !x.is_empty()).map(String::from).collect::<Vec<_>>();
    match f {
        Field::Bool(b) => json!(b),
        Field::Num(n) => json!(n),
        Field::Text(s) | Field::Choice(s, _) => json!(s),
        Field::Nums(s) => json!(parts(s).iter().filter_map(|x| x.parse::<i64>().ok()).collect::<Vec<_>>()),
        Field::Words(s) => json!(parts(s)),
    }
}

/// The settings that changed, for one `outjob.output.set`.
fn changed(fields: &[(String, Field, Value)]) -> serde_json::Map<String, Value> {
    fields.iter().filter_map(|(k, f, was)| {
        let now = field_value(f);
        let same = now == *was || (was.is_null() && now == json!([])) || (now.is_f64() && was.as_f64() == now.as_f64());
        (!same).then(|| (k.clone(), now))
    }).collect()
}

/// One setting edited in place in Properties; returns the new value once an edit is finished (a
/// drag let go, a field left), so each change is one `outjob.output.set` and one undo step.
/// `layers` are the board's layer names for the layer pickers.
fn prop_edit(ui: &mut Ui, salt: &str, key: &str, f: &Field, layers: &[String]) -> Option<Value> {
    let id = egui::Id::unique(("oj-prop", salt, key));
    match f {
        Field::Bool(b) => {
            let mut v = *b;
            ui.checkbox(&mut v, "").changed().then(|| json!(v))
        }
        Field::Num(n) => {
            let mut v = ui.data(|d| d.get_temp::<f64>(id)).unwrap_or(*n);
            let mut d = egui::DragValue::new(&mut v).speed(0.01).max_decimals(3);
            if key.ends_with("_mm") {
                d = d.suffix(" mm");
            }
            let r = ui.add(d);
            if r.changed() {
                ui.data_mut(|d| d.insert_temp(id, v));
            }
            let busy = r.dragged() || r.has_focus();
            let pending = ui.data(|d| d.get_temp::<f64>(id));
            match pending {
                Some(p) if !busy => {
                    ui.data_mut(|d| d.remove::<f64>(id));
                    (p != *n).then(|| json!(p))
                }
                _ => None,
            }
        }
        Field::Choice(s, choices) => {
            let mut pick = None;
            egui::ComboBox::from_id_salt(id).selected_text(s.as_str()).show_ui(ui, |ui| {
                for c in choices.iter() {
                    if ui.selectable_label(s.as_str() == *c, *c).clicked() && s.as_str() != *c {
                        pick = Some(json!(c));
                    }
                }
            });
            pick
        }
        Field::Words(s) if key == "layers" || key == "exclude" => {
            let chosen: Vec<String> = s.split(',').map(str::trim).filter(|x| !x.is_empty()).map(String::from).collect();
            let shown = if chosen.is_empty() { if key == "layers" { "All layers".to_string() } else { "None".to_string() } } else { chosen.join(", ") };
            let mut out = None;
            egui::ComboBox::from_id_salt(id).selected_text(shown).width(150.0).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show_ui(ui, |ui| {
                if layers.is_empty() {
                    ui.label("The board has no layers to plot yet");
                }
                for l in layers {
                    let mut on = chosen.contains(l);
                    if ui.checkbox(&mut on, l.as_str()).changed() {
                        let mut next = chosen.clone();
                        if on {
                            next.push(l.clone());
                        } else {
                            next.retain(|x| x != l);
                        }
                        out = Some(json!(next));
                    }
                }
            });
            out
        }
        Field::Text(s) | Field::Nums(s) | Field::Words(s) => {
            let mut text = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| s.clone());
            let hint = if matches!(f, Field::Text(_)) { "default" } else { "comma separated" };
            let r = ui.add(egui::TextEdit::singleline(&mut text).desired_width(150.0).hint_text(hint));
            if r.changed() {
                ui.data_mut(|d| d.insert_temp(id, text.clone()));
            }
            if r.lost_focus() {
                ui.data_mut(|d| d.remove::<String>(id));
                let now = match f {
                    Field::Nums(_) => Field::Nums(text),
                    Field::Words(_) => Field::Words(text),
                    _ => Field::Text(text),
                };
                return (now != *f).then(|| field_value(&now));
            }
            None
        }
    }
}

/// The layer names of a board's Gerber files: the part of each file name after its last '-'.
fn gerber_layers(board: &coppercraft_model::pcb::Board) -> Vec<String> {
    coppercraft_gerber::render(board, &coppercraft_gerber::Options::default())
        .into_iter()
        .filter(|(n, _)| n.ends_with(".gbr"))
        .map(|(n, _)| {
            let base = n.rsplit_once('.').map_or(n.as_str(), |x| x.0);
            base.rsplit_once('-').map_or(base, |x| x.1).to_string()
        })
        .collect()
}

fn human_size(n: u64) -> String {
    match n {
        0..1024 => format!("{n} B"),
        1024..1_048_576 => format!("{:.1} KB", n as f64 / 1024.0),
        _ => format!("{:.1} MB", n as f64 / 1_048_576.0),
    }
}

/// Open a file or folder with the system's app for it.
fn open_path(p: &Path) {
    let _ = super::dialog::launch(p);
}

/// Show a file in Finder (Explorer, or its folder elsewhere).
pub(super) fn reveal(p: &Path) {
    if super::dialog::automated() {
        return super::dialog::note(format!("would show {}", p.display()));
    }
    let _ = if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg("-R").arg(p).spawn()
    } else if cfg!(windows) {
        std::process::Command::new("explorer").arg(format!("/select,{}", p.display())).spawn()
    } else {
        std::process::Command::new("xdg-open").arg(p.parent().unwrap_or(p)).spawn()
    };
}

/// What a click in the editor asked for, done after it is drawn.
enum Act {
    Enable(String, bool),
    Run(Option<String>),
    /// Set the variant of one output ("Container/Output") or, with none, of the whole job.
    Variant(Option<String>, String),
    Configure(String),
    Go(Go),
    Preview(PathBuf),
    /// Add an output of this kind id.
    Add(String),
    /// Move an output up (-1) or down (1).
    Move(String, i64),
    Delete(String),
    /// Make an output write into another container.
    Link(String, String),
    /// Make an output from another board (None: the job's board).
    Source(String, Option<String>),
    /// Add a container of this kind (folder, zip).
    AddContainer(&'static str),
    /// Make a container write a zip (true) or a folder.
    Zip(String, bool),
    DeleteContainer(String),
}

/// An output's port being dragged onto a container card: the output ("Container/Output").
struct LinkDrag(String);

/// A folder (or, with `zip`, a zipped folder) drawn in `r`, as a container's icon.
fn container_icon(ui: &Ui, r: egui::Rect, zip: bool, ink: Color32) {
    let p = ui.painter();
    let st = egui::Stroke::new(1.4, ink);
    let r = r.shrink(1.5);
    let tab = egui::Rect::from_min_size(r.min, vec2(r.width() * 0.42, r.height() * 0.22));
    p.rect_stroke(tab, 1.5, st, egui::StrokeKind::Inside);
    let body = egui::Rect::from_min_max(egui::pos2(r.left(), tab.bottom() - 1.0), r.max);
    p.rect_stroke(body, 2.0, st, egui::StrokeKind::Inside);
    if zip {
        let x = body.center().x;
        let mut y = body.top() + 2.5;
        while y < body.bottom() - 3.0 {
            p.line_segment([egui::pos2(x - 2.0, y), egui::pos2(x + 2.0, y)], st);
            y += 3.0;
        }
    }
}

/// A small coloured pill with `text`, as a run's Passed or Failed badge.
fn badge(ui: &mut Ui, text: &str, ink: Color32, fill: Color32) {
    egui::Frame::NONE.fill(fill).corner_radius(8.0).inner_margin(egui::Margin::symmetric(7, 1)).show(ui, |ui| {
        ui.label(RichText::new(text).size(11.0).strong().color(ink));
    });
}

/// A wire from an output's port at `a` to its container's port at `b`.
fn wire(ui: &Ui, a: egui::Pos2, b: egui::Pos2, stroke: egui::Stroke) {
    let k = ((b.x - a.x) * 0.5).max(24.0);
    let pts = [a, a + vec2(k, 0.0), b - vec2(k, 0.0), b];
    ui.painter().add(egui::epaint::CubicBezierShape::from_points_stroke(pts, false, Color32::TRANSPARENT, stroke));
}

fn faded(c: Color32, a: f32) -> Color32 {
    c.gamma_multiply(a)
}

/// How a variant picker says the base design, as Altium does.
const BASE: &str = "[No Variations]";

/// What a picker says when it names no variant, with the one that means now: the project's current
/// one, or for an output the one its job names.
fn follows(job: &OutJob, output: Option<&Output>, active: Option<&str>) -> String {
    let whose = if output.is_some() && job.variant.is_some() { "[Job Variant]" } else { "[Current Variant]" };
    let v = if output.is_some() { job.builds(None, active) } else { active };
    format!("{whose} ({})", v.unwrap_or("base design"))
}

/// The picker of the variant `output`, or with none the whole job, builds: what it says is what is
/// built. One the project does not have is in red. Returns the pick when it changes.
fn variant_combo(ui: &mut Ui, id: String, width: f32, job: &OutJob, output: Option<&Output>, active: Option<&str>, names: &[String]) -> Option<String> {
    let own = output.map_or(job.variant.as_deref(), |o| o.variant.as_deref());
    let none = follows(job, output, active);
    let missing = job.builds(output, active).filter(|v| !names.iter().any(|n| n == v));
    let says = match own {
        Some("") => BASE,
        Some(n) => n,
        None => &none,
    };
    let text = RichText::new(says);
    let text = if missing.is_some() { text.color(solidcraft_theme::Tokens::get().error) } else { text };
    let mut pick = None;
    let combo = egui::ComboBox::from_id_salt(id).width(width).truncate().selected_text(text).show_ui(ui, |ui| {
        let choices = [(None, none.as_str()), (Some(""), BASE)].into_iter().chain(names.iter().map(|n| (Some(n.as_str()), n.as_str())));
        for (value, label) in choices {
            if ui.selectable_label(own == value, label).clicked() && own != value {
                pick = Some(value.map_or(String::new(), |_| label.to_string()));
            }
        }
    });
    combo.response.on_hover_text(missing.map_or_else(|| says.to_string(), |v| format!("The project has no variant {v}: it was renamed or removed. Choose another, because the job does not run without it")));
    pick
}

/// A tick or a cross in a circle, `d` across, centred in `r`.
pub(super) fn mark(ui: &Ui, r: egui::Rect, ok: bool) {
    let t = solidcraft_theme::Tokens::get();
    let c = if ok { t.form_success } else { t.error };
    let p = ui.painter();
    let o = r.center();
    let s = r.width().min(r.height()) / 2.0;
    p.circle_filled(o, s, c);
    let st = egui::Stroke::new(1.6, Color32::WHITE);
    if ok {
        p.line_segment([o + vec2(-0.45 * s, 0.0), o + vec2(-0.1 * s, 0.38 * s)], st);
        p.line_segment([o + vec2(-0.1 * s, 0.38 * s), o + vec2(0.5 * s, -0.36 * s)], st);
    } else {
        p.line_segment([o + vec2(-0.38 * s, -0.38 * s), o + vec2(0.38 * s, 0.38 * s)], st);
        p.line_segment([o + vec2(0.38 * s, -0.38 * s), o + vec2(-0.38 * s, 0.38 * s)], st);
    }
}

/// A warning triangle filling `r`.
pub(super) fn warn_icon(ui: &Ui, r: egui::Rect) {
    let t = solidcraft_theme::Tokens::get();
    let p = ui.painter();
    let (a, b, c) = (egui::pos2(r.center().x, r.top() + 1.0), egui::pos2(r.right(), r.bottom() - 1.0), egui::pos2(r.left(), r.bottom() - 1.0));
    p.add(egui::Shape::convex_polygon(vec![a, b, c], t.warning, egui::Stroke::NONE));
    let ink = egui::Stroke::new(1.5, Color32::BLACK);
    p.line_segment([egui::pos2(a.x, r.top() + r.height() * 0.38), egui::pos2(a.x, r.top() + r.height() * 0.68)], ink);
    p.circle_filled(egui::pos2(a.x, r.top() + r.height() * 0.8), 0.9, Color32::BLACK);
}

/// A cell of fixed width in a table row.
fn cell<R>(ui: &mut Ui, w: f32, h: f32, f: impl FnOnce(&mut Ui) -> R) -> R {
    ui.allocate_ui_with_layout(vec2(w, h), Layout::left_to_right(Align::Center), |ui| {
        ui.set_min_size(vec2(w, h));
        f(ui)
    }).inner
}

/// The colour of container `i`, shown as a dot on its outputs and on its card.
fn container_colour(i: usize) -> Color32 {
    let t = solidcraft_theme::Tokens::get();
    [t.accent, t.form_success, t.warning, t.mesh_accent, t.render_accent][i % 5]
}

fn dot(ui: &mut Ui, c: Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
    ui.painter().circle_filled(r.center(), 4.0, c);
}

pub(super) fn primary(ui: &mut Ui, text: &str, size: egui::Vec2) -> egui::Response {
    let t = solidcraft_theme::Tokens::get();
    ui.add(egui::Button::new(RichText::new(text).strong().color(t.on_accent)).fill(t.accent).min_size(size))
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

    /// The editor area of an Output Job tab. Returns false when the active tab is not one.
    pub(super) fn oj_canvas(&mut self, ui: &mut Ui) -> bool {
        let Some(path) = self.oj_active() else { return false };
        let t = solidcraft_theme::Tokens::get();
        let full = ui.available_rect_before_wrap();
        ui.painter().rect_filled(full, 0.0, t.file_background);
        // The editor sits in the part of the document area no panel covers.
        let area = super::docking::uncovered().map(|f| f.intersect(full)).filter(|r| r.width() > 300.0 && r.height() > 200.0).unwrap_or(full).shrink(t.space_16);
        ui.allocate_rect(full, Sense::hover());
        let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(area));
        let job = match std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| OutJob::parse(&t).map_err(|e| e.to_string())) {
            Ok(j) => j,
            Err(e) => {
                ui.colored_label(t.error, format!("{} could not be read: {e}. Fix the file or add it again from File > New > Output Job from Template", path.display()));
                return true;
            }
        };
        let mut act = None;
        let variants: Vec<String> = self.session.project.variants.iter().map(|v| v.name.clone()).collect();
        let active = self.session.project.active_variant().map(|v| v.name.clone());
        // With no variants there is nothing to choose, unless the job still names one that is gone.
        let choose = !variants.is_empty() || job.variant.iter().chain(job.containers.iter().flat_map(|c| &c.outputs).filter_map(|o| o.variant.as_ref())).any(|v| !v.is_empty());
        let boards: Vec<String> = self.session.project.boards.iter().map(|b| b.name.clone()).collect();
        let board = state(|s| {
            s.board = s.board.min(boards.len().saturating_sub(1));
            s.board
        });
        let board_name = boards.get(board).cloned().unwrap_or_default();
        let project = self.session.project.name.clone();
        let proj_dir = project_dir(self.session.path.as_deref());
        let outputs_rel = super::prefs::get().output_dir;
        let jlc = job.name.to_ascii_lowercase().contains("jlc") || job.containers.iter().flat_map(|c| &c.outputs).any(|o| matches!(&o.kind, Kind::PickAndPlace(p) if p.jlcpcb));
        let ready = if boards.is_empty() { vec![] } else { self.oj_readiness(ui.ctx(), board, jlc, job.builds(None, active.as_deref()).filter(|v| variants.iter().any(|n| n == v)).unwrap_or("")) };
        let done = state(|s| s.done.clone());
        let desc = job.extra.get("description").and_then(Value::as_str).unwrap_or("").to_string();
        let row_h = t.control_height.max(24.0);

        egui::ScrollArea::both().id_salt("outjob-editor").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(t.space_8, t.space_6);
            let w = ui.available_width();
            // Header: the job, its fab, board and variant, and Generate All.
            egui::Frame::NONE.fill(t.file_surface).stroke(egui::Stroke::new(1.0, t.file_border)).corner_radius(t.radius_md).inner_margin(t.space_16).show(ui, |ui| {
                ui.set_width(w - 2.0 * t.space_16 - 2.0);
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
                    icons::doc(ui.painter(), r, "outjob");
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = t.space_2;
                        ui.label(RichText::new(&job.name).size(t.font_heading).strong().color(t.text));
                        let file = path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
                        ui.label(RichText::new(format!("Output Job  ·  {file}")).size(t.font_small).color(t.text_dim)).on_hover_text(path.display().to_string());
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let go = primary(ui, "Generate All", vec2(150.0, t.form_button_height.max(34.0)));
                        if go.on_hover_text("Write every container's enabled outputs").clicked() {
                            act = Some(Act::Run(None));
                        }
                        ui.add_space(t.space_8);
                        if jlc {
                            let chip = egui::Frame::NONE.fill(t.accent_soft).corner_radius(t.radius_sm).inner_margin(egui::Margin::symmetric(8, 3)).show(ui, |ui| {
                                ui.label(RichText::new("Fab: JLCPCB").color(t.accent).strong());
                            });
                            if !desc.is_empty() {
                                let _ = chip.response.on_hover_text(&desc);
                            }
                        }
                    });
                });
                // Variant and data source for the whole job, as the top of Altium's editor.
                ui.add_space(t.space_8);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Variant Choice").color(t.text_dim)).on_hover_text("The variant the outputs build; each output that follows one can choose its own");
                    if !choose {
                        ui.add_enabled(false, egui::Button::new(BASE)).on_disabled_hover_text("The project has no variants: add one in the Variants panel");
                    } else if let Some(v) = variant_combo(ui, "outjob-variant".into(), 220.0, &job, None, active.as_deref(), &variants) {
                        act = Some(Act::Variant(None, v));
                    }
                    ui.add_space(t.space_16);
                    ui.label(RichText::new("Data Source").color(t.text_dim)).on_hover_text("The board the outputs are made from, unless an output names its own");
                    egui::ComboBox::from_id_salt("outjob-board").selected_text(if boards.is_empty() { "[No Board]".to_string() } else { format!("{board_name}.ccpcb") }).show_ui(ui, |ui| {
                        for (i, b) in boards.iter().enumerate() {
                            if ui.selectable_label(i == board, format!("{b}.ccpcb")).clicked() {
                                state(|s| s.board = i);
                            }
                        }
                    });
                });
                if boards.is_empty() {
                    ui.colored_label(t.error, "The project has no board to make outputs for: add one with File > New > PCB");
                }
                // The readiness strip: click a check to see its problems.
                if ready.is_empty() && !boards.is_empty() {
                    ui.add_space(t.space_6);
                    ui.weak("Checking the design...");
                } else if !ready.is_empty() {
                    ui.add_space(t.space_6);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = t.space_6;
                        for r in &ready {
                            let fill = if r.ok { t.file_background } else { t.form_error_fill };
                            let resp = egui::Frame::NONE.fill(fill).stroke(egui::Stroke::new(1.0, t.file_border)).corner_radius(t.radius_lg).inner_margin(egui::Margin::symmetric(8, 4)).show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = t.space_4;
                                    let (m, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                                    mark(ui, m, r.ok);
                                    ui.label(RichText::new(&r.label).color(t.text));
                                });
                            }).response;
                            let resp = ui.interact(resp.rect, ui.scope_id().with(("ready", &r.label)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                            if resp.on_hover_text(if r.ok { "Passes. Click to run the check again" } else { "Click to see the problems in Messages" }).clicked() {
                                act = Some(Act::Go(r.go));
                            }
                        }
                    });
                }
            });
            ui.add_space(t.space_12);

            // Three columns, as Altium's editor: the outputs, the wires, and the containers they write into.
            let cards_w = 320.0_f32.min(w * 0.32).max(220.0);
            let gutter = 96.0_f32.min(w * 0.08);
            let [src_w, on_w, cfg_w, port_w] = [150.0, 58.0, 84.0, 18.0];
            let var_w = if choose { 190.0 } else { 0.0 };
            // Where the page is too narrow for every column it scrolls sideways, so the wires never cross them.
            let fixed_w = 14.0 + 24.0 + src_w + var_w + on_w + cfg_w + port_w + 7.0 * t.space_8;
            let table_w = (w - cards_w - gutter).max(fixed_w + 110.0);
            let sel = state(|s| s.selected.clone()).filter(|(p, _)| *p == path).map(|(_, id)| id);
            let focus = state(|s| s.focus.clone()).filter(|(p, _)| *p == path).map(|(_, c)| c);
            let by_name = |n: &str| job.containers.iter().position(|c| c.name == n);
            // The container lit up: the one under the pointer last frame, else the picked one, else the picked output's.
            let lit = state(|s| s.hot).filter(|&i| i < job.containers.len()).or_else(|| focus.as_deref().and_then(by_name)).or_else(|| sel.as_deref().and_then(|id| id.split_once('/')).and_then(|(c, _)| by_name(c)));
            let mut hot = None;
            let mut ports: Vec<(usize, egui::Pos2, bool)> = vec![];
            let mut sockets = vec![None::<egui::Pos2>; job.containers.len()];
            let mut drag_from: Option<(egui::Pos2, Color32)> = None;
            let dragging = egui::DragAndDrop::has_payload_of_type::<LinkDrag>(ui.ctx());
            let runs: Vec<(String, u64, bool)> = state(|s| s.runs.iter().filter(|r| r.0 == path).map(|r| (r.1.clone(), r.2, r.3)).collect());
            let offset = super::msgs::utc_offset();
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                // The outputs, grouped by what they are for.
                ui.allocate_ui_with_layout(vec2(table_w, 0.0), Layout::top_down(Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.x = t.space_8;
                    ui.set_width(table_w);
                    let name_w = table_w - fixed_w;
                    ui.horizontal(|ui| {
                        cell(ui, 14.0 + 24.0 + t.space_8, 18.0, |_| {});
                        for (label, cw) in [("Name", name_w), ("Data Source", src_w), ("Variant", var_w), ("Enabled", on_w)] {
                            if cw > 0.0 {
                                cell(ui, cw, 18.0, |ui| ui.label(RichText::new(label).size(t.font_small).color(t.text_dim)));
                            }
                        }
                    });
                    for cat in CATEGORIES {
                        ui.add_space(t.space_4);
                        ui.label(RichText::new(format!("{cat} Outputs")).strong().color(t.text));
                        let (line, _) = ui.allocate_exact_size(vec2(table_w, 1.0), Sense::hover());
                        ui.painter().rect_filled(line, 0.0, t.file_border);
                        for (ci, c) in job.containers.iter().enumerate() {
                            for o in c.outputs.iter().filter(|o| category(&o.kind) == cat) {
                                let id = format!("{}/{}", c.name, o.name);
                                let colour = container_colour(ci);
                                let (row, rresp) = ui.allocate_exact_size(vec2(table_w, row_h), Sense::click());
                                if rresp.hovered() {
                                    hot = Some(ci);
                                    ui.painter().rect_filled(row, t.radius_sm, t.hover);
                                }
                                if lit == Some(ci) {
                                    ui.painter().rect_filled(row, t.radius_sm, faded(colour, 0.12));
                                }
                                if sel.as_deref() == Some(id.as_str()) {
                                    ui.painter().rect_filled(row, t.radius_sm, t.accent_soft);
                                }
                                if rresp.clicked() {
                                    state(|s| (s.selected, s.focus) = (Some((path.clone(), id.clone())), None));
                                }
                                if rresp.double_clicked() {
                                    act = Some(Act::Configure(id.clone()));
                                }
                                rresp.context_menu(|ui| {
                                    if ui.button("Configure...").clicked() {
                                        act = Some(Act::Configure(id.clone()));
                                    }
                                    if ui.button("Rename...").clicked() {
                                        state(|s| s.rename = Some((path.clone(), id.clone(), o.name.clone(), false)));
                                    }
                                    ui.menu_button("Write To", |ui| {
                                        for (k, other) in job.containers.iter().enumerate() {
                                            if ui.add_enabled(k != ci, egui::Button::new(&other.name)).clicked() {
                                                act = Some(Act::Link(id.clone(), other.name.clone()));
                                            }
                                        }
                                    });
                                    ui.separator();
                                    if ui.button("Move Up").clicked() {
                                        act = Some(Act::Move(id.clone(), -1));
                                    }
                                    if ui.button("Move Down").clicked() {
                                        act = Some(Act::Move(id.clone(), 1));
                                    }
                                    ui.separator();
                                    if ui.button("Delete").clicked() {
                                        act = Some(Act::Delete(id.clone()));
                                    }
                                });
                                let mut rui = ui.new_child(egui::UiBuilder::new().max_rect(row).layout(Layout::left_to_right(Align::Center)));
                                let rui = &mut rui;
                                dot(rui, colour);
                                rui.add_space(4.0);
                                let (ir, _) = rui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                                icons::paint(rui.painter(), ir, kind_icon(&o.kind), t.text);
                                let ink = if o.enabled { t.text } else { t.text_dim };
                                cell(rui, name_w, row_h, |ui| {
                                    ui.add(egui::Label::new(RichText::new(&o.name).color(ink)).truncate().selectable(false)).on_hover_text(format!("{}, written into {} ({})", kind_title(&o.kind), c.name, o.kind.id()));
                                });
                                cell(rui, src_w, row_h, |ui| {
                                    if o.kind.from_board() && !boards.is_empty() {
                                        let shown = format!("{}.ccpcb", o.source.as_deref().unwrap_or(&board_name));
                                        egui::ComboBox::from_id_salt(("outjob-src", &id)).width(src_w - 8.0).selected_text(shown).show_ui(ui, |ui| {
                                            if ui.selectable_label(o.source.is_none(), format!("Job Data Source ({board_name}.ccpcb)")).clicked() && o.source.is_some() {
                                                act = Some(Act::Source(id.clone(), None));
                                            }
                                            for b in &boards {
                                                if ui.selectable_label(o.source.as_deref() == Some(b.as_str()), format!("{b}.ccpcb")).clicked() && o.source.as_deref() != Some(b.as_str()) {
                                                    act = Some(Act::Source(id.clone(), Some(b.clone())));
                                                }
                                            }
                                        });
                                    } else if !matches!(o.kind, Kind::Unsupported { .. }) {
                                        ui.add(egui::Label::new(RichText::new("[Project]").color(t.text_dim)).selectable(false)).on_hover_text("Made from the whole project, not one board");
                                    }
                                });
                                if var_w > 0.0 {
                                    cell(rui, var_w, row_h, |ui| {
                                        if o.kind.follows_variant() && let Some(v) = variant_combo(ui, format!("outjob-variant-{id}"), var_w - 8.0, &job, Some(o), active.as_deref(), &variants) {
                                            act = Some(Act::Variant(Some(id.clone()), v));
                                        }
                                    });
                                }
                                cell(rui, on_w, row_h, |ui| {
                                    let mut on = o.enabled;
                                    if ui.checkbox(&mut on, "").on_hover_text("Off skips this output when its container runs").changed() {
                                        act = Some(Act::Enable(id.clone(), on));
                                    }
                                });
                                cell(rui, cfg_w, row_h, |ui| {
                                    if ui.button("Configure").on_hover_text("Change this output's settings (or double-click the row)").clicked() {
                                        act = Some(Act::Configure(id.clone()));
                                    }
                                });
                                // The port its wire leaves from: drag it onto a container to write there.
                                let pc = egui::pos2(row.right() - port_w / 2.0, row.center().y);
                                let presp = ui.interact(egui::Rect::from_center_size(pc, vec2(16.0, 16.0)), ui.scope_id().with(("outjob-port", &id)), Sense::drag());
                                presp.dnd_set_drag_payload(LinkDrag(id.clone()));
                                let big = presp.hovered() || presp.dragged();
                                if big {
                                    hot = Some(ci);
                                }
                                if o.enabled {
                                    ui.painter().circle_filled(pc, if big { 6.0 } else { 4.5 }, colour);
                                } else {
                                    ui.painter().circle(pc, if big { 5.5 } else { 4.0 }, t.file_surface, egui::Stroke::new(1.5, faded(colour, 0.6)));
                                }
                                if presp.dragged() {
                                    drag_from = Some((pc, colour));
                                }
                                presp.on_hover_text(format!("Writes into {}: drag onto another container to change where it goes", c.name));
                                ports.push((ci, pc, o.enabled));
                            }
                        }
                        // Add an output of this category, from a dropdown as Altium's.
                        let (r, aresp) = ui.allocate_exact_size(vec2(table_w, row_h), Sense::click());
                        let ink = if aresp.hovered() { t.text } else { t.text_dim };
                        if aresp.hovered() {
                            ui.painter().rect_filled(r, t.radius_sm, t.hover);
                        }
                        let x = r.left() + 14.0 + 22.0 + t.space_8;
                        ui.painter().text(egui::pos2(r.left() + 14.0 + 11.0, r.center().y), egui::Align2::CENTER_CENTER, "+", egui::FontId::proportional(t.font_body + 2.0), ink);
                        let g = ui.painter().layout_no_wrap(format!("Add New {cat} Output"), egui::FontId::proportional(t.font_body), ink);
                        ui.painter().galley(egui::pos2(x, r.center().y - g.size().y / 2.0), g, ink);
                        let aresp = aresp.on_hover_text(format!("Add a {} output to this job", cat.to_lowercase()));
                        egui::Popup::menu(&aresp).show(|ui| {
                            ui.set_min_width(200.0);
                            for (label, kind) in add_choices(cat) {
                                match kind {
                                    Some(k) => {
                                        if ui.button(*label).clicked() {
                                            act = Some(Act::Add(k.to_string()));
                                        }
                                    }
                                    None => {
                                        let b = ui.add_enabled(false, egui::Button::new(*label));
                                        super::soon::pill(ui, ui.max_rect().right() - t.space_4, b.rect.center().y);
                                    }
                                }
                            }
                        });
                    }
                });
                ui.add_space(gutter);
                // The output containers, as cards.
                ui.allocate_ui_with_layout(vec2(cards_w, 0.0), Layout::top_down(Align::Min), |ui| {
                    ui.spacing_mut().item_spacing = vec2(t.space_8, t.space_6);
                    ui.set_width(cards_w);
                    ui.label(RichText::new("Output Containers").strong().color(t.text));
                    for (ci, c) in job.containers.iter().enumerate() {
                        let colour = container_colour(ci);
                        let on = c.outputs.iter().filter(|o| o.enabled).count();
                        let dest = destination(c, &outputs_rel, &project, &board_name, job.builds(None, active.as_deref()).unwrap_or(""));
                        let picked = focus.as_deref() == Some(c.name.as_str());
                        let card = egui::Frame::NONE.fill(t.file_surface).stroke(egui::Stroke::new(1.0, t.file_border)).corner_radius(t.radius_md).inner_margin(t.space_12).show(ui, |ui| {
                            ui.set_width(cards_w - 2.0 * t.space_12 - 4.0);
                            // The title line: click to light up this container's outputs, right-click for its menu.
                            let (hr, hresp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
                            let p = ui.painter();
                            container_icon(ui, egui::Rect::from_center_size(egui::pos2(hr.left() + 11.0, hr.center().y), vec2(20.0, 18.0)), c.zip, colour);
                            let g = p.layout_no_wrap(c.name.clone(), egui::FontId::proportional(t.font_body + 1.0), t.text);
                            p.galley(egui::pos2(hr.left() + 28.0, hr.center().y - g.size().y / 2.0), g, t.text);
                            p.text(egui::pos2(hr.right(), hr.center().y), egui::Align2::RIGHT_CENTER, if c.zip { "Zip" } else { "Folder Structure" }, egui::FontId::proportional(t.font_small), t.text_dim);
                            if hresp.clicked() {
                                state(|s| (s.focus, s.selected) = (if picked { None } else { Some((path.clone(), c.name.clone())) }, None));
                            }
                            hresp.on_hover_text("Click to light up the outputs written into this container; right-click to rename, zip or delete it").context_menu(|ui| {
                                if ui.button("Rename...").clicked() {
                                    state(|s| s.rename = Some((path.clone(), c.name.clone(), c.name.clone(), true)));
                                }
                                if ui.button(if c.zip { "Write a Folder" } else { "Write One Zip File" }).clicked() {
                                    act = Some(Act::Zip(c.name.clone(), !c.zip));
                                }
                                ui.separator();
                                if ui.button("Delete Container").clicked() {
                                    act = Some(Act::DeleteContainer(c.name.clone()));
                                }
                            });
                            let full = proj_dir.as_ref().map(|d| d.join(&dest));
                            ui.add(egui::Label::new(RichText::new(&dest).size(t.font_small).color(t.text_dim)).wrap()).on_hover_text(full.as_ref().map_or_else(|| format!("{dest} (save the project to choose its folder)"), |f| f.display().to_string()));
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(format!("{on} of {} outputs on", c.outputs.len())).size(t.font_small).color(t.text_dim));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let disk = full.as_ref().map(|f| PathBuf::from(f.to_string_lossy().trim_end_matches('/'))).and_then(|f| std::fs::metadata(f).ok()).and_then(|m| m.modified().ok()).and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs());
                                    let when = |s: u64| super::msgs::clock(s, offset).get(..5).unwrap_or("").to_string();
                                    match runs.iter().find(|r| r.0 == c.name) {
                                        Some((_, at, ok)) => {
                                            ui.label(RichText::new(when(*at)).size(t.font_small).color(t.text_dim));
                                            if *ok { badge(ui, "Passed", Color32::WHITE, t.form_success) } else { badge(ui, "Failed", Color32::WHITE, t.error) }
                                        }
                                        None => match disk {
                                            Some(at) => {
                                                ui.label(RichText::new(when(at)).size(t.font_small).color(t.text_dim));
                                                badge(ui, "On disk", t.text, t.file_background);
                                            }
                                            None => badge(ui, "Not run yet", t.text_dim, t.file_background),
                                        },
                                    }
                                });
                            });
                            if primary(ui, "Generate Content", vec2(ui.available_width(), t.form_button_height.max(28.0))).on_hover_text(format!("Write {}'s enabled outputs", c.name)).clicked() {
                                act = Some(Act::Run(Some(c.name.clone())));
                            }
                            hr
                        });
                        let resp = &card.response;
                        // A lit or picked card gets its colour's border, drawn over so the card keeps its size.
                        if lit == Some(ci) || picked {
                            ui.painter().rect_stroke(resp.rect, t.radius_md, egui::Stroke::new(2.0, colour), egui::StrokeKind::Inside);
                        }
                        if resp.contains_pointer() && !dragging {
                            hot = Some(ci);
                        }
                        if resp.dnd_hover_payload::<LinkDrag>().is_some() {
                            ui.painter().rect_stroke(resp.rect.expand(2.0), t.radius_md, egui::Stroke::new(2.0, colour), egui::StrokeKind::Outside);
                        }
                        if let Some(d) = resp.dnd_release_payload::<LinkDrag>() {
                            act = Some(Act::Link(d.0.clone(), c.name.clone()));
                        }
                        // The socket the wires of its outputs end at.
                        let sk = egui::pos2(resp.rect.left(), card.inner.center().y);
                        ui.painter().circle(sk, 5.0, colour, egui::Stroke::new(2.0, t.file_background));
                        sockets[ci] = Some(sk);
                        ui.add_space(t.space_4);
                    }
                    // Add a container, as Altium's Add New Output Container.
                    let (r, aresp) = ui.allocate_exact_size(vec2(cards_w, row_h), Sense::click());
                    let ink = if aresp.hovered() { t.text } else { t.text_dim };
                    if aresp.hovered() {
                        ui.painter().rect_filled(r, t.radius_sm, t.hover);
                    }
                    ui.painter().text(egui::pos2(r.left() + 11.0, r.center().y), egui::Align2::CENTER_CENTER, "+", egui::FontId::proportional(t.font_body + 2.0), ink);
                    ui.painter().text(egui::pos2(r.left() + 28.0, r.center().y), egui::Align2::LEFT_CENTER, "Add New Output Container", egui::FontId::proportional(t.font_body), ink);
                    let aresp = aresp.on_hover_text("Add a folder or zip for outputs to write into");
                    egui::Popup::menu(&aresp).show(|ui| {
                        ui.set_min_width(200.0);
                        if ui.button("Folder Structure").clicked() {
                            act = Some(Act::AddContainer("folder"));
                        }
                        if ui.button("Zip").clicked() {
                            act = Some(Act::AddContainer("zip"));
                        }
                        if super::soon::shown() {
                            let b = ui.add_enabled(false, egui::Button::new("PDF"));
                            super::soon::pill(ui, ui.max_rect().right() - t.space_4, b.rect.center().y);
                        }
                    });
                    // The last run's files, one card each.
                    if let Some(done) = &done {
                        ui.add_space(t.space_8);
                        ui.label(RichText::new("Results").strong().color(t.text));
                        if let Some(e) = &done.error {
                            ui.add(egui::Label::new(RichText::new(e).color(t.error)).wrap());
                        }
                        if done.files.is_empty() && done.error.is_none() {
                            ui.label(RichText::new("Nothing was written: every output is off").color(t.text_dim));
                        }
                        for (p, inside) in &done.files {
                            let meta = std::fs::metadata(p).ok();
                            let rel = proj_dir.as_ref().and_then(|d| p.strip_prefix(d).ok()).unwrap_or(p).display().to_string();
                            let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                            let when = meta.as_ref().and_then(|m| m.modified().ok()).and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| super::msgs::clock(d.as_secs(), offset)).unwrap_or_default();
                            let mut facts = vec![meta.as_ref().map_or("missing".into(), |m| human_size(m.len())), when.get(..5).unwrap_or("").to_string()];
                            if *inside > 0 {
                                facts.push(plural(*inside, "file inside", "files inside"));
                            }
                            egui::Frame::NONE.fill(t.file_surface).stroke(egui::Stroke::new(1.0, t.file_border)).corner_radius(t.radius_md).inner_margin(t.space_8).show(ui, |ui| {
                                ui.set_width(cards_w - 2.0 * t.space_8 - 2.0);
                                ui.horizontal(|ui| {
                                    let (ir, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                                    icons::paint(ui.painter(), ir, file_icon(p), t.text);
                                    ui.add(egui::Label::new(RichText::new(&name).color(t.text)).truncate()).on_hover_text(format!("{rel}\n{}", p.display()));
                                });
                                ui.label(RichText::new(facts.join("  \u{b7}  ")).size(t.font_small).color(t.text_dim));
                                ui.horizontal(|ui| {
                                    if ui.button("Open").on_hover_text("Open with the app your computer uses for this file").clicked() {
                                        open_path(p);
                                    }
                                    if ui.button(if cfg!(target_os = "macos") { "Reveal in Finder" } else { "Show in Folder" }).clicked() {
                                        reveal(p);
                                    }
                                    let fab = p.extension().is_some_and(|e| e == "zip") || super::gerber_doc::is_fab(p);
                                    if fab && ui.button("Preview").on_hover_text("Open the files as the fab will read them, layer by layer").clicked() {
                                        act = Some(Act::Preview(p.clone()));
                                    }
                                });
                            });
                        }
                        for wmsg in &done.warnings {
                            ui.horizontal_top(|ui| {
                                let (ir, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                                warn_icon(ui, ir);
                                ui.add(egui::Label::new(RichText::new(wmsg).size(t.font_small).color(t.text)).wrap());
                            });
                        }
                    }
                });
            });
            // The wires, from each output's port to its container's socket: the lit container's
            // stand out and the rest fade; a disabled output's wire is faint.
            for (ci, a, on) in &ports {
                let Some(b) = sockets[*ci] else { continue };
                let (width, alpha) = match lit {
                    Some(l) if l == *ci => (2.4, 1.0),
                    Some(_) => (1.2, 0.16),
                    None => (1.6, 0.7),
                };
                let alpha = if *on { alpha } else { alpha * 0.35 };
                wire(ui, *a + vec2(5.0, 0.0), b - vec2(5.0, 0.0), egui::Stroke::new(width, faded(container_colour(*ci), alpha)));
            }
            if let (Some((a, colour)), Some(to)) = (drag_from, ui.ctx().pointer_latest_pos()) {
                wire(ui, a, to, egui::Stroke::new(2.0, colour));
            }
            state(|s| s.hot = hot);

        });
        match act {
            Some(Act::Enable(output, on)) => {
                self.engine("outjob.output.enable", json!({"job": path, "output": output, "enabled": on}));
            }
            Some(Act::Run(only)) => self.oj_run(Some(&path), only.as_deref()),
            Some(Act::Variant(output, variant)) => {
                self.engine("outjob.set_variant", json!({"job": path, "output": output, "variant": variant}));
            }
            Some(Act::Configure(output)) => {
                let found = job.containers.iter().flat_map(|c| c.outputs.iter().map(move |o| (c, o))).find(|(c, o)| format!("{}/{}", c.name, o.name) == output);
                if let Some((_, o)) = found {
                    let settings = serde_json::to_value(&o.kind).ok().map(|v| v["settings"].clone()).unwrap_or(Value::Null);
                    let title = format!("{}: {}", o.name, kind_title(&o.kind));
                    state(|s| s.config = Some(Config { job: path.clone(), output, title, fields: fields(&settings), large: false }));
                }
            }
            Some(Act::Go(go)) => {
                match go {
                    Go::Erc => {
                        self.oj_show_doc(DocKind::Schematic, 0);
                        self.run_erc();
                    }
                    Go::Drc => {
                        self.oj_show_doc(DocKind::Pcb, board);
                        self.run_drc(board);
                    }
                    Go::Check => {
                        self.oj_show_doc(DocKind::Pcb, board);
                        self.run_check(board);
                    }
                }
                self.dock_show("view.panel.messages");
            }
            Some(Act::Preview(p)) => self.gv_open(p),
            Some(Act::Add(kind)) => {
                if let Some(o) = self.engine("outjob.output.add", json!({"job": path, "kind": kind})).and_then(|v| v["output"].as_str().map(String::from)) {
                    state(|s| s.selected = Some((path.clone(), o)));
                }
            }
            Some(Act::Move(output, by)) => {
                self.engine("outjob.output.move", json!({"job": path, "output": output, "by": by}));
            }
            Some(Act::Delete(output)) => {
                if self.engine("outjob.output.delete", json!({"job": path, "output": output})).is_some() {
                    state(|s| s.selected = s.selected.take().filter(|(_, id)| *id != output));
                }
            }
            Some(Act::Link(output, container)) => {
                if let Some(o) = self.engine("outjob.output.link", json!({"job": path, "output": output, "container": container})).and_then(|v| v["output"].as_str().map(String::from)) {
                    state(|s| (s.selected, s.focus) = (Some((path.clone(), o)), None));
                }
            }
            Some(Act::Source(output, source)) => {
                self.engine("outjob.output.source", json!({"job": path, "output": output, "source": source}));
            }
            Some(Act::AddContainer(kind)) => {
                if let Some(c) = self.engine("outjob.container.add", json!({"job": path, "kind": kind})).and_then(|v| v["container"].as_str().map(String::from)) {
                    state(|s| (s.focus, s.selected) = (Some((path.clone(), c)), None));
                }
            }
            Some(Act::Zip(container, zip)) => {
                self.engine("outjob.container.set", json!({"job": path, "container": container, "zip": zip}));
            }
            Some(Act::DeleteContainer(container)) => {
                if self.engine("outjob.container.delete", json!({"job": path, "container": container})).is_some() {
                    state(|s| s.focus = s.focus.take().filter(|(_, c)| *c != container));
                }
            }
            None => {}
        }
        self.oj_rename_window(ui.ctx());
        true
    }

    /// Edit > Undo and Redo with an Output Job tab active: its own file's last change.
    pub(super) fn oj_undo(&mut self, redo: bool) {
        if let Some(path) = self.oj_active() {
            self.engine(if redo { "outjob.redo" } else { "outjob.undo" }, json!({"job": path}));
        }
    }

    /// The Rename window of one output.
    fn oj_rename_window(&mut self, ctx: &egui::Context) {
        let Some((job, output, mut name, container)) = state(|s| s.rename.clone()) else { return };
        let (mut ok, mut cancel) = (false, false);
        let title = if container { "Rename Container" } else { "Rename Output" };
        let shown = Popup { id: "outjob_rename", title, subtitle: "", size: Size::Small }.show(ctx, |ui, part| match part {
            Part::Body => {
                let r = ui.add(egui::TextEdit::singleline(&mut name).desired_width(260.0));
                keep_focus(ui, &r);
            }
            Part::Buttons => {
                ok |= main_button(ui, "OK", true).clicked();
                cancel |= button(ui, "Cancel").clicked();
            }
            Part::Status => {}
        });
        if ok || shown.enter {
            let done = if container {
                self.engine("outjob.container.set", json!({"job": job, "container": output, "name": name.trim()})).map(|v| (v["container"].as_str().map(String::from), None))
            } else {
                self.engine("outjob.output.rename", json!({"job": job, "output": output, "name": name.trim()})).map(|v| (None, v["output"].as_str().map(String::from)))
            };
            match done {
                Some((c, o)) => state(|s| {
                    s.rename = None;
                    if let Some(c) = c {
                        s.focus = Some((job.clone(), c));
                    }
                    if let Some(o) = o {
                        s.selected = Some((job.clone(), o));
                    }
                }),
                // Keep the window open so the name can be fixed; Messages says what is wrong.
                None => state(|s| s.rename = Some((job, output, name, container))),
            }
        } else if cancel || shown.close {
            state(|s| s.rename = None);
        } else {
            state(|s| s.rename = Some((job, output, name, container)));
        }
    }

    /// The Gerber layer names of `board`, worked out again only after an edit.
    fn oj_layers(&mut self, board: usize) -> Vec<String> {
        let key = (self.session.edits, board);
        if let Some(l) = state(|s| s.layers.as_ref().filter(|(k, _)| *k == key).map(|(_, l)| l.clone())) {
            return l;
        }
        let l = self.session.project.boards.get(board).map(|b| gerber_layers(b)).unwrap_or_default();
        state(|s| s.layers = Some((key, l.clone())));
        l
    }

    /// Properties with an Output Job tab active: the selected output's settings, as Altium shows
    /// them, or "Nothing selected". Never the schematic's Document Options.
    pub(super) fn oj_props(&mut self, ui: &mut Ui) {
        let Some(path) = self.oj_active() else { return };
        let t = solidcraft_theme::Tokens::get();
        let job = std::fs::read_to_string(&path).ok().and_then(|s| OutJob::parse(&s).ok());
        let sel = state(|s| s.selected.clone()).filter(|(p, _)| *p == path).map(|(_, id)| id);
        let board = state(|s| s.board).min(self.session.project.boards.len().saturating_sub(1));
        let layers = self.oj_layers(board);
        let mut shown = false;
        let mut set: Option<(String, Value)> = None;
        let mut enable: Option<bool> = None;
        if let (Some(job), Some(id)) = (&job, &sel) {
            for (c, o) in job.containers.iter().flat_map(|c| c.outputs.iter().map(move |o| (c, o))) {
                if format!("{}/{}", c.name, o.name) != *id {
                    continue;
                }
                shown = true;
                ui.label(RichText::new(&o.name).strong());
                ui.label(RichText::new(format!("{}, in {}", kind_title(&o.kind), c.name)).color(t.text_dim));
                ui.add_space(t.space_6);
                let settings = serde_json::to_value(&o.kind).ok().map(|v| v["settings"].clone()).unwrap_or(Value::Null);
                let list = fields(&settings);
                egui::Grid::new("oj-props").num_columns(2).show(ui, |ui| {
                    ui.label("Enabled");
                    let mut on = o.enabled;
                    if ui.checkbox(&mut on, "").on_hover_text("Off skips this output when its container runs").changed() {
                        enable = Some(on);
                    }
                    ui.end_row();
                    for (k, f, _) in &list {
                        ui.label(setting_label(k)).on_hover_text(k.as_str());
                        if let Some(v) = prop_edit(ui, id, k, f, &layers) {
                            set = Some((k.clone(), v));
                        }
                        ui.end_row();
                    }
                });
                if list.is_empty() {
                    let what = if o.kind.category() == "Validation" { "Writes an HTML report." } else { "No settings: it draws every sheet and layer it needs." };
                    ui.label(RichText::new(what).color(t.text_dim));
                }
                ui.add_space(t.space_6);
                if ui.button("Configure...").on_hover_text("Change this output's settings").clicked() {
                    let title = format!("{}: {}", o.name, kind_title(&o.kind));
                    state(|s| s.config = Some(Config { job: path.clone(), output: id.clone(), title, fields: list.clone(), large: false }));
                }
            }
        }
        if !shown {
            ui.label("Nothing selected");
            ui.label(RichText::new("Click an output in the Output Job to see its settings here.").color(t.text_dim));
        }
        if let Some(id) = &sel {
            if let Some(on) = enable {
                self.engine("outjob.output.enable", json!({"job": path, "output": id, "enabled": on}));
            }
            if let Some((k, v)) = set {
                let mut settings = serde_json::Map::new();
                settings.insert(k, v);
                self.engine("outjob.output.set", json!({"job": path, "output": id, "settings": settings}));
            }
        }
    }

    /// The Configure window of one output: its settings, applied with OK.
    pub(super) fn oj_config_window(&mut self, ctx: &egui::Context) {
        let Some((title, mut fields, large)) = state(|s| s.config.as_ref().map(|c| (c.title.clone(), c.fields.clone(), c.large))) else { return };
        let t = solidcraft_theme::Tokens::get();
        let (mut ok, mut cancel) = (false, false);
        let shown = Popup { id: "outjob_config", title: &title, subtitle: "", size: if large { Size::Large } else { Size::Medium } }.show(ctx, |ui, part| match part {
            Part::Body => {
                ui.spacing_mut().item_spacing = vec2(t.space_8, t.space_6);
                if fields.is_empty() {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("This output has no settings yet: it draws every sheet and layer it needs.").color(t.text_dim));
                    });
                    if super::soon::shown() {
                        ui.horizontal(|ui| {
                            ui.label("Choose sheets and pages");
                            let r = ui.min_rect();
                            super::soon::pill(ui, r.right() + 44.0, r.center().y);
                        });
                    }
                } else {
                    egui::Grid::new("outjob-configure-grid").num_columns(2).spacing(vec2(t.space_12, t.space_6)).show(ui, |ui| {
                        for (k, f, _) in fields.iter_mut() {
                            ui.label(setting_label(k)).on_hover_text(k.as_str());
                            match f {
                                Field::Bool(b) => {
                                    ui.checkbox(b, "");
                                }
                                Field::Num(n) => {
                                    ui.add(egui::DragValue::new(n).speed(0.01).max_decimals(3));
                                }
                                Field::Text(s) => {
                                    ui.add(egui::TextEdit::singleline(s).desired_width(240.0).hint_text("default"));
                                }
                                Field::Nums(s) | Field::Words(s) => {
                                    ui.add(egui::TextEdit::singleline(s).desired_width(240.0).hint_text("comma separated"));
                                }
                                Field::Choice(s, choices) => {
                                    egui::ComboBox::from_id_salt(("outjob-cfg", k.as_str())).selected_text(s.as_str()).show_ui(ui, |ui| {
                                        for c in choices.iter() {
                                            ui.selectable_value(s, c.to_string(), *c);
                                        }
                                    });
                                }
                            }
                            ui.end_row();
                        }
                    });
                    if fields.iter().any(|(k, _, _)| k == "include_hover_notes") {
                        ui.add_space(t.space_4);
                        ui.label(RichText::new("The variant is chosen on the output's row: parts it leaves off are crossed out in red. Each kind of object is its own PDF layer a reader can hide.").color(t.text_dim).size(t.font_small));
                    }
                }
            }
            Part::Buttons => {
                ok |= main_button(ui, "OK", true).clicked();
                cancel |= button(ui, "Cancel").clicked();
            }
            Part::Status => {}
        });
        if ok || shown.enter {
            let cfg = state(|s| s.config.take());
            if let Some(c) = cfg {
                let settings = changed(&fields);
                if !settings.is_empty() && self.engine("outjob.output.set", json!({"job": c.job, "output": c.output, "settings": settings})).is_none() {
                    // Keep the window open so the setting can be fixed; Messages says what is wrong.
                    state(|s| s.config = Some(Config { fields, ..c }));
                }
            }
        } else if cancel || shown.close {
            state(|s| s.config = None);
        } else {
            state(|s| {
                if let Some(c) = s.config.as_mut() {
                    c.fields = fields;
                }
            });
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
