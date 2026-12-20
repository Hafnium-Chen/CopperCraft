//! The PCB Properties panel with nothing selected, as in Altium: Search, the Selection Filter,
//! Snap Options and Snapping Distance, the Grid Manager and Board Information, in the order of
//! `ui/panel_fields.txt` (`[pcb.board]`). The filter, snap and visible-grid settings are app-wide,
//! like Altium's, and are read by picking, box selection, snapping and the canvas grid.

use super::{Shell, panel_fields, soon};
use crate::view;
use cf_model::geom::{Coord, Point, Rect};
use cf_model::pcb;
use serde_json::json;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU16, AtomicU32, Ordering::Relaxed};

/// The Selection Filter buttons, in Altium's order. A bit of [`filter`] per button.
pub const OBJECTS: [&str; 13] = ["Components", "3D Bodies", "Keepouts", "Tracks", "Arcs", "Pads", "Vias", "Regions", "Polygons", "Fills", "Texts", "Rooms", "Other"];
pub const ALL: u16 = (1 << OBJECTS.len()) - 1;
static FILTER: AtomicU16 = AtomicU16::new(ALL);

/// The Selection Filter: bit `i` on means objects of `OBJECTS[i]` can be picked.
pub fn filter() -> u16 {
    FILTER.load(Relaxed)
}

/// The Selection Filter button a board item belongs to (an index into [`OBJECTS`]).
pub fn object_of(k: &pcb::Kind) -> usize {
    use pcb::Kind::*;
    let keepout = |l: &pcb::Layer| *l == pcb::Layer::KeepOut;
    match k {
        Track { layer, .. } | Arc { layer, .. } | Fill { layer, .. } | Region { layer, .. } if keepout(layer) => 2,
        Region { kind: pcb::RegionKind::KeepOut, .. } => 2,
        Track { .. } => 3,
        Arc { .. } => 4,
        Pad(_) => 5,
        Via(_) => 6,
        Region { .. } => 7,
        Pour(_) => 8,
        Fill { .. } => 9,
        Text(_) => 10,
    }
}

fn on(f: u16, i: usize) -> bool {
    f & (1 << i) != 0
}

/// The board item or component at `q` that the filter `f` lets through.
pub fn pick(b: &pcb::Board, q: Point, tol: Coord, f: u16) -> Option<u64> {
    if f == ALL {
        return view::pick_board(b, q, tol);
    }
    let mut c = b.clone();
    c.items.retain(|i| on(f, object_of(&i.kind)));
    if !on(f, 0) {
        c.components.clear();
    }
    view::pick_board(&c, q, tol)
}

/// The items and components wholly inside `r` that the filter `f` lets through (box selection).
pub fn inside(b: &pcb::Board, r: Rect, f: u16) -> Vec<u64> {
    let within = |bb: Rect| !bb.is_empty() && r.contains(bb.min) && r.contains(bb.max);
    let items = b.items.iter().filter(|i| on(f, object_of(&i.kind))).map(|i| i.id.0).filter(|id| view::board_item_box(b, *id).is_some_and(within));
    let parts = b.components.iter().filter(|_| on(f, 0)).filter(|c| within(view::footprint_box(c))).map(|c| c.id.0);
    items.chain(parts).collect()
}

/// The box being dragged out on the board, from `a` to the cursor `b`.
pub fn draw_box(p: &egui::Painter, xf: &view::Xf, a: Point, b: Point) {
    let r = egui::Rect::from_two_pos(xf.p(a), xf.p(b));
    let blue = egui::Color32::from_rgb(0x00, 0xB4, 0xFF);
    p.rect_filled(r, 0.0, blue.gamma_multiply(0.12));
    p.rect_stroke(r, 0.0, egui::Stroke::new(1.0, blue), egui::StrokeKind::Inside);
}

/// Snap Options and Snapping Distance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Snap {
    pub grids: bool,
    pub axes: bool,
    pub objects: bool,
    /// How far from a pad, via or track end the cursor jumps onto it.
    pub distance: Coord,
    /// How far from a pad, via or track end in x or y the cursor lines up with it (Snap To Axes).
    pub axis_range: Coord,
}

static GRIDS: AtomicBool = AtomicBool::new(true);
static AXES: AtomicBool = AtomicBool::new(false);
static OBJECTS_ON: AtomicBool = AtomicBool::new(true);
/// 8 mil and 20 mil, Altium's defaults.
static DISTANCE: AtomicI64 = AtomicI64::new(203_200);
static AXIS_RANGE: AtomicI64 = AtomicI64::new(508_000);

pub fn snap() -> Snap {
    Snap { grids: GRIDS.load(Relaxed), axes: AXES.load(Relaxed), objects: OBJECTS_ON.load(Relaxed), distance: DISTANCE.load(Relaxed), axis_range: AXIS_RANGE.load(Relaxed) }
}

fn set_snap(s: Snap) {
    GRIDS.store(s.grids, Relaxed);
    AXES.store(s.axes, Relaxed);
    OBJECTS_ON.store(s.objects, Relaxed);
    DISTANCE.store(s.distance, Relaxed);
    AXIS_RANGE.store(s.axis_range, Relaxed);
}

/// The step board points snap to: the board grid, or 1 nm with Snap To Grids off.
pub fn step() -> Coord {
    if snap().grids { super::prefs::board_grid() } else { 1 }
}

impl Snap {
    /// The pad, via or track end `raw` snaps onto: within its half size, the pick tolerance or the
    /// snap distance, nearest first. None with Snap To Objects off.
    pub fn object(&self, b: &pcb::Board, raw: Point, tol: Coord) -> Option<(Point, Option<pcb::NetId>)> {
        if !self.objects {
            return None;
        }
        view::anchors(b).into_iter().filter(|(c, half, _)| raw.distance(*c) <= (*half).max(tol).max(self.distance) as f64).min_by_key(|(c, _, _)| raw.distance(*c) as i64).map(|(c, _, n)| (c, n))
    }

    /// Where a point on no object goes: the grid point (Snap To Grids), then lined up in x and y
    /// with the nearest pad, via or track end within the axis range (Snap To Axes).
    pub fn free(&self, b: Option<&pcb::Board>, raw: Point, grid: Coord) -> Point {
        let mut p = if self.grids { super::tools::snap(raw, grid) } else { raw };
        if let Some(b) = b.filter(|_| self.axes) {
            let a = view::anchors(b);
            let near = |v: fn(&Point) -> Coord| a.iter().map(|(c, _, _)| v(c)).filter(|x| (x - v(&raw)).abs() <= self.axis_range).min_by_key(|x| (x - v(&raw)).abs());
            if let Some(x) = near(|p| p.x) {
                p.x = x;
            }
            if let Some(y) = near(|p| p.y) {
                p.y = y;
            }
        }
        p
    }
}

static FINE: AtomicBool = AtomicBool::new(true);
static COARSE: AtomicBool = AtomicBool::new(true);
static MULT: AtomicU32 = AtomicU32::new(5);
const MULTS: [u32; 4] = [2, 5, 10, 20];

/// The visible grid steps in mils (the canvas unit): fine at the snap grid, coarse at a multiple of it.
pub fn visible() -> (Option<f32>, Option<f32>) {
    let g = super::prefs::board_grid() as f32 / view::NM_PER_MIL;
    (FINE.load(Relaxed).then_some(g), COARSE.load(Relaxed).then_some(g * MULT.load(Relaxed) as f32))
}

/// View > Grids > Toggle Visible Grid: hide both grids, or show both again. Returns whether they show.
pub fn toggle_visible() -> bool {
    let on = !(FINE.load(Relaxed) || COARSE.load(Relaxed));
    FINE.store(on, Relaxed);
    COARSE.store(on, Relaxed);
    on
}

/// View > Grids > Toggle Snap Grid: Snap To Grids on or off. Returns whether it is on.
pub fn toggle_snap_grids() -> bool {
    !GRIDS.fetch_xor(true, Relaxed)
}

/// The Properties Search box text.
static SEARCH: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// Words a field also answers to in Search, beyond its label and section.
fn keywords(label: &str) -> &'static [&'static str] {
    match label {
        "Selection Filter Buttons" => &OBJECTS,
        "Grid Table" => &["fine", "coarse", "visible", "snap grid", "step"],
        _ => &[],
    }
}

/// A length as the panel shows it.
fn show_len(nm: Coord, mm: bool) -> String {
    if mm { format!("{:.3} mm", nm as f64 / 1e6) } else { format!("{:.1} mil", nm as f64 / 25_400.0) }
}

/// A label on the left and a length editor on the right; true when the length changed.
fn len_row(ui: &mut egui::Ui, label: &str, v: &mut Coord, mm: bool) -> bool {
    ui.horizontal(|ui| {
        ui.label(label);
        let (scale, suffix, max, speed) = if mm { (1e6, " mm", 10.0, 0.01) } else { (25_400.0, " mil", 400.0, 0.5) };
        let mut x = *v as f64 / scale;
        let r = ui.add(egui::DragValue::new(&mut x).range(0.0..=max).speed(speed).suffix(suffix).max_decimals(3));
        if r.changed() {
            *v = (x * scale).round() as Coord;
        }
        r.changed()
    })
    .inner
}

/// A two-column read-only row.
fn info(ui: &mut egui::Ui, label: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.label(egui::RichText::new(value).strong());
    });
}

impl Shell {
    /// Dev hook from COPPERCRAFT_PANELS: `bp:search=snap+dist` types into Search, `bp:off=Vias+Tracks`
    /// turns Selection Filter buttons off, `bp:axes` turns Snap To Axes on, `bp:nogrids` turns
    /// Snap To Grids off.
    pub(super) fn bp_dev(&mut self, arg: &str) {
        match arg.split_once('=') {
            Some(("search", q)) => *SEARCH.lock().unwrap() = q.replace('+', " "),
            Some(("off", list)) => {
                for name in list.split('+') {
                    match OBJECTS.iter().position(|o| o.eq_ignore_ascii_case(name)) {
                        Some(i) => FILTER.fetch_and(!(1 << i), Relaxed),
                        None => {
                            self.messages.push(format!("bp: no Selection Filter button {name}"));
                            0
                        }
                    };
                }
            }
            None if arg == "axes" => AXES.store(true, Relaxed),
            None if arg == "nogrids" => GRIDS.store(false, Relaxed),
            _ => self.messages.push(format!("bp: unknown dev hook {arg}")),
        }
    }

    /// Box selection: what lies wholly inside the box and passes the Selection Filter.
    pub(super) fn bp_box_select(&mut self, a: Point, b: Point) {
        let Some(board) = self.board_index() else { return };
        let Some(bd) = self.session.project.boards.get(board) else { return };
        let items: Vec<cf_engine::Sel> = inside(bd, Rect::new(a, b), filter()).into_iter().map(|id| cf_engine::Sel::Board { board, id }).collect();
        let _ = self.session.run("edit.select", json!({"items": items}));
    }

    /// The board's own Properties fields: a PCB with nothing selected and the Select tool.
    pub(super) fn bp_active(&self) -> bool {
        self.kind() == super::DocKind::Pcb && self.session.selection.is_empty() && self.tool == super::tools::Tool::Select && self.st.tool.is_none()
    }

    /// Every `[pcb.board]` section in order, built fields live and the rest with a Soon pill,
    /// narrowed by the Search box.
    pub(super) fn bp_props(&mut self, ui: &mut egui::Ui) {
        let Some(kind) = panel_fields::kind("pcb.board") else { return };
        let mut q = SEARCH.lock().map(|q| q.clone()).unwrap_or_default();
        ui.add(egui::TextEdit::singleline(&mut q).hint_text("Search properties").desired_width(ui.available_width().min(ui.clip_rect().right() - ui.cursor().left() - 8.0)));
        if let Ok(mut s) = SEARCH.lock() {
            s.clone_from(&q);
        }
        let q = q.trim().to_lowercase();
        let hit = |s: &str| q.is_empty() || s.to_lowercase().contains(&q);
        let mut any = false;
        for (title, fields) in &kind.sections {
            if title == "Search" {
                continue;
            }
            let whole = hit(title);
            let shown: Vec<&(String, bool)> = fields.iter().filter(|(l, _)| whole || hit(l) || keywords(l).iter().any(|k| hit(k))).collect();
            if shown.is_empty() {
                continue;
            }
            any = true;
            soon::section(ui, title);
            for (label, built) in shown {
                if *built { self.bp_field(ui, label) } else { soon::field_row(ui, label) }
            }
        }
        if !any {
            ui.label(egui::RichText::new("No property matches").color(solidcraft_theme::Tokens::get().form_dim));
        }
    }

    fn bp_field(&mut self, ui: &mut egui::Ui, label: &str) {
        let mm = self.units_mm;
        let mut s = snap();
        let board = self.board_index().and_then(|i| self.session.project.boards.get(i).map(|b| (i, b)));
        match label {
            "Selection Filter Buttons" => {
                let f = filter();
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                    if ui.selectable_label(f == ALL, "All").on_hover_text("Every kind on, or every kind off").clicked() {
                        FILTER.store(if f == ALL { 0 } else { ALL }, Relaxed);
                    }
                    for (i, name) in OBJECTS.iter().enumerate() {
                        if ui.selectable_label(on(f, i), *name).on_hover_text(format!("Whether clicks and box selection pick {}", name.to_lowercase())).clicked() {
                            FILTER.fetch_xor(1 << i, Relaxed);
                        }
                    }
                });
            }
            "Snap To Grids" => {
                if ui.checkbox(&mut s.grids, "Snap To Grids").on_hover_text("Points land on the snap grid").changed() {
                    set_snap(s);
                }
            }
            "Snap To Axes" => {
                if ui.checkbox(&mut s.axes, "Snap To Axes").on_hover_text("Line up with a nearby pad, via or track end in x or y").changed() {
                    set_snap(s);
                }
            }
            "Snap To Objects" => {
                if ui.checkbox(&mut s.objects, "Snap To Objects").on_hover_text("Jump onto a nearby pad, via or track end").changed() {
                    set_snap(s);
                }
            }
            "Snap Distance" => {
                if len_row(ui, "Snap Distance", &mut s.distance, mm) {
                    set_snap(s);
                }
            }
            "Axis Snap Range" => {
                if len_row(ui, "Axis Snap Range", &mut s.axis_range, mm) {
                    set_snap(s);
                }
            }
            "Grid Table" => self.bp_grids(ui),
            "Units" => info(ui, "Units", if mm { "mm" } else { "mils" }),
            "Current Layer" => info(ui, "Current Layer", self.layers[self.active_layer].name),
            "Board Size" => {
                let r = board.map(|(_, b)| cf_model::panel::outline_box(b)).filter(|r| !r.is_empty());
                info(ui, "Board Size", &r.map_or("no outline".into(), |r| format!("{} x {}", show_len(r.width(), mm), show_len(r.height(), mm))));
            }
            "Components Count" => info(ui, "Components", &board.map_or(0, |(_, b)| b.components.len()).to_string()),
            "Nets Count" => info(ui, "Nets", &board.map_or(0, |(_, b)| b.nets.len()).to_string()),
            "Layers Count" => info(ui, "Copper Layers", &board.map_or(0, |(_, b)| b.stack.copper_count()).to_string()),
            _ => soon::field_row(ui, label),
        }
    }

    /// The Grid Manager: the global board grid, its snap step (the board's `pcb.board.options`
    /// grid) and whether its fine and coarse lines show.
    fn bp_grids(&mut self, ui: &mut egui::Ui) {
        let Some(bi) = self.board_index() else { return };
        let now = super::prefs::board_grid();
        let mut pick = None;
        egui::Grid::new("bp-grids").num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
            ui.label("Grid");
            ui.label(egui::RichText::new("Global Board Snap Grid").strong());
            ui.end_row();
            ui.label("Step");
            egui::ComboBox::from_id_salt("bp-step").selected_text(super::prefs::grid_label(now)).show_ui(ui, |ui| {
                for (g, name) in super::prefs::BOARD_GRIDS {
                    if ui.selectable_label(g == now, name).clicked() {
                        pick = Some(g);
                    }
                }
            });
            ui.end_row();
            let mut fine = FINE.load(Relaxed);
            ui.label("Fine");
            if ui.checkbox(&mut fine, "Lines at the step").changed() {
                FINE.store(fine, Relaxed);
            }
            ui.end_row();
            let mut coarse = COARSE.load(Relaxed);
            let mult = MULT.load(Relaxed);
            ui.label("Coarse");
            ui.horizontal(|ui| {
                if ui.checkbox(&mut coarse, "").changed() {
                    COARSE.store(coarse, Relaxed);
                }
                egui::ComboBox::from_id_salt("bp-mult").width(56.0).selected_text(format!("{mult} x")).show_ui(ui, |ui| {
                    for m in MULTS {
                        if ui.selectable_label(m == mult, format!("{m} x")).clicked() {
                            MULT.store(m, Relaxed);
                        }
                    }
                });
            });
            ui.end_row();
        });
        if let Some(g) = pick {
            self.engine("pcb.board.options", json!({"board": bi, "grid": g}));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cf_model::geom::pt;

    fn board() -> pcb::Board {
        let via = pcb::Via { at: pt(1_000_000, 2_000_000), diameter: 600_000, hole: 300_000, from: pcb::Layer::Copper(0), to: pcb::Layer::Copper(1) };
        let mut b = pcb::Board::default();
        b.items.push(pcb::Item { id: cf_model::Id(1), origin: None, net: None, kind: pcb::Kind::Via(via) });
        b.items.push(pcb::Item { id: cf_model::Id(2), origin: None, net: None, kind: pcb::Kind::Track { layer: pcb::Layer::Copper(0), a: pt(5_000_000, 0), b: pt(9_000_000, 0), width: 250_000 } });
        b
    }

    #[test]
    fn the_filter_gates_clicks_and_boxes() {
        let b = board();
        let vias = 1 << 6;
        assert_eq!(pick(&b, pt(1_000_000, 2_000_000), 10_000, ALL), Some(1));
        assert_eq!(pick(&b, pt(1_000_000, 2_000_000), 10_000, ALL & !vias), None);
        let r = Rect::new(pt(-10_000_000, -10_000_000), pt(10_000_000, 10_000_000));
        assert_eq!(inside(&b, r, ALL), vec![1, 2]);
        assert_eq!(inside(&b, r, vias), vec![1]);
        assert_eq!(inside(&b, Rect::new(pt(0, 0), pt(6_000_000, 6_000_000)), ALL), vec![1], "the track is only partly inside");
    }

    #[test]
    fn snap_options_change_where_points_land() {
        let b = board();
        let s = Snap { grids: true, axes: false, objects: true, distance: 203_200, axis_range: 508_000 };
        let raw = pt(1_400_000, 2_100_000);
        assert_eq!(s.object(&b, raw, 10_000).map(|o| o.0), None, "0.41 mm away is past 8 mil and the via's half size");
        assert_eq!(Snap { distance: 500_000, ..s }.object(&b, raw, 10_000).map(|o| o.0), Some(pt(1_000_000, 2_000_000)));
        assert_eq!(Snap { objects: false, distance: 500_000, ..s }.object(&b, raw, 10_000), None);
        assert_eq!(s.free(Some(&b), raw, 250_000), pt(1_500_000, 2_000_000));
        assert_eq!(Snap { grids: false, ..s }.free(Some(&b), raw, 250_000), raw);
        assert_eq!(Snap { grids: false, axes: true, ..s }.free(Some(&b), pt(1_300_000, 7_777_777), 250_000), pt(1_000_000, 7_777_777), "x lines up with the via");
    }

    #[test]
    fn keepouts_and_copper_sort_apart() {
        let t = |layer| pcb::Kind::Track { layer, a: pt(0, 0), b: pt(1, 0), width: 1 };
        assert_eq!(OBJECTS[object_of(&t(pcb::Layer::KeepOut))], "Keepouts");
        assert_eq!(OBJECTS[object_of(&t(pcb::Layer::Copper(0)))], "Tracks");
    }
}
