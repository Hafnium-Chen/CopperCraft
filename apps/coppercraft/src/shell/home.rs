//! The Home page: a document tab shown at start when no project was given, with ways in (new,
//! open, examples, Altium import), the last ten projects and the shortcuts to learn first.
//! Recent projects live in the app data folder (recent.txt, one path per line). Dev runs
//! (`COPPERCRAFT_SHOT`) start in the editor unless `COPPERCRAFT_HOME=1`, and never touch Recent.

use super::{Shell, new_project};
use egui::{Align2, Color32, FontId, Rect, RichText, Sense, Stroke, StrokeKind, TextureHandle, Vec2, pos2, vec2};
use std::path::{Path, PathBuf};

const RECENT_MAX: usize = 10;
const COPPER: Color32 = Color32::from_rgb(0xE8, 0x8D, 0x55);
const GOLD: Color32 = Color32::from_rgb(0xD6, 0xAF, 0x5F); // "Craft": the brand mark's gold mid-tone

const EXAMPLES: [(&str, &str, &str); 3] = [
    ("LED Board", "A header, a resistor and an LED on a small two-layer board", new_project::LED_BOARD),
    ("USB LED Board", "USB-C, a 3.3 V LDO, an LED and a button, routed", new_project::USB_LED_BOARD),
    ("RP2040 Hierarchy Demo", "Six schematic sheets and a routed 33-part board", new_project::RP2040_HIERARCHY),
];

const SHORTCUTS: [(&[&str], &str); 5] = [
    (&["P", "P"], "Place a part"),
    (&["P", "W"], "Draw a wire"),
    (&["D", "U"], "Update the PCB from the schematic"),
    (&["P", "T"], "Route a track"),
    (&["T", "D", "R"], "Run the design rule check"),
];

pub struct State {
    /// The Home tab is the one shown.
    pub active: bool,
    recent: Vec<PathBuf>,
    logo: Option<TextureHandle>,
    error: Option<String>,
}

impl State {
    pub fn new(show: bool) -> Self {
        Self { active: show, recent: load_recent(), logo: None, error: None }
    }

    /// Recent projects, newest first.
    pub fn recent(&self) -> &[PathBuf] {
        &self.recent
    }

    /// File > Recent Projects > Clear Recent Projects.
    pub fn clear_recent(&mut self) {
        self.recent.clear();
        if let Some(file) = recent_file() {
            let _ = std::fs::remove_file(file);
        }
    }

    /// Put a project at the top of Recent.
    pub fn remember(&mut self, path: &Path) {
        if std::env::var_os("COPPERCRAFT_SHOT").is_some() || !path.extension().is_some_and(|e| e == "ccprj" || e == "ccsch" || e == "ccpcb") {
            return;
        }
        let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        self.recent.retain(|p| *p != path);
        self.recent.insert(0, path);
        self.recent.truncate(RECENT_MAX);
        if let Some(file) = recent_file() {
            let text: String = self.recent.iter().map(|p| format!("{}\n", p.display())).collect();
            let _ = std::fs::create_dir_all(file.parent().unwrap_or(Path::new("."))).and_then(|_| std::fs::write(&file, text));
        }
    }
}

/// Whether Home shows at start: when no project was given, except in dev runs.
pub fn at_start(open: bool) -> bool {
    match std::env::var("COPPERCRAFT_HOME") {
        Ok(v) => v != "0",
        Err(_) => !open && std::env::var_os("COPPERCRAFT_SHOT").is_none(),
    }
}

fn recent_file() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    eframe::storage_dir("Coppercraft").map(|d| d.join("recent.txt"))
}

fn load_recent() -> Vec<PathBuf> {
    let text = recent_file().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
    text.lines().filter(|l| !l.trim().is_empty()).map(PathBuf::from).take(RECENT_MAX).collect()
}

enum Act {
    New,
    Open,
    Import,
    Example(usize),
    Recent(PathBuf),
    Guide,
}

impl Shell {
    /// Open a project or script by path (also used for files macOS hands the app).
    pub fn open_path(&mut self, path: &Path) {
        self.open(path);
    }

    /// Called when a project opened: remember it and show the editor.
    pub(super) fn home_opened(&mut self, path: &Path) {
        self.home.remember(path);
        self.home.active = false;
        self.home.error = None;
    }

    /// The Home tab at the start of the document tabs.
    pub(super) fn home_tab(&mut self, ui: &mut egui::Ui) {
        let r = ui.selectable_label(self.home.active, "Home");
        if r.clicked() {
            self.home.active = true;
        }
        ui.separator();
    }

    /// File > Home.
    pub(super) fn home_show(&mut self) {
        self.home.active = true;
    }

    /// Draw the Home page in place of the editor; false when another document is shown.
    pub(super) fn home_page(&mut self, ui: &mut egui::Ui) -> bool {
        if !self.home.active {
            return false;
        }
        self.doc_tab_strip(ui);
        self.recovery(&ui.ctx().clone());
        let t = solidcraft_theme::Tokens::get();
        let mut act = None;
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(t.file_background)).show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| act = self.home_body(ui));
        });
        match act {
            None => {}
            Some(Act::New) => self.np_show(),
            Some(Act::Open) => self.dispatch("app.open_project"),
            Some(Act::Import) => {
                if let Some(path) = crate::shell::dialog::FileDialog::new().add_filter("Altium project or document", &["PrjPcb", "SchDoc", "PcbDoc"]).pick_file() {
                    let mut s = coppercraft_engine::Session::default();
                    match s.run("project.import_altium", serde_json::json!({"path": path})) {
                        Ok(v) => {
                            self.np_use(s, format!("imported {} (File > Save Project As to keep it)", path.display()));
                            self.import_notes(&v);
                        }
                        Err(e) => self.home.error = Some(format!("Could not import {}: {e}", path.display())),
                    }
                }
            }
            Some(Act::Example(i)) => {
                self.guard(super::recovery::After::Example(i));
                ui.ctx().request_repaint();
            }
            Some(Act::Guide) => self.dispatch("help.getting_started"),
            Some(Act::Recent(path)) => {
                self.open(&path);
                if self.home.active {
                    self.home.error = self.messages.last().cloned();
                }
            }
        }
        true
    }

    pub(super) fn open_home_example(&mut self, index: usize) {
        let (name, _, source) = EXAMPLES[index];
        match new_project::session_from(&new_project::script(source)) {
            Ok(s) => self.np_use(s, format!("opened the {name} example (File > Save Project As to keep a copy)")),
            Err(e) => self.home.error = Some(format!("The {name} example did not build: {e}")),
        }
    }

    fn home_body(&mut self, ui: &mut egui::Ui) -> Option<Act> {
        let t = solidcraft_theme::Tokens::get();
        let mut act = None;
        let full = ui.available_width();
        let width = full.clamp(640.0, 1180.0);
        let margin = ((full - width) / 2.0).max(24.0);
        let logo = self.home.logo.get_or_insert_with(|| crate::splash::logo_texture(ui.ctx())).id();
        // Sit a little below the top on tall windows rather than hugging the tab bar.
        ui.add_space((ui.available_height() * 0.1).clamp(40.0, 140.0));
        ui.horizontal(|ui| {
            ui.add_space(margin);
            ui.add(egui::Image::new((logo, Vec2::splat(64.0))));
            ui.add_space(14.0);
            ui.vertical(|ui| {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.label(RichText::new("Copper").size(30.0).strong().color(t.text));
                    ui.label(RichText::new("Craft").size(30.0).strong().color(GOLD));
                });
                ui.label(RichText::new(super::home_version_line()).color(t.file_dim));
            });
        });
        ui.add_space(28.0);
        if let Some(e) = &self.home.error {
            ui.horizontal(|ui| {
                ui.add_space(margin);
                ui.label(RichText::new(e).color(solidcraft_theme::Tokens::get().error));
            });
            ui.add_space(12.0);
        }
        let gap = 28.0;
        let col = (width - 2.0 * gap) / 3.0;
        ui.horizontal_top(|ui| {
            ui.add_space(margin);
            ui.spacing_mut().item_spacing.x = gap;
            column(ui, col, |ui| {
                heading(ui, "Start");
                if tile(ui, "new", "New Project", "A folder with a schematic, a board and version control") {
                    act = Some(Act::New);
                }
                if tile(ui, "open", "Open Project", "A .ccprj project, a document or a command script") {
                    act = Some(Act::Open);
                }
                if tile(ui, "import", "Import Altium Project", "A .PrjPcb with its schematics and boards") {
                    act = Some(Act::Import);
                }
                ui.add_space(14.0);
                heading(ui, "Open Example");
                for (i, (name, about, _)) in EXAMPLES.iter().enumerate() {
                    if tile(ui, "board", name, about) {
                        act = Some(Act::Example(i));
                    }
                }
            });
            column(ui, col, |ui| {
                heading(ui, "Recent projects");
                if self.home.recent.is_empty() {
                    ui.label(RichText::new("Projects you create, open or save appear here.").color(t.file_dim));
                }
                for p in &self.home.recent {
                    if recent_row(ui, p) {
                        act = Some(Act::Recent(p.clone()));
                    }
                }
            });
            column(ui, col, |ui| {
                heading(ui, "Getting started");
                ui.label(RichText::new("Shortcuts are key sequences: press the letters one after another, in the editor.").color(t.file_dim));
                ui.add_space(8.0);
                for (keys, what) in SHORTCUTS {
                    shortcut_row(ui, keys, what);
                }
                shortcut_row(ui, &["File", "Fabrication Outputs"], "Gerber and drill files for the fab");
                if ui.link("Step-by-step guide: Help > Getting Started").clicked() {
                    act = Some(Act::Guide);
                }
            });
        });
        ui.add_space(40.0);
        act
    }
}

fn column(ui: &mut egui::Ui, w: f32, body: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(vec2(w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
        ui.set_width(w);
        ui.spacing_mut().item_spacing.y = 8.0;
        body(ui);
    });
}

fn heading(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text.to_uppercase()).size(11.5).strong().color(solidcraft_theme::Tokens::get().file_dim));
    ui.add_space(2.0);
}

/// A clickable card with a glyph, a title and one line of help.
fn tile(ui: &mut egui::Ui, glyph: &str, title: &str, about: &str) -> bool {
    let t = solidcraft_theme::Tokens::get();
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 58.0), Sense::click());
    let hover = resp.hovered();
    let p = ui.painter();
    p.rect(r, 6.0, if hover { t.file_rail_hover } else { t.file_surface }, Stroke::new(1.0, if hover { COPPER } else { t.file_border }), StrokeKind::Inside);
    let icon = Rect::from_center_size(pos2(r.left() + 30.0, r.center().y), Vec2::splat(22.0));
    paint_glyph(p, icon, glyph, if hover { COPPER } else { t.icon });
    p.text(pos2(r.left() + 56.0, r.top() + 19.0), Align2::LEFT_CENTER, title, FontId::proportional(14.0), t.text);
    let about = egui::WidgetText::from(RichText::new(about).size(12.0).color(t.file_dim)).into_galley(ui, Some(egui::TextWrapMode::Truncate), r.width() - 66.0, egui::TextStyle::Body);
    ui.painter().galley(pos2(r.left() + 56.0, r.top() + 31.0), about, t.file_dim);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

fn recent_row(ui: &mut egui::Ui, path: &Path) -> bool {
    let t = solidcraft_theme::Tokens::get();
    let missing = !path.exists();
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::click());
    if resp.hovered() && !missing {
        ui.painter().rect_filled(r, 5.0, t.file_rail_hover);
    }
    let name = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let home = std::env::var("HOME").unwrap_or_default();
    let dir = path.parent().map(|d| d.display().to_string()).unwrap_or_default();
    let dir = if !home.is_empty() && dir.starts_with(&home) { format!("~{}", &dir[home.len()..]) } else { dir };
    paint_glyph(ui.painter(), Rect::from_center_size(pos2(r.left() + 16.0, r.center().y), Vec2::splat(16.0)), "board", if missing { t.file_dim } else { COPPER });
    let ink = if missing { t.file_dim } else { t.text };
    ui.painter().text(pos2(r.left() + 34.0, r.top() + 13.0), Align2::LEFT_CENTER, if missing { format!("{name} (missing)") } else { name }, FontId::proportional(13.5), ink);
    let dir = egui::WidgetText::from(RichText::new(dir).size(11.5).color(t.file_dim)).into_galley(ui, Some(egui::TextWrapMode::Truncate), r.width() - 40.0, egui::TextStyle::Body);
    ui.painter().galley(pos2(r.left() + 34.0, r.top() + 22.0), dir, t.file_dim);
    let resp = resp.on_hover_text(path.display().to_string());
    !missing && resp.clicked()
}

/// Key caps for a chord, or a menu path, then what it does.
pub(super) fn shortcut_row(ui: &mut egui::Ui, keys: &[&str], what: &str) {
    let t = solidcraft_theme::Tokens::get();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let menu = keys.iter().any(|k| k.len() > 1);
        for (i, k) in keys.iter().enumerate() {
            if menu && i > 0 {
                ui.label(RichText::new(">").color(t.file_dim));
            }
            let font = FontId::monospace(12.0);
            let w = ui.fonts_mut(|f| f.layout_no_wrap(k.to_string(), font.clone(), Color32::WHITE).size().x).max(12.0) + 12.0;
            let (r, _) = ui.allocate_exact_size(vec2(w, 22.0), Sense::hover());
            ui.painter().rect(r, 4.0, t.file_surface, Stroke::new(1.0, t.file_border), StrokeKind::Inside);
            ui.painter().line_segment([r.left_bottom() + vec2(3.0, -1.5), r.right_bottom() + vec2(-3.0, -1.5)], Stroke::new(1.0, t.file_border));
            ui.painter().text(r.center() - vec2(0.0, 1.0), Align2::CENTER_CENTER, *k, font, t.text);
        }
        ui.add_space(8.0);
        ui.label(what);
    });
}

/// Simple line glyphs for the Home page.
fn paint_glyph(p: &egui::Painter, r: Rect, glyph: &str, ink: Color32) {
    let s = Stroke::new(1.6, ink);
    let at = |x: f32, y: f32| pos2(r.left() + x * r.width(), r.top() + y * r.height());
    match glyph {
        "new" => {
            p.rect_stroke(Rect::from_min_max(at(0.15, 0.05), at(0.75, 0.95)), 2.0, s, StrokeKind::Middle);
            p.line_segment([at(0.75, 0.62), at(0.75, 0.98)], Stroke::new(2.0, COPPER));
            p.line_segment([at(0.57, 0.80), at(0.93, 0.80)], Stroke::new(2.0, COPPER));
        }
        "open" => {
            p.line(vec![at(0.05, 0.85), at(0.05, 0.15), at(0.35, 0.15), at(0.45, 0.28), at(0.85, 0.28), at(0.85, 0.42)], s);
            p.line(vec![at(0.05, 0.85), at(0.22, 0.42), at(0.98, 0.42), at(0.80, 0.85), at(0.05, 0.85)], s);
        }
        "import" => {
            p.rect_stroke(Rect::from_min_max(at(0.30, 0.05), at(0.95, 0.95)), 2.0, s, StrokeKind::Middle);
            p.line_segment([at(0.02, 0.50), at(0.62, 0.50)], s);
            p.line(vec![at(0.45, 0.33), at(0.62, 0.50), at(0.45, 0.67)], s);
        }
        _ => {
            // A board: an outline with a trace and a via.
            p.rect_stroke(Rect::from_min_max(at(0.05, 0.12), at(0.95, 0.88)), 3.0, s, StrokeKind::Middle);
            p.line(vec![at(0.22, 0.66), at(0.45, 0.66), at(0.62, 0.40)], Stroke::new(1.8, COPPER));
            p.circle_stroke(at(0.70, 0.36), r.width() * 0.09, Stroke::new(1.6, COPPER));
        }
    }
}
