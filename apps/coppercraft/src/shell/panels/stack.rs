//! The Layer Stack Manager's Stackup tab: the board-wide settings, the table of rows and, when
//! the window has room, the cross-section beside it ([`stack_draw`](super::stack_draw)). The
//! drawing is made from the board each frame, so it follows every edit; hovering or clicking a
//! band lights its row and the other way round. Every edit runs `pcb.stackup` or `pcb.stackup.layer`.

use super::stack_draw::{self as draw, oz};
use super::{cell, len_text, swatch};
use crate::shell::Shell;
use crate::view;
use coppercraft_model::pcb::{self, StackKind};
use egui::{Color32, Sense, Ui, vec2};
use serde_json::{Value, json};
use std::collections::HashMap;

type Ops = Vec<(&'static str, Value)>;

/// The height of a label line in the drawing, and the space kept between it and the table.
const LINE: f32 = 16.0;
const GAP: f32 = 16.0;

/// What the table and the drawing tell each other within a frame.
struct Link {
    /// The row the pointer was on last frame and the row clicked.
    hover: Option<usize>,
    pick: Option<usize>,
    /// Scroll the table to the picked row: it was picked in the drawing.
    reveal: bool,
    /// The row the pointer is on this frame.
    over: Option<usize>,
    /// The Dk values to mark.
    assumed: draw::Assumed,
}

/// A bare number typed into a length cell is in the current units.
fn typed_len(t: String, mm: bool) -> String {
    if t.trim().parse::<f64>().is_ok() { format!("{}{}", t.trim(), if mm { "mm" } else { "mil" }) } else { t }
}

fn is_copper(l: &pcb::StackLayer) -> bool {
    matches!(l.kind, StackKind::Signal | StackKind::Plane)
}

/// The row above the table: copper count, presets, finished thickness and copper weights.
/// True when the stackup picker is asked for.
fn stack_bar(ui: &mut Ui, b: &pcb::Board, bi: usize, mm: bool, cells: &mut HashMap<String, String>, ops: &mut Ops) -> bool {
    let stack = &b.stack.layers;
    let cu = b.stack.copper_count();
    ui.horizontal(|ui| {
        ui.strong("Layer Stack");
        ui.weak(stack.len().to_string());
        ui.separator();
        ui.weak("Copper layers");
        for n in [2usize, 4, 6, 8] {
            if ui.selectable_label(cu == n, n.to_string()).on_hover_text(format!("Rebuild the stack with {n} copper layers, keeping the finished thickness")).clicked() && cu != n {
                ops.push(("pcb.stackup", json!({"board": bi, "layers": n})));
            }
        }
        let (text, hover) = preset(b);
        let choose = ui.button(text).on_hover_text(hover).clicked();
        ui.separator();
        ui.weak("Finished");
        if let Some(t) = cell(ui, cells, "stack:total".into(), &len_text(b.thickness(), mm), 70.0) {
            ops.push(("pcb.stackup", json!({"board": bi, "thickness": typed_len(t, mm)})));
        }
        ui.weak("Outer copper");
        let outer = stack.iter().find(|l| is_copper(l)).map_or(35_000, |l| l.thickness);
        if let Some(t) = cell(ui, cells, "stack:outer".into(), &oz(outer), 50.0) {
            ops.push(("pcb.stackup", json!({"board": bi, "copper": t})));
        }
        if cu > 2 {
            ui.weak("Inner");
            let inner = stack.iter().filter(|l| is_copper(l)).nth(1).map_or(35_000, |l| l.thickness);
            if let Some(t) = cell(ui, cells, "stack:inner".into(), &oz(inner), 50.0) {
                ops.push(("pcb.stackup", json!({"board": bi, "inner_copper": t})));
            }
        }
        choose
    }).inner
}

/// The button that opens the stackup picker: the stackup the board has, if one was chosen.
fn preset(b: &pcb::Board) -> (String, String) {
    let Some(s) = &b.stackup else { return ("Preset".into(), "Choose a fab's published stackup, or one that several fabs can make".into()) };
    let whole = format!("{}{}{}", s.fab, if s.fab.is_empty() { "" } else { " " }, s.name);
    let short = if s.name.chars().count() > 34 { s.name.chars().take(33).collect() } else { s.name.clone() };
    (format!("Stackup: {short}{}…", if s.changed { " (changed)" } else { "" }), format!("{whole}{}. Click to choose another.", if s.changed { ", with changes made here" } else { "" }))
}

/// Under the table: what to check before ordering a board with this stackup.
fn stack_note(ui: &mut Ui, b: &pcb::Board, assumed: bool) {
    let t = solidcraft_theme::Tokens::get();
    let Some(s) = b.stackup.as_ref().filter(|s| s.fab.is_empty() || assumed) else { return };
    let mut job = egui::text::LayoutJob::default();
    let font = egui::TextStyle::Body.resolve(ui.style());
    let (head, tail) = if s.fab.is_empty() {
        ("Any-fab stackup: thickness and Dk differ from fab to fab. ".to_string(), "Choose your fab's own stackup before you order controlled impedance.".to_string())
    } else {
        (String::new(), format!("{} gives none for them, so check the widths with the fab before you order controlled impedance.", s.fab))
    };
    let amber = if !assumed { "" } else if s.fab.is_empty() { "Dk values are assumed. " } else { "The Dk values in amber are assumed. " };
    for (text, ink) in [(head.as_str(), t.text), (amber, t.warning), (tail.as_str(), t.text)] {
        job.append(text, 0.0, egui::TextFormat::simple(font.clone(), ink));
    }
    ui.add_space(8.0);
    ui.horizontal_top(|ui| {
        crate::shell::dialog::mark(ui, crate::shell::dialog::Mark::Warning, 16.0);
        ui.add(egui::Label::new(job).wrap());
    });
}

/// The cells of row `i` after its number.
fn stack_row(ui: &mut Ui, b: &pcb::Board, bi: usize, (i, amber): (usize, bool), mm: bool, cells: &mut HashMap<String, String>, ops: &mut Ops) {
    let l = &b.stack.layers[i];
    let set = |k: &str, v: Value| ("pcb.stackup.layer", json!({"board": bi, "layer": i, k: v}));
    let copper = is_copper(l);
    ui.horizontal(|ui| {
        swatch(ui, l.layer.map(|x| view::layer_color(x, b.stack.copper_count())).unwrap_or(Color32::from_gray(0x70)));
        if let Some(t) = cell(ui, cells, format!("stack:{i}:name"), &l.name, 110.0) {
            ops.push(set("name", t.into()));
        }
    });
    if copper {
        let mut plane = l.kind == StackKind::Plane;
        egui::ComboBox::from_id_salt(("stack_kind", i)).selected_text(if plane { "Plane" } else { "Signal" }).width(70.0).show_ui(ui, |ui| {
            ui.selectable_value(&mut plane, false, "Signal");
            ui.selectable_value(&mut plane, true, "Plane");
        });
        if plane != (l.kind == StackKind::Plane) {
            ops.push(set("kind", (if plane { "plane" } else { "signal" }).into()));
        }
    } else {
        ui.label(match l.kind {
            StackKind::Dielectric => "Dielectric",
            StackKind::SolderMask => "Solder mask",
            StackKind::Overlay => "Silkscreen",
            StackKind::Paste => "Paste",
            _ => "",
        });
    }
    if let Some(t) = cell(ui, cells, format!("stack:{i}:mat"), &l.material, 100.0) {
        ops.push(set("material", t.into()));
    }
    let shown = if copper { oz(l.thickness) } else { len_text(l.thickness, mm) };
    if let Some(t) = cell(ui, cells, format!("stack:{i}:t"), &shown, 70.0) {
        ops.push(set("thickness", (if copper && t.trim().parse::<f64>().is_ok() { format!("{}oz", t.trim()) } else { typed_len(t, mm) }).into()));
    }
    if l.kind == StackKind::Dielectric {
        let typed = ui.scope(|ui| {
            if amber {
                ui.visuals_mut().override_text_color = Some(solidcraft_theme::Tokens::get().warning);
            }
            let typed = cell(ui, cells, format!("stack:{i}:dk"), &l.dielectric_constant.map(|d| format!("{d:.2}")).unwrap_or_default(), 44.0);
            if amber {
                ui.interact(ui.min_rect(), ui.scope_id().with("assumed"), Sense::hover()).on_hover_text("Assumed: the fab gives no Dk for this. Type the real one when you know it.");
            }
            typed
        }).inner;
        if let Some(t) = typed {
            ops.push(set("dk", t.trim().parse::<f64>().map_or(Value::from(t.as_str()), Value::from)));
        }
    } else {
        ui.label("");
    }
}

/// The table, one row per stack layer. A row lights when it is picked or the pointer is on it or
/// on its band, and a click anywhere in it picks it. Returns the table's own width.
fn stack_table(ui: &mut Ui, b: &pcb::Board, bi: usize, mm: bool, cells: &mut HashMap<String, String>, ops: &mut Ops, link: &mut Link) -> f32 {
    let t = solidcraft_theme::Tokens::get();
    let pointer = ui.input(|i| (i.pointer.hover_pos(), i.pointer.primary_clicked()));
    let grid = egui::Grid::new("stack").striped(true).num_columns(6).spacing(vec2(14.0, 3.0)).show(ui, |ui| {
        for h in ["#", "Name", "Type", "Material", "Thickness", "Dk"] {
            ui.strong(h);
        }
        ui.end_row();
        for i in 0..b.stack.layers.len() {
            let top = ui.min_rect().bottom();
            let back = ui.painter().add(egui::Shape::Noop);
            ui.weak(i.to_string());
            stack_row(ui, b, bi, (i, link.assumed.at(i)), mm, cells, ops);
            let all = ui.min_rect();
            let row = egui::Rect::from_min_max(egui::pos2(all.left() - 4.0, top + 1.0), egui::pos2(all.right() + 4.0, all.bottom() + 2.0));
            ui.end_row();
            if pointer.0.is_some_and(|p| row.contains(p)) && ui.clip_rect().contains(pointer.0.unwrap_or_default()) {
                link.over = Some(i);
                if pointer.1 {
                    link.pick = Some(i);
                }
            }
            let fill = if link.pick == Some(i) { Some(t.accent_soft) } else if link.hover == Some(i) { Some(t.hover) } else { None };
            if let Some(fill) = fill {
                ui.painter().set(back, egui::Shape::rect_filled(row, 2.0, fill));
            }
            if link.reveal && link.pick == Some(i) {
                ui.scroll_to_rect(row, None);
            }
        }
    });
    ui.scope(|ui| {
        ui.set_max_width(grid.response.rect.width());
        stack_note(ui, b, link.assumed.any());
    });
    grid.response.rect.width()
}

/// The drawing's colours: copper and paste in their layer colours, the board material, mask,
/// silkscreen and plating as the 3D view shows this board's fab settings.
/// `stack` is the board's, or one it could have.
pub(in crate::shell) fn colors(b: &pcb::Board, stack: &pcb::LayerStack, assumed: draw::Assumed) -> draw::Colors {
    let t = solidcraft_theme::Tokens::get();
    let look = coppercraft_3d::Look::of(b);
    let rgb = |c: coppercraft_3d::Rgb, k: f32| Color32::from_rgb(c.0, c.1, c.2).lerp_to_gamma(Color32::WHITE, k);
    let cu = stack.copper_count();
    let rows = stack.layers.iter().map(|l| match l.kind {
        StackKind::Dielectric => rgb(look.core, if l.ply == Some(pcb::Ply::Prepreg) { 0.3 } else { 0.0 }),
        StackKind::SolderMask => rgb(look.mask, 0.0),
        StackKind::Overlay => rgb(look.silk, 0.0),
        _ => l.layer.map(|x| view::layer_color(x, cu)).unwrap_or(Color32::from_gray(0x70)),
    });
    draw::Colors { rows: rows.collect(), plating: rgb(look.finish, 0.0), page: t.file_background, ink: t.form_ink, dim: t.form_dim, accent: t.accent, accent_soft: t.accent_soft, hover: t.hover, amber: t.warning, assumed }
}

impl Shell {
    /// The Layer Stack Manager: the copper count, finished thickness and copper weights for the
    /// whole board, and each layer's name, kind, material, thickness and Dk, all as commands.
    pub(in crate::shell) fn pn_stack(&mut self, ui: &mut Ui, bi: usize) {
        // Altium's two tabs: the stack itself, and impedance profiles solved from it.
        let tab = egui::Id::unique("layer_stack_tab");
        let mut impedance: bool = ui.data(|d| d.get_temp(tab)).unwrap_or(false);
        ui.horizontal(|ui| {
            ui.selectable_value(&mut impedance, false, "Stackup");
            ui.selectable_value(&mut impedance, true, "Impedance");
        });
        ui.data_mut(|d| d.insert_temp(tab, impedance));
        ui.separator();
        if impedance {
            return self.pn_impedance(ui, bi);
        }
        let Some(b) = self.session.project.boards.get(bi) else { return };
        let (mm, stack) = (self.units_mm, &b.stack.layers);
        let mut ops: Ops = vec![];
        let assumed = draw::Assumed::new(stack, b.stackup.as_ref().map_or(&[], |s| &s.assumed));
        let mut link = Link { hover: self.pn.stack_hover, pick: self.pn.stack_pick.filter(|p| *p < stack.len()), reveal: std::mem::take(&mut self.pn.stack_reveal), over: None, assumed };
        let cells = &mut self.pn.cells;
        let choose = stack_bar(ui, b, bi, mm, cells, &mut ops);
        if stack.is_empty() {
            ui.weak("This board has no stack yet: pick a copper layer count above");
        }
        // The drawing takes what the table leaves; with less than it needs it is not shown.
        let width_id = egui::Id::unique("layer_stack_table_width");
        let table: f32 = ui.data(|d| d.get_temp(width_id)).unwrap_or(540.0);
        let room = ui.available_size();
        let size = vec2((room.x - table - GAP).min(640.0), (room.y - 96.0).clamp(220.0, 760.0));
        let drawn = draw::Drawn::new(b, &b.stack);
        let marks = draw::Assumed::new(&drawn.stack.layers, b.stackup.as_ref().map_or(&[], |s| &s.assumed));
        let lay = draw::fit(ui, &drawn.stack.layers, &draw::blind_spans(b), size, LINE, mm, &marks);
        ui.horizontal_top(|ui| {
            let own = ui.allocate_ui(vec2(if lay.is_some() { table } else { room.x }, room.y), |ui| {
                egui::ScrollArea::both().id_salt("layer-stack-table").show(ui, |ui| ui.vertical(|ui| stack_table(ui, b, bi, mm, cells, &mut ops, &mut link)).inner).inner
            });
            ui.data_mut(|d| d.insert_temp(width_id, own.inner + 24.0));
            let Some(lay) = &lay else { return };
            ui.add_space(GAP);
            let (rect, resp) = ui.allocate_exact_size(lay.size, Sense::click());
            let over = resp.hover_pos().and_then(|p| lay.row_at((p - rect.min).to_pos2())).and_then(|i| drawn.own(i));
            if resp.clicked() {
                // A second click on the same band lets it go.
                link.pick = over.filter(|o| Some(*o) != link.pick);
                self.pn.stack_reveal = link.pick.is_some();
            }
            link.over = link.over.or(over);
            draw::paint(&ui.painter_at(rect), rect.min, lay, &drawn.stack.layers, &colors(b, &drawn.stack, marks), mm, &len_text(b.thickness(), mm), link.over.and_then(|i| drawn.drawn(i)), link.pick.and_then(|i| drawn.drawn(i)));
        });
        (self.pn.stack_hover, self.pn.stack_pick) = (link.over, link.pick);
        self.engine_each(ops);
        if choose {
            self.stackup_open(bi);
        }
    }
}
