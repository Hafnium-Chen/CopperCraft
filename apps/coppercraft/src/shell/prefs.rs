//! Tools > Preferences, laid out as in Altium: a category tree on the left, the page on the right,
//! and OK / Cancel / Apply. Stored as prefs.json in the app data folder. Covers the default units,
//! the schematic and PCB snap grids, the autosave interval, the theme (dark only for now) and the
//! keymap, shown read-only. Dev: `COPPERCRAFT_PREFS=<page>` (general, autosave, keys, schematic,
//! pcb) opens the dialog on that page; dev runs never write the file.

use super::Shell;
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
}

impl Default for Prefs {
    fn default() -> Self {
        Self { units_mm: true, sheet_grid: super::tools::SHEET_GRID, board_grid: super::tools::BOARD_GRID, autosave_secs: 60 }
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

pub fn board_grid() -> Coord {
    get().board_grid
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
    let d = Prefs::default();
    let Some(v) = file().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()) else { return d };
    let pick = |key: &str, allowed: &[Coord], default: Coord| v[key].as_i64().filter(|g| allowed.contains(g)).unwrap_or(default);
    Prefs {
        units_mm: v["units"].as_str().map_or(d.units_mm, |u| u == "mm"),
        sheet_grid: pick("sheet_grid_nm", &SHEET_GRIDS.map(|g| g.0), d.sheet_grid),
        board_grid: pick("board_grid_nm", &BOARD_GRIDS.map(|g| g.0), d.board_grid),
        autosave_secs: v["autosave_seconds"].as_u64().filter(|s| AUTOSAVE.iter().any(|a| a.0 == *s)).unwrap_or(d.autosave_secs),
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
    let v = json!({"units": if p.units_mm { "mm" } else { "mil" }, "sheet_grid_nm": p.sheet_grid, "board_grid_nm": p.board_grid, "autosave_seconds": p.autosave_secs, "theme": "dark"});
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
    ("Schematic", &[(Page::Schematic, "Grids")]),
    ("PCB Editor", &[(Page::Pcb, "Grids")]),
];

#[derive(Default)]
pub struct Dialog {
    /// The edited copy while the dialog is open.
    draft: Option<Prefs>,
    page: Page,
    filter: String,
    error: Option<String>,
}

impl Shell {
    pub(super) fn prefs_show(&mut self) {
        self.prefs_ui = Dialog { draft: Some(get()), ..Default::default() };
    }

    fn prefs_apply(&mut self, p: Prefs) {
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
                    apply |= ui.add_enabled(p != get(), egui::Button::new("Apply")).clicked();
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
                title(ui, "Schematic Grids", "Parts, wires and labels snap to this grid. Part pins sit on 100 mil, so finer grids are for drawing and text.");
                egui::Grid::new("prefs-sch").num_columns(2).spacing([16.0, 10.0]).show(ui, |ui| {
                    ui.label("Snap grid");
                    choose(ui, "prefs-sheet-grid", &mut p.sheet_grid, &SHEET_GRIDS);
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
            Page::Keys => {
                title(ui, "Keyboard Shortcuts", "Key sequences follow Altium: press the letters one after another. Read-only for now.");
                ui.add(egui::TextEdit::singleline(&mut self.prefs_ui.filter).hint_text("Filter by command or keys").desired_width(f32::INFINITY));
                ui.add_space(6.0);
                let filter = self.prefs_ui.filter.to_lowercase();
                let mut rows: Vec<(String, String, &'static str)> = self
                    .keys
                    .map
                    .bindings
                    .iter()
                    .map(|b| {
                        let keys = b.keys.iter().map(|s| s.to_string()).collect::<Vec<_>>().join(", ");
                        let what = self.label_of(&b.command).unwrap_or_else(|| super::keys::humanize(&b.command));
                        let ctx = match b.context {
                            cf_keymap::Context::Any => "All",
                            cf_keymap::Context::Schematic => "Schematic",
                            cf_keymap::Context::Pcb => "PCB",
                        };
                        (what, keys, ctx)
                    })
                    .filter(|r| filter.is_empty() || r.0.to_lowercase().contains(&filter) || r.1.to_lowercase().contains(&filter))
                    .collect();
                rows.sort_by(|a, b| a.2.cmp(b.2).then(a.0.cmp(&b.0)));
                rows.dedup();
                egui::ScrollArea::vertical().max_height(ui.available_height() - 8.0).show(ui, |ui| {
                    egui::Grid::new("prefs-keys").num_columns(3).striped(true).spacing([18.0, 4.0]).show(ui, |ui| {
                        for h in ["Command", "Keys", "Editor"] {
                            ui.label(RichText::new(h).strong());
                        }
                        ui.end_row();
                        for (what, keys, ctx) in &rows {
                            ui.label(what);
                            ui.monospace(keys);
                            ui.label(RichText::new(*ctx).color(t.form_dim));
                            ui.end_row();
                        }
                    });
                });
            }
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
