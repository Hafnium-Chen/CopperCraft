//! The Error Reporting and Connection Matrix tabs of Project Options. The first tab (Options) is
//! drawn by the caller. Every change is an sch.erc.* command.

use coppercraft_connect::erc_options::{ErcOptions, KINDS, Level};
use coppercraft_model::Param;
use coppercraft_model::sch::PinType;
use eframe::egui::{self, Color32};
use serde_json::{Value, json};

const TABS: [&str; 3] = ["Options", "Error Reporting", "Connection Matrix"];
const LEVELS: [Level; 4] = [Level::NoReport, Level::Warning, Level::Error, Level::Fatal];
const PINS: [(PinType, &str); 9] = [
    (PinType::Input, "Input"),
    (PinType::Io, "IO"),
    (PinType::Output, "Output"),
    (PinType::OpenCollector, "Open Collector"),
    (PinType::Passive, "Passive"),
    (PinType::HiZ, "HiZ"),
    (PinType::OpenEmitter, "Open Emitter"),
    (PinType::Power, "Power"),
    (PinType::PowerOutput, "Power Output"),
];

type Commands = Vec<(&'static str, Value)>;

fn colour(l: Level) -> Color32 {
    match l {
        Level::NoReport => Color32::from_rgb(70, 160, 80),
        Level::Warning => Color32::from_rgb(230, 200, 50),
        Level::Error => Color32::from_rgb(235, 135, 35),
        Level::Fatal => Color32::from_rgb(200, 45, 45),
    }
}

fn next(l: Level) -> Level {
    LEVELS[(LEVELS.iter().position(|x| *x == l).unwrap_or(0) + 1) % LEVELS.len()]
}

/// The tab bar and the chosen ERC tab; false when the Options tab is the one to draw.
pub(super) fn show(ui: &mut egui::Ui, params: &[Param], out: &mut Commands) -> bool {
    let id = egui::Id::new("project_options_tab");
    let mut tab = ui.data(|d| d.get_temp::<usize>(id)).unwrap_or(0);
    ui.horizontal(|ui| {
        for (i, name) in TABS.iter().enumerate() {
            if ui.selectable_label(tab == i, *name).clicked() {
                tab = i;
            }
        }
    });
    ui.data_mut(|d| d.insert_temp(id, tab));
    ui.separator();
    let options = ErcOptions::from_params(params);
    match tab {
        1 => reporting(ui, &options, out),
        2 => matrix(ui, &options, out),
        _ => return false,
    }
    true
}

fn reporting(ui: &mut egui::Ui, options: &ErcOptions, out: &mut Commands) {
    if ui.button("Set To Defaults").clicked() {
        out.push(("sch.erc.reset", json!({"section": "error_reporting"})));
    }
    egui::ScrollArea::vertical().auto_shrink([false, true]).max_height(ui.ctx().content_rect().height() * 0.6).show(ui, |ui| {
        egui::Grid::new("erc_levels").num_columns(2).striped(true).spacing([24.0, 4.0]).show(ui, |ui| {
            ui.strong("Violation");
            ui.strong("Report Mode");
            ui.end_row();
            for k in KINDS {
                let (kind, default) = (k.id, k.level);
                ui.label(k.name).on_hover_text(k.plain);
                let set = options.levels.get(kind).copied();
                let shown = set.or(default);
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
                    if let Some(l) = shown {
                        ui.painter().rect_filled(rect, 2.0, colour(l));
                    }
                    egui::ComboBox::from_id_salt(("erc_level", kind)).width(120.0).selected_text(shown.map_or("From matrix", Level::name)).show_ui(ui, |ui| {
                        let from_matrix = default.is_none().then_some(None);
                        for choice in from_matrix.into_iter().chain(LEVELS.map(Some)) {
                            if ui.selectable_label(shown == choice, choice.map_or("From matrix", Level::name)).clicked() && shown != choice {
                                // The built-in level is stored as nothing.
                                let level = if choice == default { "Default" } else { choice.map_or("Default", Level::name) };
                                out.push(("sch.erc.set_level", json!({"kind": kind, "level": level})));
                            }
                        }
                    });
                });
                ui.end_row();
            }
        });
    });
}

/// Altium's triangle: each pair once, the column names standing above the grid.
fn matrix(ui: &mut egui::Ui, options: &ErcOptions, out: &mut Commands) {
    ui.horizontal(|ui| {
        if ui.button("Set To Defaults").clicked() {
            out.push(("sch.erc.reset", json!({"section": "connection_matrix"})));
        }
        for l in LEVELS {
            ui.add_space(8.0);
            let (rect, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
            ui.painter().rect_filled(rect, 2.0, colour(l));
            ui.label(l.name());
        }
    });
    ui.label(egui::RichText::new("Click a square to change how two pin types on one net are reported.").small());
    let (cell, left, top) = (22.0, 110.0, 100.0);
    let size = egui::vec2(left + cell * PINS.len() as f32 + 4.0, top + cell * PINS.len() as f32 + 4.0);
    let (area, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let painter = ui.painter_at(area);
    let (font, ink) = (egui::TextStyle::Body.resolve(ui.style()), ui.visuals().text_color());
    let corner = area.min + egui::vec2(left, top);
    for (a, &(row, row_name)) in PINS.iter().enumerate() {
        let y = corner.y + cell * a as f32;
        painter.text(egui::pos2(corner.x - 6.0, y + cell / 2.0), egui::Align2::RIGHT_CENTER, row_name, font.clone(), ink);
        // Reading upwards, so the names fit over their columns.
        let galley = painter.layout_no_wrap(row_name.to_string(), font.clone(), ink);
        let at = egui::pos2(corner.x + cell * a as f32 + (cell - galley.size().y) / 2.0, corner.y - 6.0);
        painter.add(egui::epaint::TextShape::new(at, galley, ink).with_angle(-std::f32::consts::FRAC_PI_2));
        for (b, &(column, column_name)) in PINS.iter().enumerate().take(a + 1) {
            let rect = egui::Rect::from_min_size(egui::pos2(corner.x + cell * b as f32, y), egui::Vec2::splat(cell)).shrink(1.5);
            let level = options.pins(row, column);
            let r = ui.interact(rect, ui.id().with(("erc_cell", a, b)), egui::Sense::click()).on_hover_text(format!("{row_name} and {column_name}: {}\nClick for {}", level.name(), next(level).name()));
            painter.rect_filled(rect, 2.0, colour(level));
            if r.hovered() {
                painter.rect_stroke(rect, 2.0, egui::Stroke::new(1.5, ink), egui::StrokeKind::Outside);
            }
            if r.clicked() {
                out.push(("sch.erc.set_matrix", json!({"a": row_name, "b": column_name, "level": next(level).name()})));
            }
        }
    }
}
