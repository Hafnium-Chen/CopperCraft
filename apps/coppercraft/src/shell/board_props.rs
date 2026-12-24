//! The PCB Properties panel with nothing selected, as in Altium: Search, the Selection Filter,
//! Snap Options and Snapping Distance, the Grid Manager and Board Information, in the order of
//! `ui/panel_fields.txt` (`[pcb.board]`). The filter, snap and visible-grid settings are app-wide,
//! like Altium's, and are read by picking, box selection, snapping and the canvas grid.

use super::sel_filter::{self, on};
use super::{Shell, panel_fields, soon};
use crate::view;
use coppercraft_model::geom::{Coord, Point};
use coppercraft_model::{Id, pcb};
use serde_json::json;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU16, AtomicU32, Ordering::Relaxed};

/// The Selection Filter buttons, in Altium's order. A bit of [`filter`] per button.
pub const OBJECTS: [&str; 13] = ["Components", "3D Bodies", "Keepouts", "Tracks", "Arcs", "Pads", "Vias", "Regions", "Polygons", "Fills", "Texts", "Rooms", "Other"];
pub const ALL: u16 = sel_filter::all(OBJECTS.len());
static FILTER: AtomicU16 = AtomicU16::new(ALL);

/// What Snap To Objects snaps to, as buttons in the snap options. A bit of [`Snap::kinds`] each.
pub const SNAP_KINDS: [&str; 9] = ["Pads", "Vias", "Tracks", "Arcs", "Regions", "Polygons", "Fills", "Board Outline", "Components"];
pub const ALL_KINDS: u16 = sel_filter::all(SNAP_KINDS.len());
static KINDS: AtomicU16 = AtomicU16::new(ALL_KINDS);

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
        Dimension(_) => 12,
    }
}

/// Whether the filter `f` lets through a board object of kind `k`, or a whole part for `None`.
pub fn lets(f: u16, k: Option<&pcb::Kind>) -> bool {
    on(f, k.map_or(0, object_of))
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
    /// Which of [`SNAP_KINDS`] Snap To Objects snaps to.
    pub kinds: u16,
}

static GRIDS: AtomicBool = AtomicBool::new(true);
static AXES: AtomicBool = AtomicBool::new(false);
static OBJECTS_ON: AtomicBool = AtomicBool::new(true);
/// 8 mil and 20 mil, Altium's defaults.
static DISTANCE: AtomicI64 = AtomicI64::new(203_200);
static AXIS_RANGE: AtomicI64 = AtomicI64::new(508_000);

pub fn snap() -> Snap {
    Snap { grids: GRIDS.load(Relaxed), axes: AXES.load(Relaxed), objects: OBJECTS_ON.load(Relaxed), distance: DISTANCE.load(Relaxed), axis_range: AXIS_RANGE.load(Relaxed), kinds: KINDS.load(Relaxed) }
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
        self.object_but(b, raw, tol, &[])
    }

    /// As [`Snap::object`], never onto the items and parts `moving` being dragged, nor onto the
    /// ends of tracks plugged into them, which come along.
    pub fn object_but(&self, b: &pcb::Board, raw: Point, tol: Coord, moving: &[Id]) -> Option<(Point, Option<pcb::NetId>)> {
        if !self.objects {
            return None;
        }
        // Pads, vias and track ends, less the kinds turned off.
        let kind = |i: usize| on(self.kinds, i);
        let still = |id: Id| !moving.contains(&id);
        let held = if moving.is_empty() { vec![] } else { view::anchors(b, &|id| !still(id)) };
        let loose = |p: Point, net| !held.iter().any(|(c, half, n)| *n == net && c.distance(p) <= *half as f64);
        let mut all = if kind(0) { view::pads(b, &still) } else { vec![] };
        for i in b.items.iter().filter(|i| still(i.id)) {
            match &i.kind {
                pcb::Kind::Via(v) if kind(1) => all.push((v.at, v.diameter / 2, i.net)),
                pcb::Kind::Track { a, b, width, .. } if kind(2) => all.extend([*a, *b].into_iter().filter(|p| loose(*p, i.net)).map(|p| (p, width / 2, i.net))),
                _ => {}
            }
        }
        all.into_iter().filter(|(c, half, _)| raw.distance(*c) <= (*half).max(tol).max(self.distance) as f64).min_by_key(|(c, _, _)| raw.distance(*c) as i64).map(|(c, _, n)| (c, n))
    }

    /// Where a point on no object goes: the grid point (Snap To Grids), then lined up in x and y
    /// with the nearest pad, via or track end within the axis range (Snap To Axes).
    pub fn free(&self, b: Option<&pcb::Board>, raw: Point, grid: Coord) -> Point {
        let mut p = if self.grids { super::tools::snap(raw, grid) } else { raw };
        if let Some(b) = b.filter(|_| self.axes) {
            let a = view::anchors(b, &|_| true);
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

/// The buttons that choose what Snap To Objects snaps to.
fn snap_kinds(ui: &mut egui::Ui) {
    sel_filter::buttons_for(ui, &SNAP_KINDS, &KINDS, "Whether Snap To Objects snaps to");
}

/// The snap options on their own (Active Bar > Snapping > Snap Options), usable with a tool active.
pub fn snap_options(ui: &mut egui::Ui) {
    let mut s = snap();
    let mut changed = ui.checkbox(&mut s.grids, "Snap To Grids").changed();
    changed |= ui.checkbox(&mut s.axes, "Snap To Axes").on_hover_text("Line up with a nearby pad, via or track end in x or y").changed();
    changed |= ui.checkbox(&mut s.objects, "Snap To Objects").on_hover_text("Jump onto the centres, ends, corners and edges of objects").changed();
    if changed {
        set_snap(s);
    }
    ui.add_enabled_ui(s.objects, snap_kinds);
}

/// Snap To Objects on or off (Shift+E). Returns whether it is on.
pub fn toggle_snap_objects() -> bool {
    !OBJECTS_ON.fetch_xor(true, Relaxed)
}

/// Snap To Axes on or off. Returns whether it is on.
pub fn toggle_snap_axes() -> bool {
    !AXES.fetch_xor(true, Relaxed)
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
    /// What is under `raw` on the active board that the filter `f` lets through, in picking order.
    pub(super) fn board_under(&self, raw: Point, tol: Coord, f: u16) -> Vec<view::Under> {
        let Some((index, b)) = self.board_index().and_then(|i| Some((i, self.session.project.boards.get(i)?))).filter(|_| !self.plan_on()) else { return vec![] };
        let cache = self.pick_cache(index, b);
        let looks = super::panels::layer_looks(&self.layers, self.active_layer, &self.pn.show);
        let shown = |l: pcb::Layer| looks.iter().find(|x| x.layer == l).is_none_or(|x| x.visible);
        view::under(b, raw, tol, &view::Look { cache: &cache, active: self.layers.get(self.active_layer).map(|l| l.id), shown: &shown, on: &|k| lets(f, k) })
    }

    /// What picking keeps about board `index`, up to date.
    fn pick_cache(&self, index: usize, b: &pcb::Board) -> std::cell::RefMut<'_, view::BoardPickCache> {
        let mut cache = self.board_pick_cache.borrow_mut();
        let mark = self.flats.mark(self.session.edits);
        if !cache.is_of(mark, index) {
            // Text is picked where its words are drawn.
            let own = coppercraft_model::panel::own_text(&self.session.project, index);
            cache.update(mark, index, own.as_ref().unwrap_or(b));
        }
        cache
    }

    /// Item `id` of board `index`, without going through every object of the board.
    pub(super) fn board_item(&self, index: usize, id: u64) -> Option<&pcb::Item> {
        let b = self.session.project.boards.get(index)?;
        self.pick_cache(index, b).item(b, id)
    }

    /// The board item or part under `raw` that `want` accepts first, whatever the filter says.
    pub(super) fn board_find<T>(&self, raw: Point, tol: Coord, want: impl Fn(&pcb::Board, u64) -> Option<T>) -> Option<T> {
        let b = self.session.project.boards.get(self.board_index()?)?;
        self.board_under(raw, tol, ALL).into_iter().filter(|u| u.item.is_none()).find_map(|u| want(b, u.id))
    }

    /// Dev hook from COPPERCRAFT_PANELS: `bp:search=snap+dist` types into Search, `bp:off=Vias+Tracks`
    /// turns Selection Filter buttons off, `bp:axes` turns Snap To Axes on, `bp:nogrids` turns
    /// Snap To Grids off.
    pub(super) fn bp_dev(&mut self, arg: &str) {
        match arg.split_once('=') {
            Some(("search", q)) => *SEARCH.lock().unwrap() = q.replace('+', " "),
            Some(("off", list)) => {
                for name in list.split('+') {
                    if let Err(e) = sel_filter::turn_off(&OBJECTS, &FILTER, name) {
                        self.messages.push(format!("bp: {e}"));
                    }
                }
            }
            None if arg == "axes" => AXES.store(true, Relaxed),
            None if arg == "nogrids" => GRIDS.store(false, Relaxed),
            _ => self.messages.push(format!("bp: unknown dev hook {arg}")),
        }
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
            "Selection Filter Buttons" => sel_filter::buttons(ui, &OBJECTS, &FILTER),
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
                if ui.checkbox(&mut s.objects, "Snap To Objects").on_hover_text("Jump onto the centres, ends, corners and edges of objects").changed() {
                    set_snap(s);
                }
            }
            "Objects To Snap To" => snap_kinds(ui),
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
                let r = board.map(|(_, b)| coppercraft_model::panel::outline_box(b)).filter(|r| !r.is_empty());
                info(ui, "Board Size", &r.map_or("no outline".into(), |r| format!("{} x {}", show_len(r.width(), mm), show_len(r.height(), mm))));
            }
            "Components Count" => info(ui, "Components", &board.map_or(0, |(_, b)| b.components.len()).to_string()),
            "Nets Count" => info(ui, "Nets", &board.map_or(0, |(_, b)| b.nets.len()).to_string()),
            "Layers Count" => info(ui, "Copper Layers", &board.map_or(0, |(_, b)| b.stack.copper_count()).to_string()),
            "Default Font" => {
                let Some((bi, b)) = board else { return };
                let now = b.options.as_ref().map(|o| o.text_font.clone()).unwrap_or_default();
                if let Some(f) = super::font_pick::picker(ui, "bp-font", &now) {
                    let mut p = super::font_pick::params(&f, "text_");
                    p.insert("board".into(), bi.into());
                    self.engine("pcb.board.options", serde_json::Value::Object(p));
                }
            }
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
    use coppercraft_model::geom::pt;

    fn board() -> pcb::Board {
        let via = pcb::Via { at: pt(1_000_000, 2_000_000), diameter: 600_000, hole: 300_000, from: pcb::Layer::Copper(0), to: pcb::Layer::Copper(1) };
        let mut b = pcb::Board::default();
        b.items.push(pcb::Item { id: coppercraft_model::Id(1), origin: None, net: None, kind: pcb::Kind::Via(via) }.into());
        b.items.push(pcb::Item { id: coppercraft_model::Id(2), origin: None, net: None, kind: pcb::Kind::Track { layer: pcb::Layer::Copper(0), a: pt(5_000_000, 0), b: pt(9_000_000, 0), width: 250_000 } }.into());
        b
    }

    #[test]
    fn the_filter_gates_clicks() {
        let b = board();
        let vias = 1 << 6;
        let mut cache = view::BoardPickCache::default();
        cache.update(0, 0, &b);
        let pick = |f: u16| view::under(&b, pt(1_000_000, 2_000_000), 10_000, &view::Look { cache: &cache, active: None, shown: &|_| true, on: &|k| lets(f, k) }).first().map(|u| u.id);
        assert_eq!(pick(ALL), Some(1));
        assert_eq!(pick(ALL & !vias), None);
    }

    #[test]
    fn snap_options_change_where_points_land() {
        let b = board();
        let s = Snap { grids: true, axes: false, objects: true, distance: 203_200, axis_range: 508_000, kinds: ALL_KINDS };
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
