//! Tools > Preferences, laid out as in Altium: a category tree on the left, the page on the right,
//! and OK / Cancel / Apply. Stored as prefs.json in the app data folder. Covers the default units,
//! the schematic and PCB snap grids, the autosave interval, the theme (dark only for now) and the
//! keyboard preset (Altium, KiCad or the User preset, with a searchable, rebindable table). Dev: `COPPERCRAFT_PREFS=<page>` (general, autosave, keys, schematic,
//! pcb) opens the dialog on that page; dev runs never write the file.

use super::presets::{self, Preset};
use super::Shell;
use cf_keymap::{Binding, Context, Keymap, Stroke, When};
use cf_model::geom::Coord;
use egui::{Color32, RichText};
use serde_json::json;
use std::sync::RwLock;
use std::time::Duration;

#[derive(Clone, PartialEq)]
pub struct Prefs {
    pub units_mm: bool,
    /// Snap grids in nanometres.
    pub sheet_grid: Coord,
    pub board_grid: Coord,
    pub autosave_secs: u64,
    pub keymap: Preset,
    /// The paper new schematic sheets get, landscape: A4 or A3.
    pub sheet_size: &'static str,
}

impl Default for Prefs {
    fn default() -> Self {
        Self { units_mm: true, sheet_grid: super::tools::SHEET_GRID, board_grid: super::tools::BOARD_GRID, autosave_secs: 60, keymap: Preset::default(), sheet_size: "A4" }
    }
}

const SHEET_GRIDS: [(Coord, &str); 4] = [(254_000, "10 mil"), (635_000, "25 mil"), (1_270_000, "50 mil"), (2_540_000, "100 mil")];
const BOARD_GRIDS: [(Coord, &str); 9] = [
    (50_000, "0.05 mm"),
    (100_000, "0.1 mm"),
    (250_000, "0.25 mm"),
    (500_000, "0.5 mm"),
    (1_000_000, "1 mm"),
    (127_000, "5 mil"),
    (254_000, "10 mil"),
    (635_000, "25 mil"),
    (1_270_000, "50 mil"),
];
const SHEET_SIZES: [(&str, &str); 2] = [("A4", "A4 landscape"), ("A3", "A3 landscape")];
const AUTOSAVE: [(u64, &str); 5] = [(30, "30 seconds"), (60, "1 minute"), (120, "2 minutes"), (300, "5 minutes"), (600, "10 minutes")];

static PREFS: RwLock<Option<Prefs>> = RwLock::new(None);

/// The preferences in use (loaded from app data on first use).
pub fn get() -> Prefs {
    if let Some(p) = PREFS.read().ok().and_then(|p| p.clone()) {
        return p;
    }
    let p = load();
    if let Ok(mut g) = PREFS.write() {
        *g = Some(p.clone());
    }
    p
}

pub fn sheet_grid() -> Coord {
    get().sheet_grid
}

/// The size and orientation `sch.sheet.add` gets for a new sheet named `name`.
pub fn new_sheet(name: &str) -> serde_json::Value {
    json!({"name": name, "size": get().sheet_size, "orientation": "landscape"})
}

pub fn board_grid() -> Coord {
    super::board_edit::grid().unwrap_or_else(|| get().board_grid)
}

pub fn autosave_every() -> Duration {
    Duration::from_secs(get().autosave_secs)
}

/// A grid as the status bar shows it.
pub fn grid_label(nm: Coord) -> String {
    SHEET_GRIDS.iter().chain(&BOARD_GRIDS).find(|g| g.0 == nm).map(|g| g.1.replace(' ', "")).unwrap_or_else(|| format!("{}mm", nm as f64 / 1e6))
}

fn file() -> Option<std::path::PathBuf> {
    eframe::storage_dir("Coppercraft").map(|d| d.join("prefs.json"))
}

fn load() -> Prefs {
    let mut p = load_file();
    // Dev hook: COPPERCRAFT_KEYMAP=altium|kicad|user picks the preset for this run.
    if let Some(k) = std::env::var("COPPERCRAFT_KEYMAP").ok().and_then(|k| Preset::from_id(&k)) {
        p.keymap = k;
    }
    p
}

fn load_file() -> Prefs {
    let d = Prefs::default();
    let Some(v) = file().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()) else { return d };
    let pick = |key: &str, allowed: &[Coord], default: Coord| v[key].as_i64().filter(|g| allowed.contains(g)).unwrap_or(default);
    Prefs {
        units_mm: v["units"].as_str().map_or(d.units_mm, |u| u == "mm"),
        sheet_grid: pick("sheet_grid_nm", &SHEET_GRIDS.map(|g| g.0), d.sheet_grid),
        board_grid: pick("board_grid_nm", &BOARD_GRIDS.map(|g| g.0), d.board_grid),
        autosave_secs: v["autosave_seconds"].as_u64().filter(|s| AUTOSAVE.iter().any(|a| a.0 == *s)).unwrap_or(d.autosave_secs),
        keymap: v["keymap"].as_str().and_then(Preset::from_id).unwrap_or(d.keymap),
        sheet_size: v["sheet_size"].as_str().and_then(|s| SHEET_SIZES.iter().find(|o| o.0 == s)).map_or(d.sheet_size, |o| o.0),
    }
}

/// Use `p` from now on and write it to app data.
fn store(p: &Prefs) -> Result<(), String> {
    if let Ok(mut g) = PREFS.write() {
        *g = Some(p.clone());
    }
    if std::env::vars_os().any(|(k, _)| k.to_string_lossy().starts_with("COPPERCRAFT_SHOT")) {
        return Ok(());
    }
    let Some(f) = file() else { return Err("no app data folder to save preferences in".into()) };
    let v = json!({"units": if p.units_mm { "mm" } else { "mil" }, "sheet_grid_nm": p.sheet_grid, "board_grid_nm": p.board_grid, "autosave_seconds": p.autosave_secs, "keymap": p.keymap.id(), "sheet_size": p.sheet_size, "theme": "dark"});
    std::fs::create_dir_all(f.parent().unwrap_or(std::path::Path::new("."))).and_then(|_| std::fs::write(&f, format!("{}\n", serde_json::to_string_pretty(&v).unwrap_or_default()))).map_err(|e| format!("could not save preferences: {e}"))
}

#[derive(Clone, Copy, PartialEq, Default)]
enum Page {
    #[default]
    General,
    Autosave,
    Keys,
    Schematic,
    Pcb,
}

const TREE: [(&str, &[(Page, &str)]); 3] = [
    ("System", &[(Page::General, "General"), (Page::Autosave, "Autosave"), (Page::Keys, "Keyboard Shortcuts")]),
    ("Schematic", &[(Page::Schematic, "Sheets and Grids")]),
    ("PCB Editor", &[(Page::Pcb, "Grids")]),
];

#[derive(Default)]
pub struct Dialog {
    /// The edited copy while the dialog is open.
    draft: Option<Prefs>,
    page: Page,
    filter: String,
    error: Option<String>,
    /// The keymap being edited and the preset it stands for.
    map: Option<(Preset, Keymap)>,
    /// The keymap changed since the dialog opened or was last applied.
    map_dirty: bool,
    show_unbound: bool,
    cap: Option<Capture>,
}

/// A row being rebound: waiting for keys.
struct Capture {
    command: String,
    ctx: Context,
    /// The binding being replaced, if the row had one.
    index: Option<usize>,
    strokes: Vec<Stroke>,
}

impl Shell {
    pub(super) fn prefs_show(&mut self) {
        self.prefs_ui = Dialog { draft: Some(get()), ..Default::default() };
    }

    /// True while the rebinding box waits for keys, so they do not also run commands.
    pub(super) fn prefs_capturing(&self) -> bool {
        self.prefs_ui.draft.is_some() && self.prefs_ui.cap.is_some()
    }

    fn prefs_apply(&mut self, p: Prefs) {
        if p.keymap != get().keymap || self.prefs_ui.map_dirty {
            let map = match self.prefs_ui.map.take() {
                Some((pr, m)) if pr == p.keymap => m,
                _ => presets::load(p.keymap),
            };
            if p.keymap == Preset::User
                && let Err(e) = presets::save_user(&map)
            {
                self.prefs_ui.error = Some(e);
            }
            self.set_keymap(map.clone());
            self.prefs_ui.map = Some((p.keymap, map));
            self.prefs_ui.map_dirty = false;
        }
        self.units_mm = p.units_mm;
        self.prefs_ui.error = store(&p).err();
    }

    pub(super) fn prefs_dialog(&mut self, ctx: &egui::Context) {
        if let Ok(page) = std::env::var("COPPERCRAFT_PREFS")
            && self.dev.frame == 1
            && self.prefs_ui.draft.is_none()
        {
            self.prefs_show();
            self.prefs_ui.page = match page.as_str() {
                "autosave" => Page::Autosave,
                "keys" => Page::Keys,
                "schematic" => Page::Schematic,
                "pcb" => Page::Pcb,
                _ => Page::General,
            };
        }
        let Some(mut p) = self.prefs_ui.draft.take() else { return };
        let t = solidcraft_theme::Tokens::get();
        let (mut ok, mut cancel, mut apply, mut open) = (false, false, false, true);
        let size = egui::vec2(820.0, 540.0);
        egui::Window::new("Preferences").open(&mut open).collapsible(false).resizable(false).fixed_size(size).anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO).show(ctx, |ui| {
            ui.horizontal_top(|ui| {
                // The category tree.
                ui.allocate_ui_with_layout(egui::vec2(200.0, size.y - 50.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.set_width(200.0);
                    egui::Frame::NONE.fill(t.file_surface).corner_radius(4.0).inner_margin(8.0).show(ui, |ui| {
                        ui.set_min_size(egui::vec2(184.0, size.y - 66.0));
                        for (group, pages) in TREE {
                            egui::CollapsingHeader::new(RichText::new(group).strong()).default_open(true).show(ui, |ui| {
                                for (page, label) in pages {
                                    if ui.selectable_label(self.prefs_ui.page == *page, *label).clicked() {
                                        self.prefs_ui.page = *page;
                                    }
                                }
                            });
                        }
                    });
                });
                ui.separator();
                ui.vertical(|ui| {
                    ui.set_width(size.x - 230.0);
                    ui.set_min_height(size.y - 50.0);
                    self.prefs_page(ui, &mut p);
                });
            });
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("Set To Defaults").on_hover_text("Defaults for this dialog; nothing is used until OK or Apply").clicked() {
                    p = Prefs::default();
                }
                if let Some(e) = &self.prefs_ui.error {
                    ui.label(RichText::new(e).color(Color32::from_rgb(0xE0, 0x6C, 0x6C)));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    apply |= ui.add_enabled(p != get() || self.prefs_ui.map_dirty, egui::Button::new("Apply")).clicked();
                    cancel |= ui.button("Cancel").clicked();
                    ok |= ui.add(egui::Button::new(RichText::new("OK").strong()).fill(t.accent)).clicked();
                });
            });
        });
        if ok || apply {
            self.prefs_apply(p.clone());
        }
        if !(cancel || !open || (ok && self.prefs_ui.error.is_none())) {
            self.prefs_ui.draft = Some(p);
        }
    }

    fn prefs_page(&mut self, ui: &mut egui::Ui, p: &mut Prefs) {
        let t = solidcraft_theme::Tokens::get();
        let title = |ui: &mut egui::Ui, text: &str, help: &str| {
            ui.label(RichText::new(text).size(t.font_heading).strong());
            ui.label(RichText::new(help).color(t.form_dim));
            ui.add_space(10.0);
        };
        let choose = |ui: &mut egui::Ui, id: &str, value: &mut Coord, options: &[(Coord, &str)]| {
            let shown = options.iter().find(|o| o.0 == *value).map_or("", |o| o.1);
            egui::ComboBox::from_id_salt(id).selected_text(shown).width(160.0).show_ui(ui, |ui| {
                for (v, label) in options {
                    ui.selectable_value(value, *v, *label);
                }
            });
        };
        match self.prefs_ui.page {
            Page::General => {
                title(ui, "General", "How Coppercraft looks and which units it starts in.");
                egui::Grid::new("prefs-general").num_columns(2).spacing([16.0, 10.0]).show(ui, |ui| {
                    ui.label("Units");
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut p.units_mm, false, "Imperial (mil)");
                        ui.radio_value(&mut p.units_mm, true, "Metric (mm)");
                    });
                    ui.end_row();
                    ui.label("");
                    ui.label(RichText::new("New windows start in these units; Q switches while you work.").color(t.form_dim).small());
                    ui.end_row();
                    ui.label("Theme");
                    ui.add_enabled_ui(false, |ui| {
                        egui::ComboBox::from_id_salt("prefs-theme").selected_text("Dark").width(160.0).show_ui(ui, |_| {});
                    });
                    ui.end_row();
                    ui.label("");
                    ui.label(RichText::new("A light theme is coming.").color(t.form_dim).small());
                    ui.end_row();
                });
            }
            Page::Autosave => {
                title(ui, "Autosave", "Unsaved work is copied aside so it can be recovered if Coppercraft closes unexpectedly. Your files change only when you save.");
                egui::Grid::new("prefs-autosave").num_columns(2).spacing([16.0, 10.0]).show(ui, |ui| {
                    ui.label("Autosave every");
                    let mut secs = p.autosave_secs as Coord;
                    choose(ui, "prefs-autosave-every", &mut secs, &AUTOSAVE.map(|a| (a.0 as Coord, a.1)));
                    p.autosave_secs = secs as u64;
                    ui.end_row();
                    ui.label("");
                    ui.label(RichText::new("It also autosaves after 20 changes, whichever comes first.").color(t.form_dim).small());
                    ui.end_row();
                });
            }
            Page::Schematic => {
                title(ui, "Schematic Sheets and Grids", "Parts, wires and labels snap to this grid. Part pins sit on 100 mil, so finer grids are for drawing and text. New sheets get this paper; change one sheet's in its Properties.");
                egui::Grid::new("prefs-sch").num_columns(2).spacing([16.0, 10.0]).show(ui, |ui| {
                    ui.label("Snap grid");
                    choose(ui, "prefs-sheet-grid", &mut p.sheet_grid, &SHEET_GRIDS);
                    ui.end_row();
                    ui.label("New sheet paper");
                    let shown = SHEET_SIZES.iter().find(|o| o.0 == p.sheet_size).map_or("", |o| o.1);
                    egui::ComboBox::from_id_salt("prefs-sheet-size").selected_text(shown).width(160.0).show_ui(ui, |ui| {
                        for (size, label) in SHEET_SIZES {
                            ui.selectable_value(&mut p.sheet_size, size, label);
                        }
                    });
                    ui.end_row();
                });
            }
            Page::Pcb => {
                title(ui, "PCB Editor Grids", "Parts, tracks, shapes and text snap to this grid on the board. Routing also snaps to pads.");
                egui::Grid::new("prefs-pcb").num_columns(2).spacing([16.0, 10.0]).show(ui, |ui| {
                    ui.label("Snap grid");
                    choose(ui, "prefs-board-grid", &mut p.board_grid, &BOARD_GRIDS);
                    ui.end_row();
                });
            }
            Page::Keys => self.keys_page(ui, p),
        }
        super::panel_fields::draw(ui, match self.prefs_ui.page {
            Page::General => "prefs.general",
            Page::Autosave => "prefs.autosave",
            Page::Keys => "prefs.keys",
            Page::Schematic => "prefs.schematic",
            Page::Pcb => "prefs.pcb",
        });
    }

    /// The draft keymap, loaded for the preset `p` names.
    fn draft_map(&mut self, p: &Prefs) -> &mut Keymap {
        if self.prefs_ui.map.as_ref().map(|m| m.0) != Some(p.keymap) {
            let prev = self.prefs_ui.map.take();
            let km = match p.keymap {
                Preset::User if presets::user_exists() => presets::load(Preset::User),
                // The first User preset is a copy of what was showing.
                Preset::User => prev.map(|m| m.1).unwrap_or_else(|| presets::builtin(Preset::Altium)),
                other => presets::builtin(other),
            };
            self.prefs_ui.map = Some((p.keymap, km));
        }
        &mut self.prefs_ui.map.as_mut().expect("just set").1
    }

    fn keys_page(&mut self, ui: &mut egui::Ui, p: &mut Prefs) {
        let t = solidcraft_theme::Tokens::get();
        ui.label(RichText::new("Keyboard Shortcuts").size(t.font_heading).strong());
        ui.label(RichText::new("Pick a preset, or click a row and press new keys to rebind it. Changing a shortcut makes a User preset, a copy you can keep editing.").color(t.form_dim));
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label("Preset");
            egui::ComboBox::from_id_salt("prefs-keymap").selected_text(p.keymap.title()).width(150.0).show_ui(ui, |ui| {
                for pr in Preset::ALL {
                    if ui.selectable_value(&mut p.keymap, pr, pr.title()).clicked() {
                        self.prefs_ui.cap = None;
                    }
                }
            });
            if p.keymap == Preset::User {
                for from in [Preset::Altium, Preset::KiCad] {
                    if ui.button(format!("Copy from {}", from.id().replace("kicad", "KiCad").replace("altium", "Altium"))).on_hover_text("Replace the User preset with a fresh copy").clicked() {
                        self.prefs_ui.map = Some((Preset::User, presets::builtin(from)));
                        self.prefs_ui.map_dirty = true;
                        self.prefs_ui.cap = None;
                    }
                }
            }
        });
        let user_note = presets::user_file().map(|f| format!("User preset file: {}", f.display()));
        if let (Preset::User, Some(n)) = (p.keymap, user_note) {
            ui.label(RichText::new(n).color(t.form_dim).small());
        }
        self.draft_map(p);
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.prefs_ui.filter).hint_text("Search by command, title or keys").desired_width(380.0));
            ui.checkbox(&mut self.prefs_ui.show_unbound, "Show commands with no shortcut");
        });
        self.capture_bar(ui, p);
        ui.add_space(4.0);

        // The rows: every binding, then (optionally) every menu command that has none.
        struct Row {
            index: Option<usize>,
            command: String,
            title: String,
            keys: String,
            ctx: Context,
        }
        let map = &self.prefs_ui.map.as_ref().expect("loaded above").1;
        let mut rows: Vec<Row> = map
            .bindings
            .iter()
            .enumerate()
            .map(|(i, b)| Row { index: Some(i), command: b.command.clone(), title: self.label_of(&b.command).unwrap_or_else(|| super::keys::humanize(&b.command)), keys: cf_keymap::chord_text(&b.keys).replace(',', ", "), ctx: b.context })
            .collect();
        if self.prefs_ui.show_unbound {
            for (ctx, menus) in [(Context::Schematic, &self.ui.sch_menus), (Context::Pcb, &self.ui.pcb_menus)] {
                let mut cmds = Vec::new();
                menus.iter().for_each(|n| n.commands(&mut cmds));
                cmds.sort();
                cmds.dedup();
                for c in cmds.into_iter().filter(|c| !c.starts_with("view.panel.") && !c.starts_with("app.recent")) {
                    if !map.bindings.iter().any(|b| b.command == c && b.context.overlaps(ctx)) {
                        rows.push(Row { index: None, command: c.to_string(), title: self.label_of(c).unwrap_or_else(|| super::keys::humanize(c)), keys: String::new(), ctx });
                    }
                }
            }
        }
        let filter = self.prefs_ui.filter.to_lowercase();
        rows.retain(|r| filter.is_empty() || r.command.to_lowercase().contains(&filter) || r.title.to_lowercase().contains(&filter) || r.keys.to_lowercase().contains(&filter));
        let editor = |c: Context| match c {
            Context::Any => "All",
            Context::Schematic => "Schematic",
            Context::Pcb => "PCB",
        };
        rows.sort_by(|a, b| editor(a.ctx).cmp(editor(b.ctx)).then(a.title.cmp(&b.title)).then(a.keys.cmp(&b.keys)));
        let mut start: Option<Capture> = None;
        egui::ScrollArea::vertical().max_height(ui.available_height() - 8.0).auto_shrink([false, false]).show(ui, |ui| {
            egui::Grid::new("prefs-keys").num_columns(4).striped(true).spacing([18.0, 4.0]).show(ui, |ui| {
                for h in ["Title", "Shortcut", "Editor", "Command"] {
                    ui.label(RichText::new(h).strong());
                }
                ui.end_row();
                for r in &rows {
                    let active = self.prefs_ui.cap.as_ref().is_some_and(|c| c.command == r.command && c.ctx == r.ctx && c.index == r.index);
                    let resp = ui.selectable_label(active, &r.title);
                    if resp.clicked() {
                        // Keep keyboard focus off the row, or Space and Enter would click it again.
                        resp.surrender_focus();
                        start = Some(Capture { command: r.command.clone(), ctx: r.ctx, index: r.index, strokes: vec![] });
                    }
                    ui.monospace(if active { "press keys..." } else if r.keys.is_empty() { "-" } else { &r.keys });
                    ui.label(RichText::new(editor(r.ctx)).color(t.form_dim));
                    ui.label(RichText::new(&r.command).color(t.form_dim).small());
                    ui.end_row();
                }
            });
        });
        if start.is_some() {
            self.prefs_ui.cap = start;
        }
    }

    /// The box above the table while a row waits for keys: the keys typed, a conflict warning, and Set / Clear / Cancel.
    fn capture_bar(&mut self, ui: &mut egui::Ui, p: &mut Prefs) {
        let Some(mut cap) = self.prefs_ui.cap.take() else { return };
        for s in ui.ctx().input(|i| super::keys::strokes_in(&i.events)) {
            if cap.strokes.len() < 4 {
                cap.strokes.push(s);
            }
        }
        let t = solidcraft_theme::Tokens::get();
        let map = &self.prefs_ui.map.as_ref().expect("loaded").1;
        let title = self.label_of(&cap.command).unwrap_or_else(|| super::keys::humanize(&cap.command));
        // A replaced binding keeps its `when` (X while dragging stays X while dragging).
        let when = cap.index.and_then(|i| map.bindings.get(i)).map_or(When::Always, |b| b.when);
        let conflicts = if cap.strokes.is_empty() { vec![] } else { map.conflicts(&cap.strokes, cap.ctx, when, cap.index) };
        let typed = cf_keymap::chord_text(&cap.strokes).replace(',', ", ");
        let (mut set, mut clear, mut cancel) = (false, false, false);
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("Rebinding {title}:")).strong());
                ui.monospace(if typed.is_empty() { "press the keys now (several keys make a chord)".to_string() } else { typed.clone() });
            });
            for &i in &conflicts {
                let b = &map.bindings[i];
                let what = self.label_of(&b.command).unwrap_or_else(|| super::keys::humanize(&b.command));
                ui.label(RichText::new(format!("{} clashes with {what} ({}). Set will unbind it.", cf_keymap::chord_text(&b.keys).replace(',', ", "), match b.context { Context::Any => "all editors", Context::Schematic => "Schematic", Context::Pcb => "PCB" })).color(Color32::from_rgb(0xE0, 0xA0, 0x40)));
            }
            ui.horizontal(|ui| {
                set = ui.add_enabled(!cap.strokes.is_empty(), egui::Button::new("Set")).clicked();
                if ui.add_enabled(!cap.strokes.is_empty(), egui::Button::new("Retype")).clicked() {
                    cap.strokes.clear();
                }
                clear = ui.add_enabled(cap.index.is_some(), egui::Button::new("Remove this shortcut")).clicked();
                cancel = ui.button("Cancel").clicked();
                let _ = t;
            });
        });
        if set || clear {
            // Editing always lands in the User preset: the draft is a copy of the shown one.
            p.keymap = Preset::User;
            let (_, km) = self.prefs_ui.map.as_mut().expect("loaded");
            let own = cap.index;
            let drop: Vec<usize> = if set { conflicts.iter().copied().chain(own).collect() } else { own.into_iter().collect() };
            let mut i = 0;
            km.bindings.retain(|_| {
                i += 1;
                !drop.contains(&(i - 1))
            });
            if set {
                km.bindings.push(Binding { keys: cap.strokes.clone(), command: cap.command.clone(), context: cap.ctx, when });
            }
            self.prefs_ui.map.as_mut().expect("loaded").0 = Preset::User;
            self.prefs_ui.map_dirty = true;
        } else if !cancel {
            self.prefs_ui.cap = Some(cap);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_editor_grids() {
        let d = Prefs::default();
        assert_eq!((grid_label(d.sheet_grid), grid_label(d.board_grid)), ("100mil".to_string(), "0.25mm".to_string()));
        assert!(SHEET_GRIDS.iter().any(|g| g.0 == d.sheet_grid) && BOARD_GRIDS.iter().any(|g| g.0 == d.board_grid) && AUTOSAVE.iter().any(|a| a.0 == d.autosave_secs));
    }
}
