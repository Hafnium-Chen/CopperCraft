//! Drawing the model: schematic sheets and boards, with egui's painter. Colours follow the
//! conventions Altium users read at a glance (navy wires, red top copper, blue bottom).

mod par;
mod pick;
mod thumb;
mod track_names;
mod words;

pub use pick::{BoardPickCache, Look, Nearby, Under, level_box, under};
pub use thumb::{SIZE as THUMB, thumb, thumb_of};
pub use words::{hovered_label, label_box, tailed_box, text_mark};

use coppercraft_engine::Sel;
use coppercraft_engine::commands::{self, Handle};
use coppercraft_model::flip::Flip;
use coppercraft_model::geom::{Coord, Point};
use coppercraft_model::{Id, part_text, pcb, sch};
use egui::{Align2, Color32, FontId, Pos2, Shape, Stroke, vec2};

/// View Configuration on a schematic: what the sheet shows. Exports and checks do not change.
pub static SHOW_NO_ERC: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
/// Parameter sets (differential pair and rule directives), blankets and compile masks.
pub static SHOW_DIRECTIVES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
/// View > Compile Mask and Show Differential Pair Identifiers, with the directives shown.
pub static SHOW_COMPILE_MASKS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
pub static SHOW_DIFF_PAIRS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
/// View > Show Parameters: the parameters written beside parts and directives. Designators and
/// comments stay.
pub static SHOW_PARAMETERS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
pub static SHOW_PIN_NUMBERS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
pub static SHOW_PIN_NAMES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
/// Whether View Configuration shows items of this kind. A hidden item is not drawn and cannot be
/// clicked or box-selected.
pub fn sch_shown(kind: &sch::Kind) -> bool {
    use std::sync::atomic::Ordering::Relaxed;
    match kind {
        sch::Kind::NoErc { .. } => SHOW_NO_ERC.load(Relaxed),
        sch::Kind::ParameterSet(p) if p.is_diff_pair() || coppercraft_model::param(&p.params, "DifferentialPair").is_some() => SHOW_DIRECTIVES.load(Relaxed) && SHOW_DIFF_PAIRS.load(Relaxed),
        sch::Kind::CompileMask { .. } => SHOW_DIRECTIVES.load(Relaxed) && SHOW_COMPILE_MASKS.load(Relaxed),
        sch::Kind::ParameterSet(_) | sch::Kind::Blanket(_) => SHOW_DIRECTIVES.load(Relaxed),
        _ => true,
    }
}

/// View > Show Hidden Pins: also draw the pins a symbol hides (power pins joined by name).
pub static SHOW_HIDDEN_PINS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether sheets are drawn in their nets' colours, for which they need the netlist.
pub fn net_colours() -> bool {
    [&SHOW_NET_COLORS, &NET_OVERRIDE].iter().any(|f| f.load(std::sync::atomic::Ordering::Relaxed))
}

/// View > Show Hidden Fields: also write a component's other parameters under it.
pub static SHOW_HIDDEN_FIELDS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// View > Show Net Colors: draw each wired net in its own colour.
pub static SHOW_NET_COLORS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Tools > Net Color Override (F5): wires of a named net take the colour given to that net.
pub static NET_OVERRIDE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// The colours given to nets by name, as RGB.
pub static NET_COLOR_MAP: std::sync::Mutex<std::collections::BTreeMap<String, [u8; 3]>> = std::sync::Mutex::new(std::collections::BTreeMap::new());

/// Half the width of a No ERC cross.
const NO_ERC_R: Coord = 762_000;
/// A junction dot's radius: twice the wire's width across, small as Altium draws them.
pub use coppercraft_model::sch_look::JUNCTION_R;

/// Parse `#rrggbb`, `rrggbb` or a basic colour name.
pub fn parse_colour(s: &str) -> Option<[u8; 3]> {
    let t = s.trim().trim_start_matches('#');
    let named = match t.to_ascii_lowercase().as_str() {
        "red" => Some([220, 30, 30]),
        "green" => Some([20, 150, 40]),
        "blue" => Some([30, 70, 220]),
        "yellow" => Some([210, 180, 0]),
        "orange" => Some([240, 120, 0]),
        "purple" => Some([140, 40, 190]),
        "cyan" => Some([0, 170, 190]),
        "magenta" => Some([200, 30, 150]),
        "black" => Some([0, 0, 0]),
        "grey" | "gray" => Some([120, 120, 120]),
        _ => None,
    };
    if named.is_some() {
        return named;
    }
    coppercraft_model::sch_look::parse_hex6(t).map(|v| [(v >> 16) as u8, (v >> 8) as u8, v as u8])
}
/// View > Show Pad Numbers: the pad number inside each pad on the board.
pub static SHOW_PAD_NUMBERS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
/// View Configuration > View Options: net names inside pads, inside vias and along tracks.
/// View > Show Net Names turns all three on or off together.
pub static SHOW_PAD_NETS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
pub static SHOW_VIA_NETS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
pub static SHOW_TRACK_NETS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
/// View Configuration > 3D Bodies: each footprint body's outline on its mechanical layer.
pub static SHOW_BODIES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
/// Held by a test that turns [`SHOW_BODIES`] off or counts on it being on.
#[cfg(test)]
pub static BODIES_OFF: std::sync::Mutex<()> = std::sync::Mutex::new(());
/// View Configuration > Special Strings: footprint strings such as `.Designator` and `.Comment`
/// drawn as their values; off shows the strings as typed.
pub static SHOW_SPECIAL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

fn show_special() -> bool {
    SHOW_SPECIAL.load(std::sync::atomic::Ordering::Relaxed)
}

/// The object kinds of View Configuration's Object Visibility, in its order.
pub const OBJECT_KINDS: [&str; 9] = ["Pads", "Vias", "Tracks", "Arcs", "Polygons", "Regions", "Fills", "Texts", "Dimensions"];
/// How opaque each of [`OBJECT_KINDS`] is drawn on the board, in percent.
pub static OPACITY: [std::sync::atomic::AtomicU8; 9] = [const { std::sync::atomic::AtomicU8::new(100) }; 9];

/// The slot of a primitive's kind in [`OBJECT_KINDS`].
pub fn object_kind(k: &pcb::Kind) -> usize {
    match k {
        pcb::Kind::Pad(_) => 0,
        pcb::Kind::Via(_) => 1,
        pcb::Kind::Track { .. } => 2,
        pcb::Kind::Arc { .. } => 3,
        pcb::Kind::Pour(_) => 4,
        pcb::Kind::Region { .. } => 5,
        pcb::Kind::Fill { .. } => 6,
        pcb::Kind::Text(_) => 7,
        pcb::Kind::Dimension(_) => 8,
    }
}

/// How opaque a primitive of kind `k` is drawn, 0 to 1.
pub fn opacity(k: &pcb::Kind) -> f32 {
    f32::from(OPACITY[object_kind(k)].load(std::sync::atomic::Ordering::Relaxed).min(100)) / 100.0
}

/// The net of each wire, label, power port and port on one sheet, from the project's netlist
/// (`coppercraft_connect::Netlist::items`), so wires are coloured by the same nets the Navigator lists,
/// Ctrl+click highlights and Net Color Override names.
pub struct SheetNets<'a> {
    pub items: &'a std::collections::BTreeMap<(usize, coppercraft_model::Id), String>,
    pub sheet: usize,
}

impl SheetNets<'_> {
    fn of(&self, id: coppercraft_model::Id) -> Option<&str> {
        self.items.get(&(self.sheet, id)).map(String::as_str)
    }
}

/// A colour per item index for wires: the colour Net Color Override gives the wire's net, else
/// with Show Net Colors a colour of its own for each net (the same on every sheet). Other items,
/// and wires on no net, get `None`.
fn net_colors(sheet: &sch::Sheet, nets: &SheetNets, auto: bool, over: &std::collections::BTreeMap<String, [u8; 3]>) -> Vec<Option<Color32>> {
    let colour = |name: &str| {
        if let Some([r, g, b]) = over.get(name) {
            return Some(Color32::from_rgb(*r, *g, *b));
        }
        let h = name.bytes().fold(0x811c_9dc5u32, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193));
        auto.then(|| hsv((h % 360) as f32 / 360.0, 0.85, 0.65))
    };
    sheet.items.iter().map(|i| if matches!(i.kind, sch::Kind::Wire { .. }) { nets.of(i.id).and_then(colour) } else { None }).collect()
}

/// Give compiled junctions the colour of the connected wire at that point.
fn junction_colours(sheet: &sch::Sheet, raw_junctions: &[Point], colors: &[Option<Color32>]) -> std::collections::HashMap<Point, Color32> {
    use coppercraft_model::geom::{Rect, RectGrid};
    let masked = sch::masked(sheet);
    let filtered;
    let automatic = if masked.is_empty() {
        raw_junctions
    } else {
        let mut compiled = sheet.clone();
        compiled.items.retain(|item| !masked.contains(&item.id));
        filtered = sch::junction_points(&compiled);
        &filtered
    };
    let explicit = sheet.items.iter().filter(|item| !masked.contains(&item.id)).filter_map(|item| {
        if let sch::Kind::Junction { at } = item.kind { Some(at) } else { None }
    });
    let mut segments = vec![];
    for (item, color) in sheet.items.iter().zip(colors) {
        if let (sch::Kind::Wire { points, .. }, Some(color)) = (&item.kind, *color) {
            segments.extend(points.windows(2).map(|pair| (pair[0], pair[1], color)));
        }
    }
    let grid = RectGrid::from_entries(10_160_000, segments.iter().enumerate()
        .map(|(index, &(a, b, _))| (index, Rect::new(a, b))).collect());
    automatic.iter().copied().chain(explicit).filter_map(|at| {
        let color = grid.candidates_at(at).map(|index| segments[index])
            .find_map(|(a, b, color)| (seg_dist(at, a, b) < 1.0).then_some(color))?;
        Some((at, color))
    }).collect()
}

fn hsv(h: f32, s: f32, v: f32) -> Color32 {
    let i = (h * 6.0).floor();
    let (f, p, q, t) = (h * 6.0 - i, v * (1.0 - s), v * (1.0 - s * (h * 6.0 - i)), v * (1.0 - s * (1.0 - (h * 6.0 - i))));
    let (r, g, b) = match i as i32 % 6 {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    let _ = f;
    Color32::from_rgb((r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8)
}

pub const NM_PER_MIL: f32 = 25_400.0;

/// Document (nm, Y up) to screen.
#[derive(Clone, Copy)]
pub struct Xf {
    /// Screen point of the view centre.
    pub screen: Pos2,
    /// Document point (mils) at the view centre.
    pub centre: Pos2,
    /// Pixels per mil.
    pub zoom: f32,
}

impl Xf {
    pub fn p(&self, q: Point) -> Pos2 {
        let (x, y) = (q.x as f32 / NM_PER_MIL, q.y as f32 / NM_PER_MIL);
        self.screen + vec2(x - self.centre.x, self.centre.y - y) * self.zoom
    }
    /// The view that draws everything moved by `delta`.
    fn shifted(&self, delta: Point) -> Xf {
        Xf { centre: self.centre - vec2(delta.x as f32 / NM_PER_MIL, delta.y as f32 / NM_PER_MIL), ..*self }
    }
    /// A length in nm to pixels.
    pub fn len(&self, l: Coord) -> f32 {
        l as f32 / NM_PER_MIL * self.zoom
    }
    /// A screen point back to the document (nm, Y up).
    pub fn world(&self, s: Pos2) -> Point {
        let m = self.centre + vec2(s.x - self.screen.x, self.screen.y - s.y) / self.zoom;
        Point { x: (m.x * NM_PER_MIL) as Coord, y: (m.y * NM_PER_MIL) as Coord }
    }
    fn stroke(&self, width: Coord, min: f32, c: Color32) -> Stroke {
        let extra = GLOW.get().map_or(0.0, |g| g.1);
        Stroke::new(self.len(width).max(min) + extra, c)
    }
}

thread_local! {
    /// While set, sheet objects draw in this colour with strokes this many pixels wider: the
    /// selection and hover highlight, which follows each object's own lines.
    static GLOW: std::cell::Cell<Option<(Color32, f32)>> = const { std::cell::Cell::new(None) };
}

pub fn rgb(hex: u32) -> Color32 {
    if let Some((c, _)) = GLOW.get() {
        return c;
    }
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// A light body fill: while highlighting, a faint wash of the highlight colour, so a selected
/// part's body tints instead of going solid.
fn fill_rgb(hex: u32) -> Color32 {
    match GLOW.get() {
        Some((c, _)) => Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), c.a() / 4),
        None => rgb(hex),
    }
}

/// How many pixels wider strokes are while drawing a highlight.
fn glow_px() -> f32 {
    GLOW.get().map_or(0.0, |g| g.1)
}

/// While drawing a highlight, mark the text in the box `of`: bluer letters alone hardly show.
fn glow_text(p: &egui::Painter, xf: &Xf, of: impl FnOnce() -> coppercraft_model::geom::Rect) {
    if let Some((c, _)) = GLOW.get() {
        text_mark(p, xf, of(), c);
    }
}

/// A grip on a selected item `id`, at `at`: vertex `index` of a wire, bus or signal harness, or
/// edge or corner `index` (in [`Handle::ALL`]) of a box such as a sheet symbol.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grip {
    pub id: u64,
    pub index: usize,
    pub at: Point,
}

/// The grips of the items `ids` on `sheet`: one at each vertex of a wire, bus or signal harness,
/// and on the corners and edges of a box, but not on top of an entry.
pub fn sheet_grips(sheet: &sch::Sheet, ids: &[u64]) -> Vec<Grip> {
    let mut out = vec![];
    for i in sheet.items.iter().filter(|i| ids.contains(&i.id.0)) {
        if let sch::Kind::Wire { points, .. } | sch::Kind::Bus { points, .. } | sch::Kind::SignalHarness { points, .. } = &i.kind {
            out.extend(points.iter().enumerate().map(|(index, at)| Grip { id: i.id.0, index, at: *at }));
        } else if let Some(r) = commands::frame(&i.kind) {
            let on = commands::edge_points(&i.kind);
            let spots = Handle::ALL.iter().enumerate().map(|(index, h)| Grip { id: i.id.0, index, at: h.0.at(r) });
            out.extend(spots.filter(|g| on.iter().all(|p| p.0 != g.at)));
        }
    }
    out
}

/// The grip of `ids` nearest `raw` within `tol` nanometres (a grip is [`GRIP_PX`] across).
pub fn grip_at(sheet: &sch::Sheet, ids: &[u64], raw: Point, tol: Coord) -> Option<Grip> {
    sheet_grips(sheet, ids).into_iter().filter(|g| g.at.distance(raw) <= tol as f64).min_by(|a, b| a.at.distance(raw).total_cmp(&b.at.distance(raw)))
}

/// A grip's size on screen, in points.
pub const GRIP_PX: f32 = 6.0;

/// Draw a grip: a white square, filled blue while the cursor is on it.
pub fn draw_grip(p: &egui::Painter, xf: &Xf, at: Point, hot: bool) {
    let r = egui::Rect::from_center_size(xf.p(at), vec2(GRIP_PX, GRIP_PX));
    let blue = Color32::from_rgb(0x00, 0x78, 0xD4);
    p.rect(r, 0.0, if hot { blue } else { Color32::WHITE }, Stroke::new(1.0, blue), egui::StrokeKind::Middle);
}

/// The SCH Filter's Mask: everything but the sheet objects `ids` fades behind a veil this opaque.
pub fn sheet_mask(p: &egui::Painter, xf: &Xf, cache: &SheetCache, sheet: &sch::Sheet, ids: &[u64], veil: u8) {
    p.rect_filled(p.clip_rect(), 0.0, Color32::from_rgba_unmultiplied(0xF0, 0xF0, 0xF0, veil));
    sheet_items(p, xf, cache, sheet, Some(ids));
}

/// The sheet objects `ids` drawn again in `color` (translucent) with strokes `widen` pixels
/// wider, over the sheet: the selection or hover highlight, shaped as each object is.
#[allow(clippy::too_many_arguments)]
pub fn sheet_glow(p: &egui::Painter, xf: &Xf, cache: &SheetCache, sheet: &sch::Sheet, ids: &[u64], color: Color32, widen: f32) {
    if ids.is_empty() {
        return;
    }
    GLOW.set(Some((color, widen)));
    sheet_items(p, xf, cache, sheet, Some(ids));
    GLOW.set(None);
}

struct CachedGalley {
    raster: std::sync::Arc<egui::Galley>,
    scaled: Option<(f32, std::sync::Arc<egui::Galley>)>,
}

type GalleyKey = (String, u32, u32, Color32);

thread_local! {
    /// Keep bucketed glyph layouts and at most one precise size per cached label.
    static GALLEYS: std::cell::RefCell<std::collections::HashMap<GalleyKey, CachedGalley>> = Default::default();
    /// A small label laid out once per pass, by window: each has its own layouts in egui. egui drops its own galleys whenever it rebuilds
    /// the glyph atlas (atlas full, new fonts, new text options), so a probe that comes back as a
    /// different galley means the kept ones point into a stale atlas too.
    static PROBES: std::cell::RefCell<std::collections::HashMap<egui::ViewportId, (u64, std::sync::Arc<egui::Galley>)>> = Default::default();
}

fn laid_out(p: &egui::Painter, s: &str, px: f32, color: Color32) -> std::sync::Arc<egui::Galley> {
    GALLEYS.with(|g| {
        let mut g = g.borrow_mut();
        // A galley points into egui's glyph atlas, and egui rebuilds the atlas when it fills up
        // or the fonts change: a kept galley would then draw whatever glyphs took its old spots.
        // A fresh start now and then also bounds the memory; the next frames refill what is on screen.
        let (window, pass) = (p.ctx().viewport_id(), p.ctx().cumulative_pass_nr());
        let stale = PROBES.with_borrow_mut(|probes| {
            if probes.get(&window).is_some_and(|probe| probe.0 == pass) {
                return false;
            }
            let now = p.layout_no_wrap("Ag".into(), FontId::proportional(13.0), Color32::WHITE);
            let old = probes.insert(window, (pass, now.clone()));
            !old.is_some_and(|(_, old)| std::sync::Arc::ptr_eq(&old, &now))
        });
        if stale || g.len() > 50_000 {
            g.clear();
        }
        // Reuse the nearest raster size. Scale its geometry to the actual canvas zoom so
        // text grows with the schematic, even while both frames use the same atlas glyphs.
        let bucket = 2f32.powf((px.log2() * 8.0).round() / 8.0);
        let key = (s.to_string(), bucket.to_bits(), p.ctx().pixels_per_point().to_bits(), color);
        let cached = g.entry(key).or_insert_with(|| CachedGalley {
            raster: p.layout_no_wrap(s.to_string(), FontId::proportional(bucket), color),
            scaled: None,
        });
        if px == bucket {
            return cached.raster.clone();
        }
        if let Some((size, galley)) = &cached.scaled
            && *size == px
        {
            return galley.clone();
        }
        let mut shape = egui::epaint::TextShape::new(Pos2::ZERO, cached.raster.clone(), color);
        shape.transform(egui::emath::TSTransform::from_scaling(px / bucket));
        cached.scaled = Some((px, shape.galley.clone()));
        shape.galley
    })
}

fn text(p: &egui::Painter, xf: &Xf, at: Point, s: &str, size: Coord, anchor: Align2, angle: f64, color: Color32) {
    let px = xf.len(size);
    if px < 3.0 || s.is_empty() {
        return;
    }
    let galley = laid_out(p, s, px, color);
    let pos = anchor.anchor_size(xf.p(at) - vec2(0.0, words::rise(anchor) * px), galley.size()).min;
    if angle.rem_euclid(360.0) == 0.0 {
        p.galley(pos, galley, color);
    } else {
        // The galley turns about its top left corner, so place that corner where the anchor
        // lands after the turn.
        let rot = -(angle as f32).to_radians();
        let corner = xf.p(at) + egui::emath::Rot2::from_angle(rot) * (pos - xf.p(at));
        let shape = egui::epaint::TextShape::new(corner, galley, color).with_angle(rot);
        p.add(shape);
    }
}

/// One letter of a TrueType face as triangles, made once: cutting an outline into triangles is the
/// slow part of drawing text, and a sheet's thousands of labels share a few dozen letters.
fn letter(face: &coppercraft_gerber::ttf::Face, c: char, family: &str, bold: bool, italic: bool) -> std::rc::Rc<Tess> {
    use coppercraft_gerber::ttf;
    type Letters = std::collections::HashMap<(&'static str, bool, char), std::rc::Rc<Tess>>;
    thread_local! {
        static LETTERS: std::cell::RefCell<Letters> = Default::default();
    }
    LETTERS.with(|l| l.borrow_mut().entry((face.ps_name, face.synth_italic, c)).or_insert_with(|| std::rc::Rc::new(Tess::polygons(&ttf::letter(c, family, bold, italic)))).clone())
}

/// [`text`] in `font`: a TrueType family fills its glyph outlines, `Stroke` is the schematic's
/// default font. In both, text set by its bottom stands on the bottom of its line ([`sch::text_baseline`]).
/// Outlines are tessellated once per text and placement and kept.
#[allow(clippy::too_many_arguments)]
pub(crate) fn text_in(p: &egui::Painter, xf: &Xf, font: &coppercraft_model::pcb::TextFont, at: Point, s: &str, size: Coord, anchor: Align2, angle: f64, color: Color32) {
    let coppercraft_model::pcb::TextFont::TrueType { family, bold, italic } = font else {
        return text(p, xf, at, s, size, anchor, angle, color);
    };
    if xf.len(size) < 3.0 || s.is_empty() {
        return;
    }
    let frac = |a: egui::Align| match a {
        egui::Align::Min => 0.0,
        egui::Align::Center => 0.5,
        egui::Align::Max => 1.0,
    };
    let lift = if anchor.y() == egui::Align::Max { coppercraft_gerber::ttf::descent(font, size) } else { 0 };
    let at = at + pt(0, lift).rotated(angle);
    // egui's y alignment runs top down; ours is the fraction of the capitals above the baseline.
    let an: (f64, f64) = (frac(anchor.x()), 1.0 - frac(anchor.y()));
    type Key = (String, String, bool, bool, Coord, u64, u64, u64);
    type TextMesh = (Tess, coppercraft_model::geom::Rect);
    thread_local! {
        static TTF: std::cell::RefCell<std::collections::HashMap<Key, std::rc::Rc<TextMesh>>> = Default::default();
    }
    // Pin names, net labels and power names recur all over a sheet. Keep just the outline at
    // its origin, then translate it to each placement after checking its actual glyph bounds.
    let key: Key = (s.to_string(), family.clone(), *bold, *italic, size, angle.to_bits(), an.0.to_bits(), an.1.to_bits());
    let cached = TTF.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() > 20_000 {
            c.clear();
        }
        c.entry(key).or_insert_with(|| {
            let mut tess = Tess::default();
            let face = coppercraft_gerber::ttf::face(family, *bold, *italic);
            coppercraft_gerber::ttf::placed_letters(s, family, *bold, *italic, size, angle, an, |c, to| tess.add_moved(&letter(&face, c, family, *bold, *italic), to));
            let bounds = tess.pts.iter().copied().collect();
            std::rc::Rc::new((tess, bounds))
        }).clone()
    });
    let (tess, bounds) = cached.as_ref();
    if tess.tris.is_empty() {
        return;
    }
    let screen_bounds = egui::Rect::from_two_pos(xf.p(at + bounds.min), xf.p(at + bounds.max));
    if p.clip_rect().intersects(screen_bounds) {
        p.add(tess.mesh_at(xf, color, at));
    }
}

/// The net or pin name `l` in `font`, its overbar markup drawn as bars over the text.
fn name_in(p: &egui::Painter, xf: &Xf, font: &coppercraft_model::pcb::TextFont, mut l: sch::LabelPlace, color: Color32) {
    let (text, bars) = sch::parse_overbar(&l.text);
    text_in(p, xf, font, l.at, &text, l.size, align(l.anchor), l.angle, color);
    let px = xf.len(l.size);
    if px < 3.0 || bars.is_empty() {
        return;
    }
    l.text = text;
    let lines = if font.is_stroke() {
        // The default font is egui's here, the bar 0.07 of the height below the top of the line.
        let h = l.size as f64;
        let size = |s: &str| laid_out(p, s, px, color).size() / px;
        let top = (1.0 - l.anchor.1) * f64::from(size(&l.text).y) - 0.15 + f64::from(words::rise(align(l.anchor)));
        look::overbars(&l, &bars, top * h, |s| f64::from(size(s).x) * h)
    } else {
        if l.anchor.1 < 0.25 {
            l.at = l.at + pt(0, coppercraft_gerber::ttf::descent(font, l.size)).rotated(l.angle);
        }
        coppercraft_gerber::ttf::overbars(font, &l, &bars)
    };
    for line in lines {
        p.line_segment(line.map(|q| xf.p(q)), xf.stroke(look::overbar_w(l.size), 1.0, color));
    }
}

// ---- schematic

use coppercraft_render::sch_palette::*;
use coppercraft_model::sch_look as look;

/// A sheet ready to draw: part text placed clear of its neighbours, junction dots, net colours and
/// a box per item for culling to the view. All of it looks across the whole sheet, so it is worked
/// out once per change ([`SheetCache::update`] with a new key) instead of on every frame.
#[derive(Default)]
pub struct SheetCache {
    key: Option<u64>,
    labels: Vec<Option<(sch::LabelPlace, Option<sch::LabelPlace>)>>,
    junctions: Vec<Point>,
    /// Where a wire end meets a pin or another wire's end, so its corner is drawn filled.
    wire_joints: std::collections::HashSet<Point>,
    colors: Option<Vec<Option<Color32>>>,
    junction_colours: std::collections::HashMap<Point, Color32>,
    /// Where each item draws, or `None` for one that is always drawn.
    boxes: Vec<Option<coppercraft_model::geom::Rect>>,
    /// The parts the active variant gives other values, drawn in place of the items at those
    /// indexes, and the text it changes.
    built: std::collections::HashMap<usize, coppercraft_model::Shared<sch::Item>>,
    changed: Vec<coppercraft_model::geom::Rect>,
}

/// Bounds for primitives whose entire drawing stays close to their model geometry.
fn sheet_cull_box(item: &sch::Item) -> Option<coppercraft_model::geom::Rect> {
    match &item.kind {
        sch::Kind::Wire { .. } | sch::Kind::Bus { .. } | sch::Kind::BusEntry { .. }
        | sch::Kind::Junction { .. } | sch::Kind::NoErc { .. } => Some(sheet_item_box(item)),
        _ => None,
    }
}

impl SheetCache {
    /// Rebuild for `sheet` unless `key` (anything that changes when the sheet does, such as the
    /// session's edit count) and the net colour settings are the ones it was built for; says
    /// whether it rebuilt. With `built` it draws the sheet as the active variant builds it.
    pub fn update(
        &mut self, key: u64, project: &coppercraft_model::Project, index: usize,
        compiled: Option<&coppercraft_connect::Netlist>, built: Option<&coppercraft_connect::built::Built>,
    ) -> bool {
        use std::hash::{Hash, Hasher};
        let sheet = &project.sheets[index];
        let (auto, over_on) = (SHOW_NET_COLORS.load(std::sync::atomic::Ordering::Relaxed), NET_OVERRIDE.load(std::sync::atomic::Ordering::Relaxed));
        let over = if over_on { NET_COLOR_MAP.lock().unwrap_or_else(|e| e.into_inner()).clone() } else { Default::default() };
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (key, auto, over_on, &over, built.is_some()).hash(&mut h);
        let key = h.finish();
        if self.key == Some(key) {
            return false;
        }
        self.key = Some(key);
        let drawn = built.and_then(|b| b.draw(index, sheet));
        let shown = drawn.as_ref().map_or(&**sheet, |d| &d.sheet);
        let room = sch::LabelRoom::new(shown);
        self.labels = shown.items.iter().map(|i| if let sch::Kind::Component(c) = &i.kind { Some(room.labels(c)) } else { None }).collect();
        self.junctions = sch::junction_points(sheet);
        self.wire_joints = wire_joints(sheet);
        self.colors = (auto || over_on).then(|| {
            let preview;
            let compiled = match compiled {
                Some(compiled) => compiled,
                None => {
                    preview = coppercraft_connect::netlist(project);
                    &preview
                }
            };
            net_colors(sheet, &SheetNets { items: &compiled.items, sheet: index }, auto, &over)
        });
        self.junction_colours = self.colors.as_deref().map_or_else(Default::default, |colors| {
            junction_colours(sheet, &self.junctions, colors)
        });
        self.boxes = sheet.items.iter().map(|i| sheet_cull_box(i)).collect();
        (self.built, self.changed) = drawn.map(|d| (d.sheet.items.into_iter().enumerate().filter(|(k, i)| *i != sheet.items[*k]).collect(), d.changed)).unwrap_or_default();
        true
    }
}

/// Draw a net label.
pub fn net_label(p: &egui::Painter, xf: &Xf, l: &sch::Label) {
    net_label_in(p, xf, l, rgb(NET_LABEL));
}

/// A net label in colour `ink` (its own Color, when it has one).
fn net_label_in(p: &egui::Painter, xf: &Xf, l: &sch::Label, ink: Color32) {
    let (angle, anchor) = l.readable();
    glow_text(p, xf, || words::net_label_mark(l));
    name_in(p, xf, &l.font, sch::LabelPlace { text: l.text.clone(), at: l.box_bottom(), anchor, size: l.height(), angle, flipped: false }, ink);
}

/// The free text `t` of a sheet, reading `words`.
fn free_text(p: &egui::Painter, xf: &Xf, t: &sch::Text, words: &str, ink: Color32) {
    glow_text(p, xf, || tailed_box(&t.font, &sch::LabelPlace { text: words.to_string(), ..t.place() }));
    let (h, set) = (look::text_height(t.size), sch::justify_anchor(t.justify));
    let (angle, turned) = sch::upright(t.angle, set);
    // A TrueType face turns itself to read upright. The default font turns here, inside its box.
    let (at, set, angle) = if t.font.is_stroke() {
        let on = sch::text_baseline(t.at, set, h, t.angle);
        (on + (on - sch::text_baseline(on, turned, h, angle)), turned, angle)
    } else {
        (t.at, set, t.angle)
    };
    text_in(p, xf, &t.font, at, words, h, align(set), angle, ink);
}

/// The connection points to mark on the canvas: those of net labels that are selected (`ids`) or
/// that the netlist of `sheet` (at `index`) says touch nothing.
pub fn label_marks(sheet: &sch::Sheet, index: usize, nets: Option<&coppercraft_connect::Netlist>, ids: &[u64]) -> Vec<Point> {
    let loose = |id| nets.is_some_and(|n| n.loose_labels.contains(&(index, id)));
    sheet.items.iter().filter_map(|i| match &i.kind {
        sch::Kind::NetLabel(l) if ids.contains(&i.id.0) || loose(i.id) => Some(l.at),
        _ => None,
    }).collect()
}

/// The small hollow box on a net label's connection point, the same size at every zoom. Canvas only.
pub fn label_mark(p: &egui::Painter, xf: &Xf, at: Point) {
    p.rect_stroke(egui::Rect::from_center_size(xf.p(at), egui::Vec2::splat(7.0)), 0.0, Stroke::new(1.0, Color32::from_gray(0x60)), egui::StrokeKind::Middle);
}

/// Draw a sheet from a cache built from it; items whose box is outside the painter's clip
/// rectangle are skipped.
pub fn sheet_cached(p: &egui::Painter, xf: &Xf, cache: &SheetCache, sheet: &sch::Sheet) {
    for r in &cache.changed {
        p.rect_filled(egui::Rect::from_two_pos(xf.p(r.min), xf.p(r.max)).expand(2.0), 2.0, VARIANT.gamma_multiply(0.35));
    }
    let view = sheet_items(p, xf, cache, sheet, None);
    for q in cache.junctions.iter().filter(|q| view.contains(**q)) {
        let colour = cache.junction_colours.get(q).copied().unwrap_or_else(|| rgb(WIRE));
        p.circle_filled(xf.p(*q), xf.len(look::JUNCTION_R).max(2.5), colour);
    }
}

fn sheet_items(
    p: &egui::Painter, xf: &Xf, cache: &SheetCache, sheet: &sch::Sheet, highlight_ids: Option<&[u64]>,
) -> coppercraft_model::geom::Rect {
    let w = xf.stroke(254_000, 1.0, rgb(WIRE));
    // The minimum screen stroke size and junction radius remain visible at low zoom.
    let margin = xf.len(look::JUNCTION_R.max(1_270_000)).max(4.0) + glow_px();
    let clip = p.clip_rect().expand(margin);
    let view: coppercraft_model::geom::Rect = [xf.world(clip.left_top()), xf.world(clip.right_bottom())].into_iter().collect();
    let colors = if highlight_ids.is_none() { cache.colors.as_ref() } else { None };
    for (idx, item) in sheet.items.iter().enumerate() {
        if highlight_ids.is_some_and(|ids| !ids.contains(&item.id.0))
            || cache.boxes.get(idx).copied().flatten().is_some_and(|b| !b.intersects(&view))
        {
            continue;
        }
        if !sch_shown(&item.kind) {
            continue;
        }
        let item = cache.built.get(&idx).unwrap_or(item);
        match &item.kind {
            sch::Kind::Wire { points, style } => {
                let w = colors.as_ref().and_then(|c| c[idx]).map_or(w, |c| xf.stroke(254_000, 1.0, c));
                let w = if style.is_default() { w } else { xf.stroke(style.width_nm(254_000), 1.0, style.color.map_or(w.color, rgb)) };
                let mut line: Vec<Pos2> = points.iter().map(|q| xf.p(*q)).collect();
                if w.width >= 2.0 && line.len() > 1 {
                    // Strokes end flat, which leaves a notch where one meets a pin or another wire
                    // at a corner: run a straight one on by half its width, and round a slanted one.
                    let last = points.len() - 1;
                    for (end, next) in [(0, 1), (last, last - 1)] {
                        if !cache.wire_joints.contains(&points[end]) {
                            continue;
                        }
                        let d = xf.p(points[end]) - xf.p(points[next]);
                        if points[end].x == points[next].x || points[end].y == points[next].y {
                            line[end] += d.normalized() * w.width * 0.5;
                        } else {
                            p.circle_filled(line[end], w.width * 0.5, w.color);
                        }
                    }
                }
                p.add(Shape::line(line, w));
            }
            sch::Kind::Bus { points, style } => {
                p.add(Shape::line(points.iter().map(|q| xf.p(*q)).collect(), xf.stroke(style.width_nm(look::BUS_W), 2.0, style.color.map_or(rgb(WIRE), rgb))));
            }
            sch::Kind::BusEntry { a, b } => {
                p.line_segment([xf.p(*a), xf.p(*b)], w);
            }
            sch::Kind::Junction { at } => {
                let colour = if highlight_ids.is_none() { cache.junction_colours.get(at).copied() } else { None };
                p.circle_filled(xf.p(*at), xf.len(look::JUNCTION_R).max(2.5), colour.unwrap_or_else(|| rgb(WIRE)));
            }
            sch::Kind::NoErc { at, violation } => no_erc(p, xf.p(*at), xf.len(NO_ERC_R), violation.is_some(), 1.5),
            sch::Kind::NetLabel(l) => net_label_in(p, xf, l, rgb(item.style.color.unwrap_or(NET_LABEL))),
            sch::Kind::PowerPort(pp) => power_port_in(p, xf, pp, rgb(item.style.color.unwrap_or(POWER))),
            sch::Kind::Port(port) => {
                let outline: Vec<Pos2> = port.shape().iter().map(|q| xf.p(*q)).collect();
                p.add(Shape::convex_polygon(outline, fill_rgb(item.style.fill.unwrap_or(PORT_FILL)), Stroke::new(1.0 + glow_px(), rgb(item.style.color.unwrap_or(PORT_LINE)))));
                let (at, angle, anchor) = port.text_place(look::TEXT_GAP);
                name_in(p, xf, &port.font.face, sch::LabelPlace { text: port.name.clone(), at, anchor: (anchor, 0.5), size: port.font.height(), angle, flipped: false }, rgb(port.text_color.unwrap_or(PORT_TEXT)));
            }
            sch::Kind::SheetSymbol(s) => {
                let r = egui::Rect::from_two_pos(xf.p(s.at), xf.p(s.at + coppercraft_model::geom::pt(s.size.x, -s.size.y)));
                p.rect(r, 0.0, fill_rgb(SHEET_FILL), Stroke::new(1.0 + glow_px(), rgb(SHEET_LINE)), egui::StrokeKind::Middle);
                text_in(p, xf, &s.name_font.face, s.at + coppercraft_model::geom::pt(0, look::TEXT_GAP), &s.name, s.name_font.height(), Align2::LEFT_BOTTOM, 0.0, rgb(SHEET_TEXT));
                text_in(p, xf, &s.file_font.face, s.at - coppercraft_model::geom::pt(0, s.size.y + look::TEXT_GAP), &s.file, s.file_font.height(), Align2::LEFT_TOP, 0.0, rgb(SHEET_TEXT));
                for e in &s.entries {
                    sheet_entry(p, xf, s, e, false);
                }
            }
            sch::Kind::SignalHarness { points, name } => {
                p.add(Shape::line(points.iter().map(|q| xf.p(*q)).collect(), xf.stroke(look::HARNESS_W, 3.5, rgb(HARNESS))));
                if let Some(q) = points.first() {
                    text(p, xf, *q, name, look::TEXT_H, Align2::LEFT_BOTTOM, 0.0, rgb(HARNESS));
                }
            }
            sch::Kind::HarnessConnector(c) => harness_connector(p, xf, c),
            sch::Kind::Text(t) => free_text(p, xf, t, &coppercraft_model::params::special(&t.text, &[&sheet.params]), rgb(item.style.color.unwrap_or(DESIGNATOR))),
            sch::Kind::Shape(s) => sheet_shape(p, xf, s, &sheet.params),
            sch::Kind::Component(c) => component(p, xf, c, cache.labels.get(idx).cloned().flatten().unwrap_or_else(|| sch::component_labels(c)), &sheet.system_font),
            sch::Kind::TextFrame(f) => text_frame(p, xf, f),
            sch::Kind::Image(m) => picture(p, xf, m),
            sch::Kind::ParameterSet(ps) => parameter_set(p, xf, ps, &sheet.system_font),
            sch::Kind::Blanket(bl) => {
                // Altium's look: a fine dashed outline in the blanket's own colour, a triangle at
                // the top left, and the directive as an "i" circle on a stem with its name beside it.
                let c = rgb(item.style.color.unwrap_or(0xE01010));
                let w = xf.len(look::BLANKET_W).max(1.0) + glow_px();
                let dash = xf.len(look::BLANKET_DASH).max(2.0 * w);
                let mut ring: Vec<_> = bl.points.iter().map(|q| xf.p(*q)).collect();
                ring.extend(ring.first().copied());
                p.extend(Shape::dashed_line(&ring, Stroke::new(w, c), dash, dash));
                if let Some(l) = look::blanket(bl) {
                    p.add(Shape::closed_line(l.triangle.iter().map(|q| xf.p(*q)).collect(), Stroke::new(1.0, c.gamma_multiply(0.8))));
                    if bl.name.is_empty() && bl.tag.is_none() {
                        // Its directives are objects of their own.
                    } else if bl.is_diff_pair() {
                        for line in look::diff_pair(l.stem[0], bl.tag.map_or(90.0, |t| t.1)) {
                            p.add(Shape::line(line.iter().map(|q| xf.p(*q)).collect(), Stroke::new(1.5 + glow_px(), c)));
                        }
                    } else {
                        p.line_segment([xf.p(l.stem[0]), xf.p(l.stem[1])], Stroke::new(1.5 + glow_px(), c));
                        p.circle_stroke(xf.p(l.circle.0), xf.len(l.circle.1), Stroke::new(1.5 + glow_px(), c));
                        text(p, xf, l.circle.0, "i", look::TEXT_H, Align2::CENTER_CENTER, 0.0, c);
                        text(p, xf, l.label, &bl.name, look::TEXT_H, align(l.anchor), 0.0, c);
                    }
                }
            }
            sch::Kind::CompileMask { a, b } => {
                let r = egui::Rect::from_two_pos(xf.p(*a), xf.p(*b));
                p.rect(r, 0.0, Color32::from_rgba_unmultiplied(0xB0, 0xB0, 0xB0, 60), Stroke::new(1.0 + glow_px(), rgb(0x808080)), egui::StrokeKind::Middle);
            }
        }
    }
    view
}

/// Copied sheet objects drawn as they will land, for the paste tool: built once per clipboard,
/// then drawn each frame moved by the paste offset.
pub struct SheetGhost {
    sheet: sch::Sheet,
    cache: SheetCache,
}

impl SheetGhost {
    pub fn new(items: Vec<sch::Item>, font: sch::Font) -> Self {
        let sheet = sch::Sheet { items: items.into_iter().map(Into::into).collect(), system_font: font, ..Default::default() };
        let room = sch::LabelRoom::new(&sheet);
        let cache = SheetCache {
            labels: sheet.items.iter().map(|i| if let sch::Kind::Component(c) = &i.kind { Some(room.labels(c)) } else { None }).collect(),
            junctions: sch::junction_points(&sheet),
            wire_joints: wire_joints(&sheet),
            boxes: vec![None; sheet.items.len()],
            ..Default::default()
        };
        Self { sheet, cache }
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.sheet.items.len()
    }

    #[cfg(test)]
    pub fn designators(&self) -> Vec<String> {
        self.sheet.items.iter().filter_map(|i| if let sch::Kind::Component(c) = &i.kind { Some(c.designator.clone()) } else { None }).collect()
    }

    #[cfg(test)]
    pub fn items(&self) -> impl Iterator<Item = &sch::Item> {
        self.sheet.items.iter().map(|i| &**i)
    }

    /// Draw faintly, every object moved by `delta`: the view is shifted rather than the objects.
    pub fn draw(&self, p: &egui::Painter, xf: &Xf, delta: Point) {
        let xf = xf.shifted(delta);
        let mut p = p.clone();
        p.multiply_opacity(0.6);
        sheet_cached(&p, &xf, &self.cache, &self.sheet);
    }
}

/// Everything placed on a sheet, for Fit All Objects.
pub fn sheet_extent(sheet: &sch::Sheet) -> coppercraft_model::geom::Rect {
    let mut r = coppercraft_model::geom::Rect::EMPTY;
    for item in &sheet.items {
        match &item.kind {
            sch::Kind::Wire { points, .. } | sch::Kind::Bus { points, .. } | sch::Kind::SignalHarness { points, .. } => points.iter().for_each(|q| r.add(*q)),
            sch::Kind::HarnessConnector(c) => {
                r.add(c.at);
                r.add(c.at + coppercraft_model::geom::pt(c.size.x, -c.size.y));
            }
            sch::Kind::Component(c) => {
                r.add(c.placement.at);
                c.symbol.pins.iter().for_each(|p| r.add(c.placement.apply(p.hot())));
            }
            sch::Kind::NetLabel(l) => r.add(l.at),
            sch::Kind::PowerPort(p) => r.add(p.at),
            sch::Kind::Junction { at } | sch::Kind::NoErc { at, .. } => r.add(*at),
            sch::Kind::Port(p) => r.add(p.at),
            sch::Kind::SheetSymbol(s) => r.add(s.at),
            sch::Kind::Text(t) => r.add(t.at),
            sch::Kind::Shape(s) => r = r.union(s.bbox()),
            sch::Kind::TextFrame(f) => {
                let (lo, hi) = f.shown_box();
                r = r.union(coppercraft_model::geom::Rect::new(lo, hi));
            }
            sch::Kind::Image(sch::Image { a, b, .. }) | sch::Kind::CompileMask { a, b } => r = r.union(coppercraft_model::geom::Rect::new(*a, *b)),
            sch::Kind::ParameterSet(p) => r.add(p.at),
            sch::Kind::Blanket(b) => r = r.union(b.bbox()),
            _ => {}
        }
    }
    r
}


/// A drawing shape placed on a sheet: blue outline, pale fill only when `filled` (a symbol's
/// shapes use the body colours instead, see [`shape`]). `=Name` text shows that one of `params`.
fn sheet_shape(p: &egui::Painter, xf: &Xf, s: &sch::Shape, params: &[coppercraft_model::Param]) {
    let line = |w: Coord| xf.stroke(w, 1.0, rgb(DRAWING));
    let ring = |pts: Vec<Point>, w: Coord, filled: bool| {
        let pts: Vec<Pos2> = pts.into_iter().map(|q| xf.p(q)).collect();
        if filled {
            p.add(Shape::convex_polygon(pts.clone(), rgb(DRAWING_FILL), Stroke::NONE));
        }
        p.add(Shape::closed_line(pts, line(w)));
    };
    match s {
        sch::Shape::Line { a, b, width } => drop(p.line_segment([xf.p(*a), xf.p(*b)], line(*width))),
        sch::Shape::Polyline { points, width } => drop(p.add(Shape::line(points.iter().map(|q| xf.p(*q)).collect(), line(*width)))),
        sch::Shape::Bezier { points, width } => drop(p.add(Shape::line(sch::bezier(points).into_iter().map(|q| xf.p(q)).collect(), line(*width)))),
        sch::Shape::Arc { arc, width } => drop(p.add(Shape::line(arc.flatten(25_400).into_iter().map(|q| xf.p(q)).collect(), line(*width)))),
        sch::Shape::Polygon { points, width, filled } => ring(points.clone(), *width, *filled),
        sch::Shape::Rect { a, b, width, filled } => ring(vec![*a, coppercraft_model::geom::pt(b.x, a.y), *b, coppercraft_model::geom::pt(a.x, b.y)], *width, *filled),
        sch::Shape::RoundRect { a, b, radius, width, filled } => ring(sch::round_rect(*a, *b, *radius), *width, *filled),
        sch::Shape::Ellipse { centre, radius, width, filled } => ring((0..48).map(|i| {
            let t = f64::from(i) / 48.0 * std::f64::consts::TAU;
            *centre + coppercraft_model::geom::pt((radius.x as f64 * t.cos()) as Coord, (radius.y as f64 * t.sin()) as Coord)
        }).collect(), *width, *filled),
        sch::Shape::Text(t) => {
            let t = sch::Text { text: coppercraft_model::params::special(&t.text, &[params]), ..t.clone() };
            shape(p, xf, &sch::Shape::Text(t), sch::Style::default(), &|q| q, 0.0, "");
        }
    }
}

thread_local! {
    /// Textures of the project's pictures by hash; `None` for bytes that are not a PNG.
    static PICTURES: std::cell::RefCell<std::collections::HashMap<String, Option<egui::TextureHandle>>> = Default::default();
}

/// Upload any of the project's pictures not yet on the GPU (call before drawing sheets).
pub fn load_pictures(ctx: &egui::Context, images: &coppercraft_render::Images) {
    PICTURES.with(|t| {
        let mut t = t.borrow_mut();
        for (hash, png) in images {
            t.entry(hash.clone()).or_insert_with(|| {
                let img = image::load_from_memory_with_format(png, image::ImageFormat::Png).ok()?.to_rgba8();
                let size = [img.width() as usize, img.height() as usize];
                Some(ctx.load_texture(format!("pic-{hash}"), egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()), egui::TextureOptions::LINEAR))
            });
        }
    });
}

/// A picture: its texture in the box (fitted when `keep_aspect`), else just the outline.
fn picture(p: &egui::Painter, xf: &Xf, m: &sch::Image) {
    let r = egui::Rect::from_two_pos(xf.p(m.a), xf.p(m.b));
    let tex = PICTURES.with(|t| t.borrow().get(&m.hash).and_then(|x| x.as_ref().map(|h| (h.id(), h.size_vec2()))));
    match tex {
        Some((id, size)) => {
            let mut at = r;
            if m.keep_aspect && size.x > 0.0 && size.y > 0.0 {
                let k = (r.width() / size.x).min(r.height() / size.y);
                at = egui::Rect::from_center_size(r.center(), size * k);
            }
            p.image(id, at, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
        }
        None => {
            p.rect_stroke(r, 0.0, Stroke::new(1.0, rgb(DRAWING)), egui::StrokeKind::Middle);
        }
    }
    if m.border && tex.is_some() {
        p.rect_stroke(r, 0.0, Stroke::new(1.0, rgb(DRAWING)), egui::StrokeKind::Middle);
    }
}

/// A text frame (word-wrapped text in a box) or a note (yellow paper, folded corner, author).
fn text_frame(p: &egui::Painter, xf: &Xf, f: &sch::TextFrame) {
    let (lo, hi) = f.corners();
    let (ring, fold) = f.outline();
    let ring: Vec<Pos2> = ring.into_iter().map(|q| xf.p(q)).collect();
    let (paper, ink) = f.box_colours((DRAWING_FILL, DRAWING));
    let (paper, ink) = (rgb(paper), rgb(ink));
    if f.note || f.fill {
        p.add(Shape::convex_polygon(ring.clone(), paper, Stroke::NONE));
    }
    if f.note || f.border {
        p.add(Shape::closed_line(ring, f.style.border_width.map_or(Stroke::new(1.0, ink), |w| xf.stroke(w.nm(), 1.0, ink))));
    }
    if let Some(fold) = fold {
        p.add(Shape::line(fold.map(|q| xf.p(q)).to_vec(), Stroke::new(1.0, ink)));
    }
    let lines = coppercraft_gerber::ttf::frame_lines(f, hi.x - lo.x - 2 * f.margin().0);
    for (line, (at, ax)) in lines.iter().zip(f.line_places(lines.len())) {
        text_in(p, xf, &f.font, at, line, f.size, align((ax, 1.0)), 0.0, rgb(f.color.unwrap_or(DESIGNATOR)));
        if f.style.underline {
            let ink = rgb(f.color.unwrap_or(DESIGNATOR));
            p.line_segment(underline(p, xf, f, line, at, ax), xf.stroke(look::LINE_W, 1.0, ink));
        }
    }
    // Altium keeps a note's author off the sheet (it is in the note's properties), so it is not drawn here.
}

/// Where the underline of a text frame's `line` goes: along the bottom of the words as [`text_in`]
/// draws them, which in the default font is egui's layout and not the font of the picture.
fn underline(p: &egui::Painter, xf: &Xf, f: &sch::TextFrame, line: &str, at: Point, ax: f64) -> [Pos2; 2] {
    if matches!(f.font, coppercraft_model::pcb::TextFont::TrueType { .. }) {
        return coppercraft_gerber::ttf::underline(f, line, at, ax).map(|q| xf.p(q));
    }
    let (px, anchor) = (xf.len(f.size).max(1.0), align((ax, 1.0)));
    let size = laid_out(p, line, px, Color32::PLACEHOLDER).size();
    let r = anchor.anchor_size(xf.p(at) - vec2(0.0, words::rise(anchor) * px), size);
    [r.left_bottom(), r.right_bottom()]
}

/// A parameter set: the "i" circle on a stem, its name and visible parameters (as printed).
fn parameter_set(p: &egui::Painter, xf: &Xf, ps: &sch::ParameterSet, font: &sch::Font) {
    if ps.is_diff_pair() {
        for (i, l) in look::diff_pair(ps.at, ps.angle).iter().enumerate() {
            p.add(Shape::line(l.iter().map(|q| xf.p(*q)).collect(), Stroke::new(if i == 0 { 1.0 } else { 1.5 } + glow_px(), rgb(DIRECTIVE))));
        }
        return;
    }
    let l = look::directive(ps.at, ps.angle);
    let h = font.height();
    let s = Stroke::new(1.0 + glow_px(), rgb(DIRECTIVE));
    p.line_segment(l.stem.map(|q| xf.p(q)), s);
    p.circle_stroke(xf.p(l.circle.0), xf.len(l.circle.1), s);
    text_in(p, xf, &font.face, l.circle.0, "i", h, Align2::CENTER_CENTER, 0.0, rgb(DIRECTIVE));
    let shown = ps.params.iter().filter(|q| SHOW_PARAMETERS.load(std::sync::atomic::Ordering::Relaxed) && !ps.hidden.contains(&q.name)).map(|q| format!("{}={}", q.name, q.value));
    let mut at = l.label;
    for line in std::iter::once(ps.name.clone()).filter(|n| !n.is_empty()).chain(shown) {
        text_in(p, xf, &font.face, at, &line, h, align(l.anchor), 0.0, rgb(DIRECTIVE));
        at = at - coppercraft_model::geom::pt(0, h);
    }
}

/// A harness connector: a pale box with the type above it, each entry as a small flag on the
/// entry edge with its name inside, and a square where the signal harness leaves.
fn harness_connector(p: &egui::Painter, xf: &Xf, c: &sch::HarnessConnector) {
    use coppercraft_connect::harness::{entry_point, entry_side, exit_point};
    let line = Stroke::new(1.0 + glow_px(), rgb(HARNESS));
    let r = egui::Rect::from_two_pos(xf.p(c.at), xf.p(c.at + coppercraft_model::geom::pt(c.size.x, -c.size.y)));
    p.rect(r, 0.0, fill_rgb(HARNESS_FILL), line, egui::StrokeKind::Middle);
    text(p, xf, c.at, &c.type_name, look::TEXT_H, Align2::LEFT_BOTTOM, 0.0, rgb(HARNESS));
    let inward = match entry_side(c) {
        sch::Side::Left => (1.0, 0.0),
        sch::Side::Right => (-1.0, 0.0),
        sch::Side::Top => (0.0, -1.0),
        sch::Side::Bottom => (0.0, 1.0),
    };
    for e in &c.entries {
        let at = entry_point(c, e);
        let (w, h) = (xf.len(1_016_000), xf.len(1_016_000));
        let a = xf.p(at);
        let flag = egui::Rect::from_center_size(a + vec2(inward.0 * w, -inward.1 * h) * 0.5, vec2(w, h));
        p.rect(flag, 0.0, rgb(HARNESS), line, egui::StrokeKind::Middle);
        let anchor = match entry_side(c) {
            sch::Side::Left => Align2::LEFT_CENTER,
            sch::Side::Right => Align2::RIGHT_CENTER,
            sch::Side::Top => Align2::CENTER_TOP,
            sch::Side::Bottom => Align2::CENTER_BOTTOM,
        };
        text(p, xf, at + coppercraft_model::geom::pt((inward.0 * 1_524_000.0) as Coord, (inward.1 * 1_524_000.0) as Coord), &e.name, look::TEXT_H, anchor, 0.0, rgb(HARNESS));
    }
    let ex = xf.p(exit_point(c));
    let s = xf.len(1_270_000).max(3.0);
    p.rect_filled(egui::Rect::from_center_size(ex, vec2(s, s)), 0.0, rgb(HARNESS));
}

/// The port cross references of sheet `si`, worked out from the design when the sheet shows them.
pub fn port_xrefs(p: &egui::Painter, xf: &Xf, project: &coppercraft_model::Project, si: usize) {
    for x in coppercraft_connect::xref::port_xrefs(project, si) {
        text(p, xf, x.at, &x.text, look::TEXT_H, anchor(x.justify), 0.0, rgb(PORT_TEXT));
    }
}

fn anchor(j: sch::Justify) -> Align2 {
    use sch::Justify::*;
    match j {
        BottomLeft => Align2::LEFT_BOTTOM,
        BottomCentre => Align2::CENTER_BOTTOM,
        BottomRight => Align2::RIGHT_BOTTOM,
        MiddleLeft => Align2::LEFT_CENTER,
        MiddleCentre => Align2::CENTER_CENTER,
        MiddleRight => Align2::RIGHT_CENTER,
        TopLeft => Align2::LEFT_TOP,
        TopCentre => Align2::CENTER_TOP,
        TopRight => Align2::RIGHT_TOP,
    }
}

/// Fill `ring`, which may be concave.
pub fn fill_ring(p: &egui::Painter, xf: &Xf, ring: &[Point], c: Color32) {
    let flat: Vec<f64> = ring.iter().flat_map(|q| [q.x as f64, q.y as f64]).collect();
    let tris = earcutr::earcut(&flat, &[], 2).unwrap_or_default();
    let vertices = ring.iter().map(|q| egui::epaint::Vertex { pos: xf.p(*q), uv: egui::epaint::WHITE_UV, color: c }).collect();
    p.add(Shape::mesh(egui::Mesh { indices: tris.into_iter().map(|i| i as u32).collect(), vertices, ..Default::default() }));
}

/// `rot` turns symbol text with its part (texts are stored in the symbol's frame).
fn shape(p: &egui::Painter, xf: &Xf, s: &sch::Shape, style: sch::Style, f: &dyn Fn(Point) -> Point, rot: f64, designator: &str) {
    // Lines, arcs and polygons are blue; rectangles keep the dark red body colours.
    let line = |w: Coord| xf.stroke(w, 1.0, rgb(SYMBOL_LINE));
    let edge = |w: Coord| xf.stroke(w, 1.0, rgb(BODY_LINE));
    match s {
        sch::Shape::Line { a, b, width } => {
            p.line_segment([xf.p(f(*a)), xf.p(f(*b))], line(*width));
        }
        sch::Shape::Polyline { points, width } | sch::Shape::Bezier { points, width } => {
            p.add(Shape::line(points.iter().map(|q| xf.p(f(*q))).collect(), line(*width)));
        }
        sch::Shape::Polygon { points, width, filled } => {
            let ring: Vec<Point> = points.iter().map(|q| f(*q)).collect();
            if !style.hollow {
                fill_ring(p, xf, &ring, if *filled { rgb(SYMBOL_LINE) } else { fill_rgb(style.fill.unwrap_or(BODY_FILL)) });
            }
            p.add(Shape::closed_line(ring.iter().map(|q| xf.p(*q)).collect(), line(*width)));
        }
        sch::Shape::Rect { a, b, width, filled } | sch::Shape::RoundRect { a, b, width, filled, .. } => {
            let pts = [*a, coppercraft_model::geom::pt(b.x, a.y), *b, coppercraft_model::geom::pt(a.x, b.y)].map(|q| xf.p(f(q)));
            let body = if *filled { rgb(BODY_LINE) } else { fill_rgb(BODY_FILL) };
            p.add(Shape::convex_polygon(pts.to_vec(), body, edge(*width)));
        }
        sch::Shape::Arc { arc, width } => {
            p.add(Shape::line(arc.flatten(25_400).into_iter().map(|q| xf.p(f(q))).collect(), line(*width)));
        }
        sch::Shape::Ellipse { centre, radius, width, filled } => {
            let pts: Vec<Pos2> = (0..32).map(|i| {
                let t = i as f64 / 32.0 * std::f64::consts::TAU;
                xf.p(f(*centre + coppercraft_model::geom::pt((radius.x as f64 * t.cos()) as Coord, (radius.y as f64 * t.sin()) as Coord)))
            }).collect();
            p.add(Shape::convex_polygon(pts, if *filled { fill_rgb(BODY_FILL) } else { Color32::TRANSPARENT }, edge(*width)));
        }
        sch::Shape::Text(t) => {
            let s = t.text.replace(".Designator", designator);
            // Text that would read upside down turns half a turn and keeps its anchor corner, as in Altium.
            let a = (t.angle + rot).rem_euclid(360.0);
            let (a, al) = if a > 90.5 && a <= 270.5 { (a - 180.0, anchor(t.justify).flipped_x().flipped_y()) } else { (a, anchor(t.justify)) };
            text_in(p, xf, &t.font, f(t.at), &s, look::text_height(t.size), al, a, rgb(DESIGNATOR));
        }
    }
}

/// Exact shared endpoints of open blue symbol strokes. Separate strokes can meet without
/// belonging to the same polyline, and an open switch contact must keep its original gap.
fn symbol_stroke_joins(symbol: &sch::Symbol) -> Vec<(Point, Coord)> {
    let mut ends: std::collections::HashMap<Point, (usize, Coord)> = Default::default();
    for shape in &symbol.shapes {
        let (first, last, width) = match shape {
            sch::Shape::Line { a, b, width } => (a, b, *width),
            sch::Shape::Polyline { points, width } | sch::Shape::Bezier { points, width }
                if points.len() >= 2 => (&points[0], &points[points.len() - 1], *width),
            _ => continue,
        };
        if first == last {
            continue;
        }
        for end in [first, last] {
            ends.entry(*end).and_modify(|(count, w)| {
                *count += 1;
                *w = (*w).min(width);
            }).or_insert((1, width));
        }
    }
    ends.into_iter().filter_map(|(at, (count, width))| (count > 1).then_some((at, width))).collect()
}

/// `pins` is the sheet's system font, which pin names and numbers are drawn in.
fn component(p: &egui::Painter, xf: &Xf, c: &sch::Component, labels: (sch::LabelPlace, Option<sch::LabelPlace>), pins: &sch::Font) {
    let f = |q: Point| c.placement.apply(q);
    for (i, s) in c.symbol.shapes.iter().enumerate() {
        // The designator and comment are placed by `sch::component_labels`, clear of the pins.
        if !matches!(s, sch::Shape::Text(t) if t.text.contains(".Designator")) {
            shape(p, xf, s, c.symbol.style(i), &f, c.placement.rotation, &c.designator);
        }
    }
    if xf.len(look::LINE_W) >= 2.0 {
        for (at, width) in symbol_stroke_joins(&c.symbol) {
            let stroke = xf.stroke(width, 1.0, rgb(SYMBOL_LINE));
            p.circle_filled(xf.p(f(at)), stroke.width * 0.5, stroke.color);
        }
    }
    let hidden_too = SHOW_HIDDEN_PINS.load(std::sync::atomic::Ordering::Relaxed);
    for pin in c.symbol.pins.iter().filter(|pin| (!pin.hidden || hidden_too) && (pin.part == 0 || pin.part == c.part)) {
        let (a, b) = (f(pin.at), f(pin.hot()));
        p.line_segment([xf.p(a), xf.p(b)], xf.stroke(look::LINE_W, 1.0, rgb(PIN)));
        if !pin.hide_number && SHOW_PIN_NUMBERS.load(std::sync::atomic::Ordering::Relaxed) {
            pin_number(p, xf, pin, a, b, pins);
        }
        if SHOW_PIN_NAMES.load(std::sync::atomic::Ordering::Relaxed) {
            pin_name(p, xf, sch::pin_label(&c.symbol, pin, &c.placement), pin, pins);
        }
    }
    let (d, v) = labels;
    use coppercraft_model::part_text::{self, COMMENT_TEXT, DESIGNATOR_TEXT};
    text_in(p, xf, &part_text::get(c, DESIGNATOR_TEXT).font, d.at, &d.text, d.size, align(d.anchor), d.angle, rgb(DESIGNATOR));
    if let Some(v) = v {
        text_in(p, xf, &part_text::get(c, COMMENT_TEXT).font, v.at, &v.text, v.size, align(v.anchor), v.angle, rgb(PARAMETER));
    }
    // Visible parameters, each its own text as in Altium.
    let params = if SHOW_PARAMETERS.load(std::sync::atomic::Ordering::Relaxed) { coppercraft_model::params::component_params(c) } else { vec![] };
    for (_, l) in params {
        text(p, xf, l.at, &l.text, l.size, align(l.anchor), l.angle, rgb(PARAMETER));
    }
    if SHOW_HIDDEN_FIELDS.load(std::sync::atomic::Ordering::Relaxed) {
        // The parameters the part does not already draw, in grey under it.
        let bx = Some(component_box(c)).filter(|r| !r.is_empty()).unwrap_or_else(|| coppercraft_model::geom::Rect::new(c.placement.at, c.placement.at));
        let size = look::TEXT_H;
        let mut y = bx.min.y - size * 2;
        for q in c.params.iter().filter(|q| !q.value.is_empty() && !["designator", "comment"].contains(&q.name.to_ascii_lowercase().as_str()) && !c.shown.iter().flatten().any(|t| t.name.eq_ignore_ascii_case(&q.name))) {
            text(p, xf, coppercraft_model::geom::pt(bx.min.x, y), &format!("{}={}", q.name, q.value), size, Align2::LEFT_CENTER, 0.0, rgb(0x808080));
            y -= size * 3 / 2;
        }
    }
}

pub fn power_port(p: &egui::Painter, xf: &Xf, pp: &sch::PowerPort) {
    power_port_in(p, xf, pp, rgb(POWER));
}

/// A power port in colour `ink` (its own Color, when it has one).
fn power_port_in(p: &egui::Painter, xf: &Xf, pp: &sch::PowerPort, ink: Color32) {
    let s = xf.stroke(look::LINE_W, 1.0, ink);
    let l = look::power_port(pp);
    for [a, b] in &l.lines {
        p.line_segment([xf.p(*a), xf.p(*b)], s);
    }
    if let Some((c, r)) = l.ring {
        p.circle_stroke(xf.p(c), xf.len(r), s);
    }
    if pp.show_net {
        let name = words::power_name(pp, &l);
        glow_text(p, xf, || tailed_box(&pp.font.face, &sch::LabelPlace { text: sch::parse_overbar(&pp.net).0, ..name.clone() }));
        name_in(p, xf, &pp.font.face, name, ink);
    }
}

/// The egui alignment of a model anchor ((0, 0) bottom left, y up).
fn align(a: (f64, f64)) -> Align2 {
    let at = |f: f64, lo, hi| if f < 0.25 { lo } else if f > 0.75 { hi } else { egui::Align::Center };
    Align2([at(a.0, egui::Align::Min, egui::Align::Max), at(a.1, egui::Align::Max, egui::Align::Min)])
}

// ---- board

pub struct LayerLook {
    pub layer: pcb::Layer,
    pub color: Color32,
    pub visible: bool,
    /// How strongly the layer is drawn: less than 1 fades it.
    pub dim: f32,
}

impl LayerLook {
    pub fn new(layer: pcb::Layer, color: Color32, visible: bool) -> Self {
        Self { layer, color, visible, dim: 1.0 }
    }

    /// `color` as strong as `dim`: see-through, and opaque as it would look over the grey `ground`. Tracks,
    /// pads and text take the second, so where two of them overlap (every corner of a track) the layer
    /// stays one even colour. A pour is one shape, so it can stay see-through and show the layers under it.
    fn dimmed(color: Color32, dim: f32, ground: u8) -> (Color32, Color32) {
        let c = color.gamma_multiply(dim);
        let rest = f32::from(ground) * (1.0 - dim) * f32::from(color.a()) / 255.0;
        let [r, g, b] = [c.r(), c.g(), c.b()].map(|v| v.saturating_add(rest.round() as u8));
        (c, Color32::from_rgba_premultiplied(r, g, b, color.a()))
    }
}

/// The colour layer `l` is drawn in: the user's (Preferences > Layer Colors), else the default.
pub fn layer_color(l: pcb::Layer, copper: usize) -> Color32 {
    if crate::shell::prefs::layer_colors_changed()
        && let Some(c) = crate::shell::prefs::layer_color(&layer_name(l, copper))
    {
        return rgb(c);
    }
    default_layer_color(l, copper)
}

/// Altium's default layer colours. Copper `n` between top and bottom is Mid-Layer `n`.
pub fn default_layer_color(l: pcb::Layer, copper: usize) -> Color32 {
    use pcb::Layer::*;
    const MID: [u32; 8] = [0xBC8E00, 0x70DBFA, 0x00CC66, 0x9966FF, 0x00FFFF, 0x800080, 0xFF00FF, 0x808000];
    const PLANE: [u32; 4] = [0x008000, 0x800000, 0x808000, 0x008080];
    const MECH: [u32; 16] = [
        0xFF00FF, 0x800080, 0x008000, 0x808000, 0xFF6600, 0x0080FF, 0x00FF80, 0xFFAAFF, 0xB0B000, 0x80FFFF, 0x6699FF, 0xFF9999, 0xCC66FF, 0x99FF66, 0x00CCCC, 0xFFCC66,
    ];
    let pick = |t: &[u32], n: u8| rgb(t[(n.max(1) as usize - 1) % t.len()]);
    match l {
        Copper(0) => rgb(0xFF0000),
        Copper(n) if n as usize + 1 >= copper => rgb(0x0000FF),
        Copper(n) => pick(&MID, n),
        Plane(n) => pick(&PLANE, n + 1),
        Mechanical(n) => pick(&MECH, n),
        TopOverlay => rgb(0xFFFF00),
        BottomOverlay => rgb(0x808000),
        TopPaste => rgb(0x808080),
        BottomPaste => rgb(0x800000),
        TopSolder => rgb(0x800080),
        BottomSolder => rgb(0xFF00FF),
        KeepOut => rgb(0xFF00FF),
        DrillGuide => rgb(0x800000),
        DrillDrawing => rgb(0xFF002A),
        MultiLayer => rgb(0xC0C0C0),
    }
}

/// Altium's default name for a layer on a board with `copper` copper layers.
pub fn layer_name(l: pcb::Layer, copper: usize) -> String {
    use pcb::Layer::*;
    match l {
        Copper(0) => "Top Layer".into(),
        Copper(n) if n as usize + 1 >= copper => "Bottom Layer".into(),
        Copper(n) => format!("Mid-Layer {n}"),
        Plane(n) => format!("Internal Plane {}", n + 1),
        Mechanical(n) => format!("Mechanical {n}"),
        TopOverlay => "Top Overlay".into(),
        BottomOverlay => "Bottom Overlay".into(),
        TopPaste => "Top Paste".into(),
        BottomPaste => "Bottom Paste".into(),
        TopSolder => "Top Solder".into(),
        BottomSolder => "Bottom Solder".into(),
        KeepOut => "Keep-Out Layer".into(),
        DrillGuide => "Drill Guide".into(),
        DrillDrawing => "Drill Drawing".into(),
        MultiLayer => "Multi-Layer".into(),
    }
}

/// The board's layer tabs in Altium's order with their names: copper and planes in stack order
/// (named as in the stack), Mechanical 1 and every other mechanical layer in `used`, then the
/// overlays, paste, solder, drill guide, keep-out, drill drawing and multi-layer.
pub fn board_layers(b: &pcb::Board, used: &[pcb::Layer]) -> Vec<(pcb::Layer, String)> {
    use pcb::Layer::*;
    let copper = b.stack.copper_count().max(2);
    let mut out: Vec<(pcb::Layer, String)> = b
        .stack
        .layers
        .iter()
        .filter_map(|s| s.layer.filter(|l| matches!(l, Copper(_) | Plane(_))).map(|l| (l, if s.name.trim().is_empty() { layer_name(l, copper) } else { s.name.trim().to_string() })))
        .collect();
    if out.is_empty() {
        out = [Copper(0), Copper(1)].map(|l| (l, layer_name(l, 2))).into();
    }
    let mut mech: Vec<u8> = used.iter().filter_map(|l| if let Mechanical(n) = l { Some(*n) } else { None }).chain([1]).collect();
    mech.sort_unstable();
    mech.dedup();
    out.extend(mech.into_iter().map(|n| (Mechanical(n), layer_name(Mechanical(n), copper))));
    out.extend([TopOverlay, BottomOverlay, TopPaste, BottomPaste, TopSolder, BottomSolder, DrillGuide, KeepOut, DrillDrawing, MultiLayer].map(|l| (l, layer_name(l, copper))));
    out
}

impl BoardCache {
    /// Every layer something on the board is drawn on (after the last [`BoardCache::update`]).
    pub fn used_layers(&self) -> Vec<pcb::Layer> {
        self.layers.iter().map(|l| l.0).collect()
    }
}

/// Every primitive on the board with its layer, footprints included, in board space.
fn primitives(b: &pcb::Board, special: bool) -> Vec<Prim> {
    let flip = b.flip();
    let mut out: Vec<Prim> = vec![];
    for i in &b.items {
        out.push((layer_of(&i.kind), i.kind.clone(), i.net));
    }
    // Drill and layer stack tables, drawn from the board as the Gerber plots them.
    out.extend(coppercraft_gerber::table::board_kinds(b).into_iter().map(|k| (layer_of(&k), k, None)));
    for c in &b.components {
        for i in &c.footprint.items {
            let k = seen_kind(c, &i.kind, flip, special);
            let net = match &k {
                pcb::Kind::Pad(pad) => pad.net.or(i.net),
                _ => i.net,
            };
            out.push((layer_of(&k), k, net));
        }
    }
    out
}

/// What each of [`primitives`] belongs to, in the same order.
fn owners(b: &pcb::Board, count: usize) -> Vec<Owner> {
    let parts: Vec<Owner> = b.components.iter().flat_map(|c| c.footprint.items.iter().map(|i| (c.id.0, i.id.0))).collect();
    let mut out: Vec<Owner> = b.items.iter().map(|i| (i.id.0, 0)).collect();
    // The tables come between the two and belong to nothing.
    out.resize(count.saturating_sub(parts.len()), (0, 0));
    out.extend(parts);
    out
}

/// Which copper of a through-hole pad shows while a layer is worked on: the bottom's from the bottom,
/// the inner layers' from one of those, else the top's.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum PadSide {
    #[default]
    Top,
    Mid,
    Bottom,
}

impl PadSide {
    pub fn of(b: &pcb::Board, active: Option<pcb::Layer>) -> Self {
        match (board_side(b, active), active) {
            (Some(true), _) => Self::Bottom,
            (None, Some(pcb::Layer::Copper(_) | pcb::Layer::Plane(_))) => Self::Mid,
            _ => Self::Top,
        }
    }

    /// `k`, and when it is a pad with another shape or size on this side, with that.
    pub fn see(self, k: &pcb::Kind) -> std::borrow::Cow<'_, pcb::Kind> {
        let pcb::Kind::Pad(pad) = k else { return std::borrow::Cow::Borrowed(k) };
        let own = match self {
            Self::Top => None,
            Self::Mid => pad.mid,
            Self::Bottom => pad.bottom,
        };
        own.map_or(std::borrow::Cow::Borrowed(k), |(shape, size)| std::borrow::Cow::Owned(pcb::Kind::Pad(pcb::Pad { shape, size, ..pad.clone() })))
    }
}

/// The side of `b` layer `active` is on: true for the bottom, `None` for neither.
pub fn board_side(b: &pcb::Board, active: Option<pcb::Layer>) -> Option<bool> {
    use pcb::Layer::{Copper, TopOverlay, TopPaste, TopSolder};
    match active? {
        Copper(0) | TopOverlay | TopPaste | TopSolder => Some(false),
        Copper(n) if n >= b.stack.copper_count().max(2) as u8 - 1 => Some(true),
        l => bottom_side(l).then_some(true),
    }
}

/// [`placed_kind`] as it is seen on the board: a flipped part's pads have their top copper at the
/// bottom. What a part's own pad says of itself stays as its footprint has it.
pub fn seen_kind(c: &pcb::Component, k: &pcb::Kind, flip: Flip, special: bool) -> pcb::Kind {
    let mut k = placed_kind(c, k, flip, special);
    if let pcb::Kind::Pad(pad) = &mut k && c.placement.mirror {
        pad.swap_sides();
    }
    k
}

/// A primitive of a placed part's footprint in board space, on the layer it lands on.
pub fn placed_kind(c: &pcb::Component, k: &pcb::Kind, flip: Flip, special: bool) -> pcb::Kind {
    let pl = c.placement.xf();
    let mut k = k.clone();
    let side = |l: pcb::Layer| if pl.mirror { l.other_side(flip) } else { l };
    match &mut k {
        pcb::Kind::Track { layer, a, b, .. } => (*layer, *a, *b) = (side(*layer), pl.apply(*a), pl.apply(*b)),
        pcb::Kind::Arc { layer, arc, .. } => {
            *layer = side(*layer);
            let s = pl.apply(arc.start_point());
            arc.centre = pl.apply(arc.centre);
            arc.start = ((s.y - arc.centre.y) as f64).atan2((s.x - arc.centre.x) as f64).to_degrees();
            if pl.mirror {
                arc.sweep = -arc.sweep;
            }
        }
        pcb::Kind::Pad(pad) => {
            pad.layer = side(pad.layer);
            pad.at = pl.apply(pad.at);
            pad.angle = pl.angle(pad.angle);
        }
        pcb::Kind::Via(v) => v.at = pl.apply(v.at),
        pcb::Kind::Text(t) => {
            *t = pcb::Text { layer: side(t.layer), ..coppercraft_gerber::font::placed_text(t, &pl) };
            if special {
                t.text = part_text::special(c, &t.text);
            }
        }
        pcb::Kind::Region { layer, polygon, .. } => {
            *layer = side(*layer);
            polygon.outline.iter_mut().chain(polygon.holes.iter_mut().flatten()).for_each(|q| *q = pl.apply(*q));
        }
        pcb::Kind::Fill { layer, a, b, angle } => {
            *layer = side(*layer);
            shape::place_fill(a, b, angle, &pl);
        }
        pcb::Kind::Pour(_) => {}
        pcb::Kind::Dimension(d) => {
            d.layer = side(d.layer);
            d.transform(&pl);
        }
    }
    k
}

pub fn layer_of(k: &pcb::Kind) -> pcb::Layer {
    match k {
        pcb::Kind::Track { layer, .. } | pcb::Kind::Arc { layer, .. } | pcb::Kind::Fill { layer, .. } | pcb::Kind::Region { layer, .. } => *layer,
        pcb::Kind::Via(_) => pcb::Layer::MultiLayer,
        pcb::Kind::Pad(p) => p.layer,
        pcb::Kind::Text(t) => t.layer,
        pcb::Kind::Pour(p) => p.layer,
        pcb::Kind::Dimension(d) => d.layer,
    }
}

/// The closed line through `pts` (screen points), its corners kept to the line. egui joins two
/// edges in a point as long as they are sharp, so where a line turns back on itself the join runs
/// right across the window. Points too close to tell apart are dropped, the last against the
/// first too, and at a corner sharper than about 30 degrees the line ends and starts again.
pub fn closed_line(pts: impl IntoIterator<Item = Pos2>, stroke: Stroke) -> Shape {
    const APART: f32 = 0.25;
    let mut ring: Vec<Pos2> = vec![];
    for q in pts {
        if ring.last().is_none_or(|l| l.distance(q) >= APART) {
            ring.push(q);
        }
    }
    while ring.len() > 1 && ring[0].distance(ring[ring.len() - 1]) < APART {
        ring.pop();
    }
    let n = ring.len();
    if n < 2 {
        return Shape::Noop;
    }
    let sharp = |i: usize| (ring[i] - ring[(i + n - 1) % n]).normalized().dot((ring[(i + 1) % n] - ring[i]).normalized()) < -0.87;
    let ends: Vec<usize> = (0..n).filter(|&i| sharp(i)).collect();
    if ends.is_empty() {
        return Shape::closed_line(ring, stroke);
    }
    let run = |k: usize| {
        let (from, to) = (ends[k], ends.get(k + 1).copied().unwrap_or(ends[0] + n));
        Shape::line((from..=to).map(|i| ring[i % n]).collect(), stroke)
    };
    Shape::Vec((0..ends.len()).map(run).collect())
}

pub fn outline_points(b: &pcb::Board) -> Vec<Point> {
    let mut pts = vec![];
    for e in &b.outline {
        match e {
            pcb::Edge::Line { a, b } => {
                pts.push(*a);
                pts.push(*b);
            }
            pcb::Edge::Arc { arc } => pts.extend(arc.flatten(25_400)),
        }
    }
    pts.dedup();
    pts
}

pub fn board_extent(b: &pcb::Board) -> coppercraft_model::geom::Rect {
    let mut r: coppercraft_model::geom::Rect = outline_points(b).into_iter().collect();
    for c in &b.components {
        let fb = footprint_box(c);
        if fb.is_empty() {
            r.add(c.placement.at);
        } else {
            r.add(fb.min);
            r.add(fb.max);
        }
    }
    // Free tracks and text (dimensions and notes reach past the board), and the drill and layer
    // stack tables.
    let tables = coppercraft_gerber::table::board_kinds(b);
    for k in b.items.iter().map(|i| &i.kind).chain(&tables) {
        match k {
            pcb::Kind::Track { a, b, .. } => {
                r.add(*a);
                r.add(*b);
            }
            pcb::Kind::Text(t) => text_corners(t).into_iter().for_each(|p| r.add(p)),
            _ => {}
        }
    }
    r
}

/// The corners of a board text's box. Outline fonts are taken as one text height a character.
fn text_corners(t: &pcb::Text) -> [Point; 4] {
    let wide = if t.font.is_stroke() { coppercraft_model::stroke_font::width_spaced(&t.text, t.height, t.font.altium_spacing()) as f64 } else { t.height as f64 * t.text.chars().count() as f64 };
    let len = wide * if t.mirror { -1.0 } else { 1.0 };
    let (s, c) = t.angle.to_radians().sin_cos();
    let along = coppercraft_model::geom::pt((len * c).round() as i64, (len * s).round() as i64);
    let above = |h: i64| coppercraft_model::geom::pt((-(h as f64) * s).round() as i64, (h as f64 * c).round() as i64);
    let (up, low) = (above(t.height), above(if t.font.is_stroke() { -coppercraft_model::stroke_font::depth(&t.text, t.height) } else { 0 }));
    [t.at + low, t.at + along + low, t.at + up, t.at + along + up]
}

type Prim = (pcb::Layer, pcb::Kind, Option<pcb::NetId>);
type Entry = rstar::primitives::GeomWithData<rstar::primitives::Rectangle<[i64; 2]>, usize>;

/// Board-space geometry tessellated once: a polygon's points with its triangles (pours, regions,
/// the board shape), or with no triangles a polyline (an arc).
#[derive(Default)]
pub struct Tess {
    pts: Vec<Point>,
    tris: Vec<u32>,
    /// A big fill cut into tiles ([`Tess::tiled`]), so a view draws only the tiles it shows.
    tiles: Vec<Tile>,
}

/// A patch of a fill: its bounds, and its own run of the points and of the triangles.
struct Tile {
    bounds: coppercraft_model::geom::Rect,
    pts: std::ops::Range<usize>,
    tris: std::ops::Range<usize>,
}

impl Tess {
    fn polygons<'a>(polys: impl IntoIterator<Item = &'a coppercraft_model::geom::Polygon>) -> Tess {
        let mut t = Tess::default();
        for poly in polys {
            if poly.outline.len() < 3 {
                continue;
            }
            let rings = std::iter::once(&poly.outline).chain(&poly.holes);
            if rings.clone().map(Vec::len).sum::<usize>() <= coppercraft_3d::geo::FACE_REGION_VERTICES {
                t.add_polygon(rings.map(|ring| ring.iter().copied()));
            } else {
                use coppercraft_3d::geo;
                let mut contours = vec![];
                geo::polygon(&poly.outline, &poly.holes, &mut contours);
                geo::face_regions(&contours, |part| {
                    t.add_polygon(part.iter().map(|ring| ring.iter().map(|p| pt(p.x, p.y))));
                });
            }
        }
        t
    }

    fn add_polygon(&mut self, rings: impl IntoIterator<Item = impl Iterator<Item = Point>>) {
        let base = self.pts.len() as u32;
        let mut flat: Vec<f64> = vec![];
        let mut starts = vec![];
        for (i, ring) in rings.into_iter().enumerate() {
            if i > 0 {
                starts.push(flat.len() / 2);
            }
            for q in ring {
                flat.extend([q.x as f64, q.y as f64]);
                self.pts.push(q);
            }
        }
        self.tris.extend(earcutr::earcut(&flat, &starts, 2).unwrap_or_default().into_iter().map(|i| base + i as u32));
    }

    /// Points with no triangles: a polyline, or pairs of points that are separate lines.
    fn lines(pts: Vec<Point>) -> Tess {
        Tess { pts, ..Default::default() }
    }

    /// Triangles a tile holds: small enough that a close view skips most of a pour, big enough
    /// that the whole board is a few hundred tiles.
    const TILE: usize = 2048;

    /// The same triangles sorted into a grid of tiles, each with its own copy of its points. A
    /// pour covers the board, so without tiles every view would draw all of it.
    fn tiled(self) -> Tess {
        let count = self.tris.len() / 3;
        if count < 2 * Self::TILE {
            return self;
        }
        let all: coppercraft_model::geom::Rect = self.pts.iter().copied().collect();
        let side = ((count / Self::TILE) as f64).sqrt().ceil() as Coord;
        let cell = |i: usize| {
            let [a, b, c] = [0, 1, 2].map(|k| self.pts[self.tris[3 * i + k] as usize]);
            let along = |v: Coord, lo: Coord, hi: Coord| (v / 3 - lo) * side / (hi - lo + 1);
            along(a.y + b.y + c.y, all.min.y, all.max.y) * side + along(a.x + b.x + c.x, all.min.x, all.max.x)
        };
        let mut order: Vec<(Coord, usize)> = (0..count).map(|i| (cell(i), i)).collect();
        order.sort_unstable();
        let mut out = Tess::default();
        // Where each point went, which counts only when that is inside the tile being filled.
        let mut slot = vec![u32::MAX; self.pts.len()];
        for run in order.chunk_by(|a, b| a.0 == b.0) {
            let (first, tris) = (out.pts.len(), out.tris.len());
            for v in run.iter().flat_map(|&(_, i)| &self.tris[3 * i..3 * i + 3]).map(|&v| v as usize) {
                if slot[v] == u32::MAX || (slot[v] as usize) < first {
                    slot[v] = out.pts.len() as u32;
                    out.pts.push(self.pts[v]);
                }
                out.tris.push(slot[v]);
            }
            out.tiles.push(Tile { bounds: out.pts[first..].iter().copied().collect(), pts: first..out.pts.len(), tris: tris..out.tris.len() });
        }
        out
    }

    /// Add `other` with each of its points moved by `to`.
    fn add_moved(&mut self, other: &Tess, to: &dyn Fn(Point) -> Point) {
        let base = self.pts.len() as u32;
        self.pts.extend(other.pts.iter().map(|q| to(*q)));
        self.tris.extend(other.tris.iter().map(|i| base + i));
    }

    fn mesh(&self, xf: &Xf, c: Color32) -> Shape {
        self.mesh_at(xf, c, pt(0, 0))
    }

    fn mesh_at(&self, xf: &Xf, c: Color32, at: Point) -> Shape {
        let mut mesh = egui::Mesh::default();
        self.fill(&mut mesh, xf, c, at, None);
        Shape::mesh(mesh)
    }

    /// Add the triangles, moved by `at`, to `out`: all of them, or of a tiled fill only the tiles
    /// that meet `view` (board space).
    fn fill(&self, out: &mut egui::Mesh, xf: &Xf, c: Color32, at: Point, view: Option<&coppercraft_model::geom::Rect>) {
        let whole = [Tile { bounds: coppercraft_model::geom::Rect::EMPTY, pts: 0..self.pts.len(), tris: 0..self.tris.len() }];
        let tiles = if self.tiles.is_empty() { &whole[..] } else { &self.tiles[..] };
        for t in tiles.iter().filter(|t| self.tiles.is_empty() || view.is_none_or(|v| v.intersects(&t.bounds))) {
            let shift = (out.vertices.len() as u32).wrapping_sub(t.pts.start as u32);
            out.vertices.extend(self.pts[t.pts.clone()].iter().map(|q| egui::epaint::Vertex { pos: xf.p(at + *q), uv: egui::epaint::WHITE_UV, color: c }));
            out.indices.extend(self.tris[t.tris.clone()].iter().map(|i| i.wrapping_add(shift)));
        }
    }
}

/// A board ready to draw: its primitives in board space, footprints included, tessellated, in
/// an R-tree for culling to the view, and grouped by layer in paint order. Rebuild it when the
/// board changes ([`BoardCache::update`] with a new key); a frame then only touches what is on
/// screen.
#[derive(Default)]
pub struct BoardCache {
    key: Option<u64>,
    /// What this was built from: the board, and whether special strings were filled in.
    source: Option<(pcb::Board, bool)>,
    side: PadSide,
    prims: Vec<Prim>,
    owners: Vec<Owner>,
    tess: Vec<Option<Tess>>,
    tree: rstar::RTree<Entry>,
    layers: Vec<(pcb::Layer, Vec<usize>)>,
    /// The board less its cutouts, and every edge of it: the outline's and the openings'.
    shape: Tess,
    edges: Vec<Vec<Point>>,
    shown: Vec<bool>,
    /// Where names on tracks and pads can go, by primitive.
    free: std::cell::RefCell<std::collections::HashMap<usize, track_names::Covers>>,
}

/// Board-space bounds of a primitive, with its tessellation when it has one.
fn bounds(k: &pcb::Kind, t: Option<&Tess>) -> coppercraft_model::geom::Rect {
    use coppercraft_model::geom::Rect;
    let at = |q: Point, d: Coord| Rect::new(q, q).inflate(d);
    let of = |pts: &[Point]| pts.iter().copied().collect::<Rect>();
    match k {
        pcb::Kind::Track { a, b, width, .. } => Rect::new(*a, *b).inflate(width / 2 + 1),
        pcb::Kind::Arc { width, .. } => of(t.map_or(&[][..], |t| &t.pts)).inflate(width / 2 + 1),
        pcb::Kind::Via(v) => at(v.at, v.diameter / 2 + 1),
        pcb::Kind::Pad(p) => at(p.at, (p.size.x as f64).hypot(p.size.y as f64) as Coord / 2 + 1),
        pcb::Kind::Fill { a, b, angle, .. } => of(&shape::fill_ring(*a, *b, *angle)),
        pcb::Kind::Region { polygon, .. } => of(&polygon.outline),
        pcb::Kind::Text(text) => t.map_or_else(|| text_box(text), |tess| {
            let r = of(&tess.pts);
            let r = if r.is_empty() { Rect::new(text.at, text.at) } else { r };
            r.inflate(text.stroke / 2 + 1)
        }),
        pcb::Kind::Pour(p) => of(&p.outline).union(t.map_or(Rect::EMPTY, |t| of(&t.pts))),
        pcb::Kind::Dimension(d) => d.bbox(),
    }
}

impl BoardCache {
    /// Rebuild for `b` unless this already [`fits`](Self::fits); says whether it rebuilt.
    pub fn update(&mut self, key: u64, b: &pcb::Board) -> bool {
        if self.fits(key, b) {
            return false;
        }
        *self = Self::build(key, b);
        true
    }

    /// Whether this draws `b`: it was built with `key` (anything that changes when the board
    /// does, such as the session's edit count), or from a board equal to `b`, as after an edit to
    /// another document, and then it goes by the new key.
    pub fn fits(&mut self, key: u64, b: &pcb::Board) -> bool {
        if self.key != Some(key) && self.source.as_ref().is_some_and(|(from, special)| *special == show_special() && from == b) {
            self.key = Some(key);
        }
        self.key == Some(key)
    }

    /// The cache of `b`. Cutting its copper into triangles is most of the work and is spread
    /// over the cores; nothing here touches the window, so it can run on any thread.
    pub fn build(key: u64, b: &pcb::Board) -> Self {
        let special = show_special();
        let prims = primitives(b, special);
        let mut cache = Self { key: Some(key), owners: owners(b, prims.len()), prims, source: Some((b.clone(), special)), ..Self::default() };
        cache.fill(b);
        cache
    }

    fn fill(&mut self, b: &pcb::Board) {
        self.tess = par::map(&self.prims, |(_, k, _)| match k {
            pcb::Kind::Arc { arc, .. } => Some(Tess::lines(arc.flatten(2_540))),
            pcb::Kind::Region { polygon, kind, .. } if coppercraft_render::is_copper_region(*kind) => Some(Tess::polygons([polygon]).tiled()),
            // A cutout or keepout keeps its hatch lines here, as pairs of points.
            pcb::Kind::Region { polygon, .. } => Some(Tess::lines(coppercraft_render::hatch(polygon))),
            pcb::Kind::Pour(p) => Some(Tess::polygons(&p.fill).tiled()),
            pcb::Kind::Text(t) if t.font.is_stroke() => Some(Tess::lines(coppercraft_gerber::font::board_text(t).into_iter().flat_map(|(a, b)| [a, b]).collect())),
            pcb::Kind::Text(t) => Some(Tess::polygons(&coppercraft_gerber::font::board_outline(t))),
            _ => None,
        });
        let entries: Vec<Entry> = self
            .prims
            .iter()
            .zip(&self.tess)
            .enumerate()
            .filter_map(|(i, ((_, k, _), t))| {
                let r = bounds(k, t.as_ref());
                (!r.is_empty()).then(|| Entry::new(rstar::primitives::Rectangle::from_corners([r.min.x, r.min.y], [r.max.x, r.max.y]), i))
            })
            .collect();
        self.tree = rstar::RTree::bulk_load(entries);
        // Per layer, pours first and pads and vias last. Pad copper can then also cover
        // the labels on the ends of incoming tracks.
        self.layers.clear();
        for group in 0..3 {
            for (i, (l, k, _)) in self.prims.iter().enumerate() {
                let part = match k {
                    pcb::Kind::Pour(_) => 0,
                    pcb::Kind::Pad(_) | pcb::Kind::Via(_) => 2,
                    _ => 1,
                };
                if part != group {
                    continue;
                }
                match self.layers.iter_mut().find(|x| x.0 == *l) {
                    Some(x) => x.1.push(i),
                    None => self.layers.push((*l, vec![i])),
                }
            }
        }
        let shape = coppercraft_render::board_shape(b);
        self.shape = Tess::polygons(&shape);
        self.edges = if self.shape.tris.is_empty() { vec![] } else { shape.into_iter().flat_map(|p| [vec![p.outline], p.holes].concat()).collect() };
    }
}

impl BoardCache {
    /// The primitives whose bounds meet `view` (board space), in board order; also marks them
    /// in `shown` for the per-layer passes.
    fn cull(&mut self, view: coppercraft_model::geom::Rect) -> Vec<usize> {
        let env = rstar::AABB::from_corners([view.min.x, view.min.y], [view.max.x, view.max.y]);
        self.shown.clear();
        self.shown.resize(self.prims.len(), false);
        let mut out: Vec<usize> = self.tree.locate_in_envelope_intersecting(&env).map(|e| e.data).collect();
        out.sort_unstable();
        for &i in &out {
            self.shown[i] = true;
        }
        out
    }
}

fn bottom_side(l: pcb::Layer) -> bool {
    matches!(l, pcb::Layer::BottomOverlay | pcb::Layer::BottomPaste | pcb::Layer::BottomSolder | pcb::Layer::BOTTOM_COURTYARD)
}

/// The outer side whose copper `l` is, among `layers`: true for the bottom.
fn outer_copper(l: pcb::Layer, layers: &[pcb::Layer]) -> Option<bool> {
    let last = layers.iter().filter_map(|l| if let pcb::Layer::Copper(n) = l { Some(*n) } else { None }).max();
    if let pcb::Layer::Copper(n) = l { if n == 0 { Some(false) } else { (Some(n) == last).then_some(true) } } else { None }
}

/// Paint order: bottom side, then the copper and internal planes as the stack has them (`order` lists
/// those top to bottom), then masks, silk and the rest. The active layer goes over all of
/// them, with only pads and vias over it, and from top or bottom copper the silk of that side:
/// copper is drawn see-through, so silk under it would turn orange and be hard to read.
fn paint_order(mut order: Vec<pcb::Layer>, active: pcb::Layer) -> Vec<pcb::Layer> {
    let silk = outer_copper(active, &order).map(|bottom| if bottom { pcb::Layer::BottomOverlay } else { pcb::Layer::TopOverlay });
    let copper: Vec<_> = order.iter().copied().filter(|l| matches!(l, pcb::Layer::Copper(_) | pcb::Layer::Plane(_))).collect();
    order.sort_by_key(|l| match l {
        pcb::Layer::MultiLayer => 31,
        _ if *l == active => 30,
        _ if Some(*l) == silk => 32,
        _ if bottom_side(*l) => i32::MIN,
        pcb::Layer::Copper(_) | pcb::Layer::Plane(_) => -(copper.iter().position(|c| c == l).unwrap_or(0) as i32),
        pcb::Layer::TopSolder | pcb::Layer::TopPaste => 21,
        pcb::Layer::TopOverlay => 22,
        _ => 23,
    });
    order
}

/// Whose a drawn thing is: a free object's id and 0, or a component's id and its footprint item's.
pub type Owner = (u64, u64);

/// What stands out on a board, as Altium shows a highlighted net: a net, or some objects, are
/// drawn as they are and the `rest` this bright. A component's id with 0 stands for all of it.
#[derive(Clone, Copy)]
pub struct Lit<'a> {
    pub net: Option<pcb::NetId>,
    pub ids: Option<&'a std::collections::HashSet<Owner>>,
    pub rest: f32,
}

/// The grey a dimmed layer fades into: about what the pours of the other layers add up to, so dimmed
/// tracks read as faded and not as dark holes in them.
const DIM_GROUND: u8 = 0x48;

/// How bright the rest is while it is only dimmed.
pub const DIMMED: f32 = 0.22;

impl From<Option<pcb::NetId>> for Lit<'_> {
    fn from(net: Option<pcb::NetId>) -> Self {
        Lit { net, ids: None, rest: DIMMED }
    }
}

impl Lit<'_> {
    /// How bright an object on `net` is drawn.
    fn fade(&self, owner: Owner, net: Option<pcb::NetId>) -> f32 {
        let on = self.net.is_none() && self.ids.is_none()
            || self.net.is_some() && net == self.net
            || self.ids.is_some_and(|ids| ids.contains(&owner) || ids.contains(&(owner.0, 0)));
        if on { 1.0 } else { self.rest }
    }
}

/// Draw the board, bottom layers first and the active layer on top, with what is `lit` as it is
/// and everything else dimmed.
pub fn board<'a>(p: &egui::Painter, xf: &Xf, b: &pcb::Board, layers: &[LayerLook], active: pcb::Layer, lit: impl Into<Lit<'a>>) {
    let mut cache = BoardCache::default();
    cache.update(0, b);
    board_cached(p, xf, &mut cache, b, layers, active, lit);
}

/// [`board`] from a cache built from `b`: only primitives inside the painter's clip rectangle
/// are drawn.
pub fn board_cached<'a>(p: &egui::Painter, xf: &Xf, cache: &mut BoardCache, b: &pcb::Board, layers: &[LayerLook], active: pcb::Layer, lit: impl Into<Lit<'a>>) {
    let lit = lit.into();
    cache.side = PadSide::of(b, Some(active));
    if !cache.edges.is_empty() {
        // The board shape, dark against the darker workspace, as Altium draws it. Its cutouts
        // are open: the workspace shows through them.
        p.add(cache.shape.mesh(xf, rgb(0x000000)));
        p.extend(cache.edges.iter().map(|e| closed_line(e.iter().map(|q| xf.p(*q)), Stroke::new(1.0, rgb(0x5A5A5A)))));
    }
    let clip = p.clip_rect();
    let mut sink = Sink::new(p);
    let on_screen = cache.cull([xf.world(clip.left_top()), xf.world(clip.right_bottom())].into_iter().collect());
    let visible = |l: pcb::Layer| layers.iter().find(|x| x.layer == l).is_none_or(|x| x.visible);
    let color = |l: pcb::Layer| layers.iter().find(|x| x.layer == l).map(|x| x.color).unwrap_or(rgb(0xC0C0C0));
    let order = paint_order(layers.iter().map(|l| l.layer).collect(), active);
    let bottom = bottom_side;
    let from_below = bottom(active) || outer_copper(active, &order) == Some(true);
    let show_holes = visible(pcb::Layer::MultiLayer);
    let bright = |i: usize| (i, lit.fade(cache.owners[i], cache.prims[i].2));
    let dim = |l: pcb::Layer| layers.iter().find(|x| x.layer == l).map_or(1.0, |x| x.dim);
    let label_alpha = |l| if l == pcb::Layer::MultiLayer { 1.0 } else { dim(l) * f32::from(color(l).a()) / 255.0 };
    for (n, &l) in order.iter().enumerate() {
        if !visible(l) {
            continue;
        }
        // Bottom overlay, paste, mask and courtyards read dimmed through the board while working from the
        // top, as in Altium, so the far side's silk does not mix with top copper into a red ghost.
        let far = bottom(l) && !from_below;
        let (sheer, solid) = LayerLook::dimmed(color(l), dim(l) * if far { 0.35 } else { 1.0 }, if far { 0 } else { DIM_GROUND });
        // Masks and paste lie over the copper of their side, which has to show through them.
        let over = matches!(l, pcb::Layer::TopSolder | pcb::Layer::BottomSolder | pcb::Layer::TopPaste | pcb::Layer::BottomPaste);
        let Some((_, indices)) = cache.layers.iter().find(|x| x.0 == l) else { continue };
        let pads_start = indices.partition_point(|&i| !matches!(cache.prims[i].1, pcb::Kind::Pad(_) | pcb::Kind::Via(_)));
        let (traces, pads) = indices.split_at(pads_start);
        let later: Vec<pcb::Layer> = order[n + 1..].iter().copied().filter(|l| visible(*l)).collect();
        for group in [traces, pads] {
            let shown = || group.iter().copied().filter(|&i| cache.shown[i]);
            for i in shown() {
                let (_, k, net) = &cache.prims[i];
                let a = opacity(k);
                if a > 0.0 {
                    let c = if over || matches!(k, pcb::Kind::Pour(_)) { sheer } else { solid };
                    prim(&mut sink, xf, &cache.side.see(k), cache.tess[i].as_ref(), c, lit.fade(cache.owners[i], *net) * a);
                }
            }
            sink.flush(p);
            // Later layers and pads cover text just as they cover traces.
            let labels = shown().filter(|&i| !show_holes || drill(&cache.prims[i].1).is_none()).map(bright);
            net_labels(p, xf, b, cache, labels, &later, &label_alpha);
        }
    }
    // 3D bodies as Altium draws them in 2D: each body's outline on its mechanical layer.
    if SHOW_BODIES.load(std::sync::atomic::Ordering::Relaxed) {
        let flip = b.flip();
        for c in &b.components {
            let pl = c.placement.xf();
            for body in c.footprint.bodies.iter().filter(|x| x.outline.len() > 2) {
                let l = if pl.mirror { body.layer.other_side(flip) } else { body.layer };
                if visible(l) {
                    p.add(closed_line(body.outline.iter().map(|q| xf.p(pl.apply(*q))), Stroke::new(1.0, color(l))));
                }
            }
        }
    }
    // Holes show through all display layers. The labels for drilled objects sit over their
    // holes, while the other labels stay attached to their own copper layers.
    if show_holes {
        let drilled = || on_screen.iter().copied().filter(|&i| {
            let (layer, kind, _) = &cache.prims[i];
            drill(kind).is_some() && visible(*layer) && opacity(kind) > 0.0
        });
        for i in drilled() {
            if let Some((at, diameter)) = drill(&cache.prims[i].1) {
                sink.circle_filled(xf.p(at), xf.len(diameter / 2), rgb(0x404040));
            }
        }
        sink.flush(p);
        net_labels(p, xf, b, cache, drilled().map(bright), &[], &label_alpha);
    }
}

fn drill(kind: &pcb::Kind) -> Option<(Point, Coord)> {
    match kind {
        pcb::Kind::Via(v) => Some((v.at, v.hole)),
        pcb::Kind::Pad(pad) => pad.hole.as_ref().map(|h| (pad.at, h.diameter)),
        _ => None,
    }
}

/// The tallest pad number or net name inside a pad, in nm.
const PAD_TEXT_MAX: f64 = 500_000.0;

/// Net names on copper, Altium style: pad number and net inside pads, the net along tracks and
/// inside vias, each only when it is big enough on screen to read. Each of `prims` (by its place in
/// `cache`) comes with how bright it is; the layers in `over` are drawn over them.
fn net_labels(p: &egui::Painter, xf: &Xf, b: &pcb::Board, cache: &BoardCache, prims: impl Iterator<Item = (usize, f32)>, over: &[pcb::Layer], layer_alpha: &dyn Fn(pcb::Layer) -> f32) {
    let on = |f: &std::sync::atomic::AtomicBool| f.load(std::sync::atomic::Ordering::Relaxed);
    let numbers = on(&SHOW_PAD_NUMBERS);
    let name = |n: Option<pcb::NetId>, k: &pcb::Kind| {
        let flag = match k {
            pcb::Kind::Pad(_) => &SHOW_PAD_NETS,
            pcb::Kind::Via(_) => &SHOW_VIA_NETS,
            _ => &SHOW_TRACK_NETS,
        };
        n.filter(|_| on(flag)).and_then(|n| b.net_name(n))
    };
    // Characters of the proportional font are about 0.6 of their height wide.
    let fit = |s: &str, room: f64| room / (s.chars().count().max(1) as f64 * 0.6);
    let mut written: Vec<track_names::Name> = vec![];
    for (i, bright) in prims {
        let (layer, k, net) = &cache.prims[i];
        let k = &*cache.side.see(k);
        if !matches!(k, pcb::Kind::Pad(_) | pcb::Kind::Via(_) | pcb::Kind::Track { .. }) {
            continue;
        }
        let alpha = layer_alpha(*layer) * opacity(k);
        if alpha == 0.0 {
            continue;
        }
        let col = rgb(0xF0F0F0).gamma_multiply(bright * alpha);
        match k {
            pcb::Kind::Pad(pad) => {
                let (long, short) = (pad.size.x.max(pad.size.y) as f64, pad.size.x.min(pad.size.y) as f64);
                if xf.len(short as Coord) < 12.0 {
                    continue;
                }
                let angle = upright(pad.angle + if pad.size.y > pad.size.x { 90.0 } else { 0.0 });
                let lines: Vec<&str> = [Some(pad.name.as_str()).filter(|s| numbers && !s.is_empty()), name(*net, k)].into_iter().flatten().collect();
                let n = lines.len() as f64;
                // A round pad holds its text in the square inside the circle.
                let room = if matches!(pad.shape, pcb::PadShape::Round) { 0.6 } else { 0.85 };
                // Capped, as Altium does, so a big pad (a mounting hole) gets small text in its
                // middle rather than letters as big as the pad.
                let size = lines.iter().map(|s| fit(s, long * room)).fold((short * room * 0.7 / n.max(1.0)).min(PAD_TEXT_MAX), f64::min);
                let mut middle = Some(pad.at);
                if over.contains(&pcb::Layer::MultiLayer) {
                    let widest = lines.iter().map(|s| s.chars().count()).max().unwrap_or(0) as f64 * 0.6 * size;
                    middle = cache.pad_spot(i, pad.at, angle, (long * room, short * room), (widest, n * size * 1.1));
                }
                let Some(middle) = middle else { continue };
                for (i, s) in lines.iter().enumerate() {
                    let at = Point::polar(middle, (((n - 1.0) / 2.0 - i as f64) * size * 1.1) as Coord, angle + 90.0);
                    text(p, xf, at, s, size as Coord, Align2::CENTER_CENTER, angle, col);
                }
            }
            pcb::Kind::Via(v) if xf.len(v.diameter) >= 16.0 => {
                if let Some(s) = name(*net, k) {
                    let size = fit(s, v.diameter as f64 * 0.7).min(v.diameter as f64 * 0.4);
                    text(p, xf, v.at, s, size as Coord, Align2::CENTER_CENTER, 0.0, col);
                }
            }
            pcb::Kind::Track { a, b: e, width, .. } if xf.len(*width) >= 9.0 => {
                let Some(s) = name(*net, k).filter(|s| !s.is_empty()) else { continue };
                let size = track_names::height(*width);
                let (label, length) = (s.chars().count() as f64 * 0.6 * size, a.distance(*e));
                if length < label * track_names::ROOM {
                    continue;
                }
                let angle = upright(((e.y - a.y) as f64).atan2((e.x - a.x) as f64).to_degrees());
                let half = vec2(xf.len(label as Coord), xf.len(size as Coord)) / 2.0;
                let view = track_names::in_view(xf, *a, *e, p.clip_rect());
                let [clear, free] = cache.free_spans(i, over).map(|free| track_names::places(&free, label, view));
                let (places, mut left) = if clear.0.is_empty() { free } else { clear };
                for along in places {
                    let t = along / length;
                    let at = Point { x: a.x + ((e.x - a.x) as f64 * t) as Coord, y: a.y + ((e.y - a.y) as f64 * t) as Coord };
                    let name = track_names::Name { at: xf.p(at), along: egui::Vec2::angled(-(angle as f32).to_radians()), half };
                    if left > 0 && !written.iter().any(|w| w.meets(&name)) {
                        text(p, xf, at, s, size as Coord, Align2::CENTER_CENTER, angle, col);
                        written.push(name);
                        left -= 1;
                    }
                }
            }
            _ => {}
        }
    }
}

/// The box a board text covers, from the same strokes the Gerber plots (`board_text`), grown by
/// half the stroke width. Hit testing and selection use it, so they match what is drawn.
pub fn text_box(t: &pcb::Text) -> coppercraft_model::geom::Rect {
    let r: coppercraft_model::geom::Rect = coppercraft_gerber::font::board_text(t).into_iter().flat_map(|(a, b)| [a, b]).collect();
    if r.is_empty() { coppercraft_model::geom::Rect::new(t.at, t.at) } else { r }.inflate(t.stroke / 2 + 1)
}

/// Text that would read upside down, at an angle in (90, 270], turns 180 about its centre.
pub fn upright(angle: f64) -> f64 {
    let a = angle.rem_euclid(360.0);
    if a > 90.0 && a <= 270.0 { a - 180.0 } else { a }
}

/// Where [`prim`] draws: the shapes of a run of primitives, in order, with the fills that follow
/// one another gathered into one mesh. They go to the painter in groups ([`Sink::flush`]), and
/// egui tessellates each group on its own core, which on a big board is most of a frame.
struct Sink {
    shapes: Vec<Shape>,
    /// The fills since the last shape.
    mesh: egui::Mesh,
    clip: egui::Rect,
}

impl Sink {
    /// Shapes in a group: enough that a group is worth a thread, few enough to spread a view.
    const GROUP: usize = 1024;

    fn new(p: &egui::Painter) -> Self {
        Self { shapes: vec![], mesh: Default::default(), clip: p.clip_rect() }
    }

    fn clip_rect(&self) -> egui::Rect {
        self.clip
    }

    /// End the mesh being gathered: what comes next is drawn over it.
    fn close(&mut self) {
        if !self.mesh.is_empty() {
            self.shapes.push(Shape::mesh(std::mem::take(&mut self.mesh)));
        }
    }

    fn add(&mut self, s: impl Into<Shape>) {
        self.close();
        self.shapes.push(s.into());
    }

    fn extend(&mut self, s: impl IntoIterator<Item = Shape>) {
        self.close();
        self.shapes.extend(s);
    }

    fn line_segment(&mut self, points: [Pos2; 2], stroke: Stroke) {
        self.add(Shape::LineSegment { points, stroke });
    }

    fn circle_filled(&mut self, centre: Pos2, radius: f32, fill: Color32) {
        self.add(Shape::circle_filled(centre, radius, fill));
    }

    fn rect_filled(&mut self, rect: egui::Rect, radius: f32, fill: Color32) {
        self.add(egui::epaint::RectShape::filled(rect, radius, fill));
    }

    /// A fill: `tess` when the caller kept one, or else what `make` builds. Only the part in view
    /// (and a little around it) is drawn.
    fn mesh(&mut self, xf: &Xf, c: Color32, tess: Option<&Tess>, make: impl FnOnce() -> Tess) {
        let view: coppercraft_model::geom::Rect = [self.clip.left_top(), self.clip.right_bottom()].into_iter().map(|q| xf.world(q)).collect();
        let view = view.inflate((2.0 / xf.zoom * NM_PER_MIL) as Coord + 1);
        let own;
        let tess = match tess {
            Some(t) => t,
            None => {
                own = make();
                &own
            }
        };
        tess.fill(&mut self.mesh, xf, c, pt(0, 0), Some(&view));
    }

    /// Hand what was drawn so far to the painter, under whatever it draws next.
    fn flush(&mut self, p: &egui::Painter) {
        self.close();
        let mut group = vec![];
        let send = |group: &mut Vec<Shape>| {
            if !group.is_empty() {
                p.add(Shape::Vec(std::mem::take(group)));
            }
        };
        for s in self.shapes.drain(..) {
            // A big mesh goes as it is: in a group it would be copied once more.
            if matches!(&s, Shape::Mesh(m) if m.vertices.len() > Self::GROUP) {
                send(&mut group);
                p.add(s);
                continue;
            }
            group.push(s);
            if group.len() == Self::GROUP {
                send(&mut group);
            }
        }
        send(&mut group);
    }
}

fn prim(p: &mut Sink, xf: &Xf, k: &pcb::Kind, tess: Option<&Tess>, c: Color32, fade: f32) {
    let (c, metal) = (c.gamma_multiply(fade), rgb(0xC0C0C0).gamma_multiply(fade));
    match k {
        pcb::Kind::Track { a, b, width, .. } => {
            let w = xf.len(*width).max(1.0);
            p.line_segment([xf.p(*a), xf.p(*b)], Stroke::new(w, c));
            p.circle_filled(xf.p(*a), w / 2.0, c);
            p.circle_filled(xf.p(*b), w / 2.0, c);
        }
        pcb::Kind::Arc { arc, width, .. } => {
            let pts = match tess {
                Some(t) => t.pts.iter().map(|q| xf.p(*q)).collect(),
                None => arc.flatten(2_540).into_iter().map(|q| xf.p(q)).collect(),
            };
            p.add(Shape::line(pts, Stroke::new(xf.len(*width).max(1.0), c)));
        }
        pcb::Kind::Via(v) => {
            p.circle_filled(xf.p(v.at), xf.len(v.diameter / 2), metal);
        }
        pcb::Kind::Pad(pad) => {
            let col = if pad.layer == pcb::Layer::MultiLayer { metal } else { c };
            let (hw, hh) = (xf.len(pad.size.x) / 2.0, xf.len(pad.size.y) / 2.0);
            let centre = xf.p(pad.at);
            match pad.shape {
                pcb::PadShape::Round if pad.size.x == pad.size.y => {
                    p.circle_filled(centre, hw, col);
                }
                pcb::PadShape::Round => {
                    // An oblong: a stroke with round caps.
                    let (along, r) = if hw > hh { (hw - hh, hh) } else { (hh - hw, hw) };
                    let d = if hw > hh { vec2(along, 0.0) } else { vec2(0.0, along) };
                    let d = egui::emath::Rot2::from_angle(-(pad.angle as f32).to_radians()) * d;
                    p.line_segment([centre - d, centre + d], Stroke::new(r * 2.0, col));
                    p.circle_filled(centre - d, r, col);
                    p.circle_filled(centre + d, r, col);
                }
                shape => {
                    let rot = egui::emath::Rot2::from_angle(-(pad.angle as f32).to_radians());
                    let radius = match shape {
                        pcb::PadShape::RoundRect(pct) => hw.min(hh) * pct as f32 / 100.0,
                        _ => 0.0,
                    };
                    if (pad.angle.rem_euclid(90.0)).abs() < 1e-6 {
                        let swap = (pad.angle.rem_euclid(180.0) - 90.0).abs() < 1e-6;
                        let (w, h) = if swap { (hh, hw) } else { (hw, hh) };
                        p.rect_filled(egui::Rect::from_center_size(centre, vec2(w * 2.0, h * 2.0)), radius, col);
                    } else {
                        let pts = [vec2(-hw, -hh), vec2(hw, -hh), vec2(hw, hh), vec2(-hw, hh)].map(|v| centre + rot * v);
                        p.add(Shape::convex_polygon(pts.to_vec(), col, Stroke::NONE));
                    }
                }
            }
        }
        pcb::Kind::Fill { a, b, angle, .. } => {
            let ring = shape::fill_ring(*a, *b, *angle);
            // Square to the sheet it stays a rectangle, which egui draws crisper.
            if angle.rem_euclid(90.0) == 0.0 {
                let r: coppercraft_model::geom::Rect = ring.into_iter().collect();
                p.rect_filled(egui::Rect::from_two_pos(xf.p(r.min), xf.p(r.max)), 0.0, c);
            } else {
                p.add(Shape::convex_polygon(ring.into_iter().map(|q| xf.p(q)).collect(), c, Stroke::NONE));
            }
        }
        pcb::Kind::Region { polygon, kind, .. } if coppercraft_render::is_copper_region(*kind) => {
            p.mesh(xf, c, tess, || Tess::polygons([polygon]));
        }
        // No copper here: the edge and a light hatch, so copper, pads and names under it show.
        pcb::Kind::Region { polygon, .. } => {
            for ring in std::iter::once(&polygon.outline).chain(&polygon.holes) {
                p.add(closed_line(ring.iter().map(|q| xf.p(*q)), Stroke::new(1.0, c)));
            }
            // Zoomed far out the lines would run together into a fill: the edge is enough.
            if xf.len(coppercraft_render::hatch_pitch(polygon)) >= 4.0 {
                let own;
                let pts = match tess {
                    Some(t) => &t.pts,
                    None => {
                        own = coppercraft_render::hatch(polygon);
                        &own
                    }
                };
                let stroke = Stroke::new(1.0, c.gamma_multiply(f32::from(coppercraft_render::HATCH_ALPHA) / 255.0));
                let clip = p.clip_rect();
                p.extend(pts.chunks_exact(2).filter_map(|l| {
                    let (a, b) = (xf.p(l[0]), xf.p(l[1]));
                    clip.intersects(egui::Rect::from_two_pos(a, b)).then(|| Shape::line_segment([a, b], stroke))
                }));
            }
        }
        // TrueType text fills the outlines the Gerber plots as regions.
        pcb::Kind::Text(t) if !t.font.is_stroke() && xf.len(t.height) >= 2.0 => {
            p.mesh(xf, c, tess, || Tess::polygons(&coppercraft_gerber::font::board_outline(t)));
        }
        // The stroke font the Gerber plots, so bottom text shows mirrored and every text sits
        // where the fab will print it.
        pcb::Kind::Text(t) if xf.len(t.height) >= 2.0 => {
            // Round ends, as the plotter's round aperture draws them: butt ends leave notches and
            // corner spikes where the strokes of a curve meet.
            let stroke = Stroke::new(xf.len(t.stroke).max(1.0), c);
            let mut last = None;
            let mut draw = |a, b| {
                let (a, b) = (xf.p(a), xf.p(b));
                p.line_segment([a, b], stroke);
                for q in [a, b].into_iter().filter(|q| last != Some(*q)) {
                    p.circle_filled(q, stroke.width / 2.0, c);
                }
                last = Some(b);
            };
            if let Some(tess) = tess {
                for pair in tess.pts.chunks_exact(2) {
                    draw(pair[0], pair[1]);
                }
            } else {
                for (a, b) in coppercraft_gerber::font::board_text(t) {
                    draw(a, b);
                }
            }
        }
        pcb::Kind::Text(_) => {}
        pcb::Kind::Pour(pour) => {
            // The poured copper, with its clearance cutouts, a little darker than tracks so the
            // tracks and pads on top still read. Darkening the RGB keeps the layer's opacity.
            // Then draw the original outline, dashed.
            let [r, g, b, _] = c.gamma_multiply(0.75).to_array();
            let fill = Color32::from_rgba_premultiplied(r, g, b, c.a());
            p.mesh(xf, fill, tess, || Tess::polygons(&pour.fill));
            let mut pts: Vec<Pos2> = pour.outline.iter().map(|q| xf.p(*q)).collect();
            if let Some(&first) = pts.first() {
                pts.push(first);
                p.extend(Shape::dashed_line(&pts, Stroke::new(1.0, c), 6.0, 4.0));
            }
        }
        // Faded already: draw its lines, arrows and text at full strength of that colour.
        pcb::Kind::Dimension(d) => d.shapes().iter().for_each(|s| prim(p, xf, s, None, c, 1.0)),
    }
}

// ---- picking, for the select tool and the snaps of the placing tools

/// Distance from `q` to the segment a-b, in nm.
pub fn seg_dist(q: Point, a: Point, b: Point) -> f64 {
    let (ab, aq) = (b - a, q - a);
    let len2 = ab.dot(ab) as f64;
    if len2 == 0.0 {
        return q.distance(a);
    }
    let t = (aq.dot(ab) as f64 / len2).clamp(0.0, 1.0);
    let foot = Point { x: a.x + (ab.x as f64 * t) as Coord, y: a.y + (ab.y as f64 * t) as Coord };
    q.distance(foot)
}

/// A component's body, pins and their wire ends, as drawn. Its origin counts only when it draws nothing.
pub fn component_box(c: &sch::Component) -> coppercraft_model::geom::Rect {
    let mut r = coppercraft_model::geom::Rect::EMPTY;
    for pin in c.symbol.pins.iter().filter(|pin| !pin.hidden && (pin.part == 0 || pin.part == c.part)) {
        r.add(c.placement.apply(pin.at));
        r.add(c.placement.apply(pin.hot()));
    }
    for sh in &c.symbol.shapes {
        let own = sh.bbox();
        r.add(c.placement.apply(own.min));
        r.add(c.placement.apply(own.max));
    }
    if r.is_empty() { coppercraft_model::geom::Rect::new(c.placement.at, c.placement.at) } else { r }
}

/// The box a selected sheet item is outlined with.
pub fn sheet_item_box(item: &sch::Item) -> coppercraft_model::geom::Rect {
    let at = |q: Point, d: Coord| coppercraft_model::geom::Rect::new(q, q).inflate(d);
    match &item.kind {
        sch::Kind::Component(c) => component_box(c),
        sch::Kind::Wire { points, .. } | sch::Kind::Bus { points, .. } | sch::Kind::SignalHarness { points, .. } => points.iter().copied().collect(),
        sch::Kind::HarnessConnector(c) => coppercraft_model::geom::Rect::new(c.at, c.at + coppercraft_model::geom::pt(c.size.x, -c.size.y)),
        sch::Kind::NetLabel(l) => words::net_label_box(l),
        sch::Kind::PowerPort(p) => words::power_port_box(p),
        sch::Kind::Junction { at: q } => at(*q, JUNCTION_R),
        sch::Kind::NoErc { at: q, .. } => at(*q, NO_ERC_R),
        sch::Kind::BusEntry { a, b } => coppercraft_model::geom::Rect::new(*a, *b),
        sch::Kind::Port(p) => coppercraft_model::geom::Rect::new(p.at - coppercraft_model::geom::pt(0, p.height / 2), p.at + coppercraft_model::geom::pt(p.width, p.height / 2)),
        sch::Kind::SheetSymbol(s) => coppercraft_model::geom::Rect::new(s.at, s.at + coppercraft_model::geom::pt(s.size.x, -s.size.y)),
        sch::Kind::Text(t) => label_box(&t.font, &t.place()),
        sch::Kind::Shape(s) => s.bbox(),
        sch::Kind::TextFrame(f) => {
            let (lo, hi) = f.shown_box();
            coppercraft_model::geom::Rect::new(lo, hi)
        },
        sch::Kind::Image(sch::Image { a, b, .. }) | sch::Kind::CompileMask { a, b } => coppercraft_model::geom::Rect::new(*a, *b),
        sch::Kind::Blanket(b) => b.bbox(),
        sch::Kind::ParameterSet(p) => {
            let tip = Point::polar(p.at, 2_540_000, p.angle + 90.0);
            coppercraft_model::geom::Rect::new(p.at, tip).inflate(1_016_000)
        }
    }
}

use coppercraft_model::outline as shape;
use coppercraft_model::geom::pt;

/// The colour of what is selected.
/// What the active variant changes.
pub const VARIANT: Color32 = Color32::from_rgb(0xF0, 0xA0, 0x20);
pub const SELECTED: Color32 = Color32::from_rgb(0x00, 0xB4, 0xFF);

/// The outline `line` of each of `sels`, objects of board `index` or ones inside a part of it:
/// around its shape, filled as strong as `fill`, else around its box. The board is gone through once
/// however many there are.
pub fn board_selected<'a>(p: &egui::Painter, xf: &Xf, index: usize, project: &coppercraft_model::Project, sels: impl IntoIterator<Item = &'a Sel>, line: Stroke, fill: u8) {
    let Some(b) = project.boards.get(index) else { return };
    let sels: Vec<&Sel> = sels.into_iter().filter(|s| matches!(s, Sel::Board { board, .. } | Sel::Part { board, .. } if *board == index)).collect();
    if sels.is_empty() {
        return;
    }
    let ids: std::collections::HashSet<u64> = sels.iter().filter_map(|s| if let Sel::Board { id, .. } | Sel::Part { id, .. } = s { Some(*id) } else { None }).collect();
    let items: std::collections::HashMap<u64, &pcb::Item> = b.items.iter().filter(|i| ids.contains(&i.id.0)).map(|i| (i.id.0, &**i)).collect();
    let parts: std::collections::HashMap<u64, &pcb::Component> = b.components.iter().filter(|c| ids.contains(&c.id.0)).map(|c| (c.id.0, &**c)).collect();
    let min_r = (2.0 / xf.zoom * NM_PER_MIL) as Coord;
    for sel in sels {
        let (rings, bounds) = match *sel {
            Sel::Board { id, .. } => match (parts.get(&id), items.get(&id)) {
                (Some(c), _) => (Some(shape::component_rings(c, min_r)).filter(|r| !r.is_empty()), Some(footprint_box(c))),
                (None, Some(i)) => {
                    let words = coppercraft_model::panel::own_words(project, index, i);
                    let kind = words.as_ref().unwrap_or(&i.kind);
                    let rings = kind_outline(kind, min_r);
                    let bounds = rings.is_none().then(|| kind_box(kind));
                    (rings, bounds)
                }
                (None, None) => (b.arrays.iter().find(|a| a.id.0 == id).map(|a| coppercraft_model::panel::outlines(project, a)), None),
            },
            Sel::Part { id, item, .. } => {
                let Some(rings) = parts.get(&id).and_then(|c| part_item_of(b, c, item)).and_then(|k| kind_outline(&k, min_r)) else { continue };
                (Some(rings), None)
            }
            _ => continue,
        };
        selected_outline(p, xf, rings, bounds, line, fill);
    }
}

/// One selected object: along its `rings`, else round its box.
fn selected_outline(p: &egui::Painter, xf: &Xf, rings: Option<Vec<Vec<Point>>>, bounds: Option<coppercraft_model::geom::Rect>, line: Stroke, fill: u8) {
    if let Some(rings) = rings {
        for r in rings {
            let pts: Vec<Pos2> = r.iter().map(|q| xf.p(*q)).collect();
            let n = pts.len();
            let turns = (0..n).map(|i| {
                let (a, b) = (pts[(i + 1) % n] - pts[i], pts[(i + 2) % n] - pts[(i + 1) % n]);
                a.x * b.y - a.y * b.x
            });
            let (left, right) = turns.fold((false, false), |(l, r), c| (l || c < -1e-3, r || c > 1e-3));
            if !(left && right) {
                p.add(egui::Shape::convex_polygon(pts.clone(), Color32::from_rgba_unmultiplied(0x00, 0xB4, 0xFF, fill), Stroke::NONE));
            }
            p.add(closed_line(pts, line));
        }
    } else if let Some(r) = bounds.filter(|r| !r.is_empty()) {
        let r = r.inflate((3.0 / xf.zoom * NM_PER_MIL) as Coord);
        p.rect_stroke(egui::Rect::from_two_pos(xf.p(r.min), xf.p(r.max)), 2.0, line, egui::StrokeKind::Outside);
    }
}

/// The rings a selected primitive `k`, as placed on the board, is outlined with: its own shape, in
/// nm; text is its turned box. `min_r` is the least half-width to draw, so thin tracks stay visible.
pub fn kind_outline(k: &pcb::Kind, min_r: Coord) -> Option<Vec<Vec<Point>>> {
    match k {
        pcb::Kind::Text(t) => Some(vec![text_ring(t)]),
        k => shape::item_rings(k, min_r),
    }
}

/// Part `id` and one primitive of its footprint, as it lies on the board with its words filled in.
pub fn part_item(b: &pcb::Board, id: u64, item: u64) -> Option<(&pcb::Component, pcb::Kind)> {
    let c = b.components.iter().find(|c| c.id.0 == id)?;
    Some((c, part_item_of(b, c, item)?))
}

/// One primitive of the part `c`, as [`part_item`] gives it.
pub fn part_item_of(b: &pcb::Board, c: &pcb::Component, item: u64) -> Option<pcb::Kind> {
    let i = c.footprint.items.iter().find(|i| i.id.0 == item)?;
    let mut k = placed_kind(c, &i.kind, b.flip(), true);
    if let pcb::Kind::Pad(p) = &mut k {
        p.net = p.net.or(i.net);
    }
    Some(k)
}

/// A text's box turned with it, not the axis-aligned box of the turned glyphs.
pub fn text_ring(t: &pcb::Text) -> Vec<Point> {
    let flat = pcb::Text { angle: 0.0, mirror: false, ..t.clone() };
    let r = text_box(&flat);
    let (lo, hi) = (r.min, r.max);
    [lo, pt(hi.x, lo.y), hi, pt(lo.x, hi.y)]
        .iter()
        .map(|q| {
            let d = *q - t.at;
            t.at + pt(if t.mirror { -d.x } else { d.x }, d.y).rotated(t.angle)
        })
        .collect()
}

/// A boxed marker identifies a waiver scoped to one electrical rule.
pub fn no_erc(p: &egui::Painter, c: Pos2, r: f32, specific: bool, width: f32) {
    let stroke = Stroke::new(width, Color32::RED);
    p.line_segment([c - vec2(r, r), c + vec2(r, r)], stroke);
    p.line_segment([c - vec2(r, -r), c + vec2(r, -r)], stroke);
    if specific {
        p.rect_stroke(egui::Rect::from_center_size(c, vec2(2.0 * r, 2.0 * r)), 0.0, stroke, egui::StrokeKind::Middle);
    }
}

/// Shared canvas rendering for a placed entry and its placement ghost.
pub fn sheet_entry(p: &egui::Painter, xf: &Xf, symbol: &sch::SheetSymbol, entry: &sch::SheetEntry, highlighted: bool) {
    let h = entry.font.height();
    let layout = sch::entry_look(symbol, entry, h);
    let ink = if highlighted { solidcraft_theme::Tokens::get().accent } else { rgb(ENTRY_LINE) };
    p.add(Shape::convex_polygon(layout.outline().iter().map(|q| xf.p(*q)).collect(),
        fill_rgb(ENTRY_FILL), Stroke::new(if highlighted { 2.0 } else { 1.0 + glow_px() }, ink)));
    name_in(p, xf, &entry.font.face, sch::LabelPlace { text: entry.name.clone(), at: layout.text_at, anchor: layout.anchor, size: h, angle: layout.angle, flipped: false }, ink);
}

pub fn sheet_entry_ref(sheet: &sch::Sheet, id: u64, index: usize) -> Option<(&sch::SheetSymbol, &sch::SheetEntry)> {
    let item = sheet.items.iter().find(|item| item.id.0 == id)?;
    let sch::Kind::SheetSymbol(symbol) = &item.kind else { return None };
    Some((symbol, symbol.entries.get(index)?))
}

pub fn pick_sheet_entry(sheet: &sch::Sheet, q: Point, tol: Coord) -> Option<(u64, usize)> {
    use coppercraft_model::geom::{Rect, distance_to_segment};
    let tol = tol.min(coppercraft_model::geom::mil(25.0));
    let mut best = None;
    for item in sheet.items.iter().rev() {
        let sch::Kind::SheetSymbol(symbol) = &item.kind else { continue };
        for (index, entry) in symbol.entries.iter().enumerate().rev() {
            let size = entry.font.height();
            let layout = sch::entry_look(symbol, entry, size);
            let body: Rect = layout.outline().iter().copied().collect();
            let label = label_box(&entry.font.face, &sch::LabelPlace {
                text: sch::parse_overbar(&entry.name).0, at: layout.text_at, anchor: layout.anchor, size, angle: layout.angle, flipped: false,
            });
            if !body.inflate(tol).contains(q) && !label.inflate(tol).contains(q) {
                continue;
            }
            let distance = distance_to_segment(q, body.centre(), label.centre());
            if best.is_none_or(|(last, _, _)| distance < last) {
                best = Some((distance, item.id.0, index));
            }
        }
    }
    best.map(|(_, id, index)| (id, index))
}

/// The topmost sheet item at `q`, within `tol` nm: small things before wires before parts.
pub fn pick_sheet(sheet: &sch::Sheet, q: Point, tol: Coord) -> Option<u64> {
    pick_sheet_where(sheet, q, tol, &|_| true)
}

/// [`pick_sheet`] among the items `allow` lets through (the Selection Filter), without copying the sheet.
pub fn pick_sheet_where(sheet: &sch::Sheet, q: Point, tol: Coord, allow: &dyn Fn(&sch::Item) -> bool) -> Option<u64> {
    let rank = |k: &sch::Kind| match k {
        sch::Kind::Junction { .. } | sch::Kind::NoErc { .. } | sch::Kind::NetLabel(_) | sch::Kind::PowerPort(_) => 0,
        sch::Kind::Wire { .. } | sch::Kind::Bus { .. } | sch::Kind::BusEntry { .. } | sch::Kind::SignalHarness { .. } => 1,
        _ => 2,
    };
    let hit = |i: &sch::Item| match &i.kind {
        sch::Kind::Wire { points, .. } | sch::Kind::Bus { points, .. } | sch::Kind::SignalHarness { points, .. } => points.windows(2).any(|w| seg_dist(q, w[0], w[1]) <= tol as f64),
        // Lines are picked on the line; closed shapes and masks on their edge, or inside when filled.
        sch::Kind::Shape(sch::Shape::Line { a, b, .. }) => seg_dist(q, *a, *b) <= tol as f64,
        sch::Kind::Shape(sch::Shape::Polyline { points, .. } | sch::Shape::Bezier { points, .. }) => points.windows(2).any(|w| seg_dist(q, w[0], w[1]) <= tol as f64),
        sch::Kind::Shape(sch::Shape::Polygon { filled: false, .. } | sch::Shape::Rect { filled: false, .. } | sch::Shape::RoundRect { filled: false, .. } | sch::Shape::Ellipse { filled: false, .. } | sch::Shape::Arc { .. }) | sch::Kind::CompileMask { .. } => {
            let r = sheet_item_box(i);
            r.inflate(tol).contains(q) && !r.inflate(-tol).contains(q)
        }
        _ => sheet_item_box(i).inflate(tol).contains(q),
    };
    sheet.items.iter().rev().filter(|i| sch_shown(&i.kind) && allow(i) && hit(i)).min_by_key(|i| rank(&i.kind)).map(|i| i.id.0)
}

/// Where a wire's end meets a pin's or another wire's.
fn wire_joints(sheet: &sch::Sheet) -> std::collections::HashSet<Point> {
    let (mut joints, mut ends) = (std::collections::HashSet::new(), std::collections::HashSet::new());
    for i in &sheet.items {
        match &i.kind {
            sch::Kind::Component(c) => joints.extend(c.symbol.pins.iter().filter(|pin| !pin.hidden && (pin.part == 0 || pin.part == c.part)).map(|pin| c.placement.apply(pin.hot()))),
            sch::Kind::Wire { points, .. } => joints.extend([points.first(), points.last()].into_iter().flatten().filter(|q| !ends.insert(**q))),
            _ => {}
        }
    }
    joints
}

/// Every pad on a board, of the items and parts `of` lets through and on a layer `on` does: centre,
/// half its larger side, and net.
pub fn pads(b: &pcb::Board, of: &dyn Fn(Id) -> bool, on: &dyn Fn(pcb::Layer) -> bool) -> Vec<(Point, Coord, Option<pcb::NetId>)> {
    pads_near(b, of, on, None)
}

/// [`pads`], or only those with their centre within a distance of a point, or within their own
/// half size of it. The rest are passed over without being placed.
pub fn pads_near(b: &pcb::Board, of: &dyn Fn(Id) -> bool, on: &dyn Fn(pcb::Layer) -> bool, near: Option<(Point, Coord)>) -> Vec<(Point, Coord, Option<pcb::NetId>)> {
    let half = |pad: &pcb::Pad| pad.size.x.max(pad.size.y) / 2;
    // `slack` is for the rounding of a point brought into a part's own frame.
    let close = move |at: Point, q: Option<Point>, half: Coord, slack: Coord| near.zip(q).is_none_or(|((_, d), q)| q.distance(at) <= (half.max(d) + slack) as f64);
    let flip = b.flip();
    let q = near.map(|n| n.0);
    let free = b.items.iter().filter_map(|i| match &i.kind {
        pcb::Kind::Pad(pad) if close(pad.at, q, half(pad), 0) && of(i.id) && on(pad.layer) => Some((pad.at, half(pad), i.net)),
        _ => None,
    });
    let placed = b.components.iter().filter(|c| of(c.id)).flat_map(|c| {
        let xf = c.placement.xf();
        let q = q.map(|q| xf.unapply(q));
        let side = move |l: pcb::Layer| if xf.mirror { l.other_side(flip) } else { l };
        c.footprint.items.iter().filter_map(move |i| match &i.kind {
            pcb::Kind::Pad(pad) if close(pad.at, q, half(pad), 10) && on(side(pad.layer)) => Some((xf.apply(pad.at), half(pad), pad.net.or(i.net))),
            _ => None,
        })
    });
    free.chain(placed).collect()
}

/// Every place a track may start or end on copper: pads, vias and track ends, each with the
/// distance from its centre that still counts as on it, and its net. Only of what `of` lets
/// through, on the layers `on` does.
pub fn anchors(b: &pcb::Board, of: &dyn Fn(Id) -> bool, on: &dyn Fn(pcb::Layer) -> bool) -> Vec<(Point, Coord, Option<pcb::NetId>)> {
    let mut out = pads(b, of, on);
    for i in b.items.iter().filter(|i| of(i.id) && on(layer_of(&i.kind))) {
        match &i.kind {
            pcb::Kind::Via(v) => out.push((v.at, v.diameter / 2, i.net)),
            pcb::Kind::Track { a, b, width, .. } => out.extend([(*a, width / 2, i.net), (*b, width / 2, i.net)]),
            _ => {}
        }
    }
    out
}

/// A part's designator or comment text under `q` on a sheet, as `D:U1` or `C:U1`, for dragging it on its own.
pub fn sch_label_at(sheet: &sch::Sheet, q: Point, tol: Coord) -> Option<String> {
    let hit = |font: &pcb::TextFont, l: &sch::LabelPlace| !l.text.is_empty() && label_box(font, l).inflate(tol).contains(q);
    let room = sch::LabelRoom::new(sheet);
    sheet.items.iter().rev().find_map(|i| {
        let sch::Kind::Component(c) = &i.kind else { return None };
        let (d, v) = room.labels(c);
        let name = label_owner(c);
        if hit(&part_text::get(c, part_text::DESIGNATOR_TEXT).font, &d) {
            Some(format!("D:{name}"))
        } else if let Some(v) = v.filter(|v| hit(&part_text::get(c, part_text::COMMENT_TEXT).font, v)) {
            Some(format!("C:{name}")).filter(|_| !v.text.is_empty())
        } else {
            // A shown parameter: `P:<item id>|<parameter>`.
            coppercraft_model::params::component_params(c).into_iter().find(|(_, l)| hit(&pcb::TextFont::Stroke, l)).map(|(n, _)| format!("P:{}|{n}", i.id.0))
        }
    })
}

/// The designator and comment texts of the parts of a sheet whose letters' box `take` accepts, named
/// as [`sch_label_at`] does.
pub fn sch_labels_in(sheet: &sch::Sheet, take: impl Fn(coppercraft_model::geom::Rect) -> bool) -> Vec<String> {
    let room = sch::LabelRoom::new(sheet);
    let of = |i: &sch::Item| {
        let sch::Kind::Component(c) = &i.kind else { return vec![] };
        let (d, v) = room.labels(c);
        let both = [("D", part_text::DESIGNATOR_TEXT, Some(d)), ("C", part_text::COMMENT_TEXT, v)];
        both.into_iter().filter(|(_, which, l)| l.as_ref().is_some_and(|l| !l.text.is_empty() && take(label_box(&part_text::get(c, which).font, l)))).map(|(k, ..)| format!("{k}:{}", label_owner(c))).collect()
    };
    sheet.items.iter().flat_map(|i| of(i)).collect()
}

/// What a part's own texts are named by. A unit of a multi-unit part is `U1#2`, so its text moves alone.
pub fn label_owner(c: &sch::Component) -> String {
    if c.part_count > 1 { format!("{}#{}", c.designator, c.part) } else { c.designator.clone() }
}

/// A footprint's pads and lines on the board.
pub fn footprint_box(c: &pcb::Component) -> coppercraft_model::geom::Rect {
    let mut r = coppercraft_model::geom::Rect::new(c.placement.at, c.placement.at);
    for i in &c.footprint.items {
        match &i.kind {
            pcb::Kind::Pad(p) => {
                let half = p.size.x.max(p.size.y) / 2;
                r = r.union(coppercraft_model::geom::Rect::new(c.placement.apply(p.at), c.placement.apply(p.at)).inflate(half));
            }
            pcb::Kind::Track { a, b, .. } => {
                r.add(c.placement.apply(*a));
                r.add(c.placement.apply(*b));
            }
            _ => {}
        }
    }
    r
}

/// The box a selected board item or component is outlined with.
pub fn board_item_box(b: &pcb::Board, id: u64) -> Option<coppercraft_model::geom::Rect> {
    if let Some(c) = b.components.iter().find(|c| c.id.0 == id) {
        return Some(footprint_box(c));
    }
    b.items.iter().find(|i| i.id.0 == id).map(|i| kind_box(&i.kind))
}

/// The box around everything in `ids`, in one pass over the board.
pub fn owners_box(b: &pcb::Board, ids: &std::collections::HashSet<Owner>) -> Option<coppercraft_model::geom::Rect> {
    let flip = b.flip();
    let parts = b.components.iter().flat_map(|c| {
        let whole = ids.contains(&(c.id.0, 0)).then(|| footprint_box(c));
        let some = c.footprint.items.iter().filter(|i| ids.contains(&(c.id.0, i.id.0))).map(move |i| kind_box(&placed_kind(c, &i.kind, flip, false)));
        whole.into_iter().chain(some)
    });
    b.items.iter().filter(|i| ids.contains(&(i.id.0, 0))).map(|i| kind_box(&i.kind)).chain(parts).reduce(|a, b| a.union(b))
}

/// The box round `k`.
pub fn kind_box(k: &pcb::Kind) -> coppercraft_model::geom::Rect {
    match k {
        pcb::Kind::Track { a, b, width, .. } => coppercraft_model::geom::Rect::new(*a, *b).inflate(width / 2),
        pcb::Kind::Arc { arc, width, .. } => arc.bbox().inflate(width / 2),
        pcb::Kind::Via(v) => coppercraft_model::geom::Rect::new(v.at, v.at).inflate(v.diameter / 2),
        pcb::Kind::Pad(p) => coppercraft_model::geom::Rect::new(p.at, p.at).inflate(p.size.x.max(p.size.y) / 2),
        pcb::Kind::Fill { a, b, angle, .. } => shape::fill_ring(*a, *b, *angle).into_iter().collect(),
        pcb::Kind::Text(t) => text_box(t),
        pcb::Kind::Region { polygon, .. } => polygon.bbox(),
        pcb::Kind::Pour(p) => p.outline.iter().copied().collect(),
        pcb::Kind::Dimension(d) => d.bbox(),
    }
}

/// Whether `q` is inside the closed polygon `pts` (even-odd rule).
pub fn inside(pts: &[Point], q: Point) -> bool {
    let mut odd = false;
    for (i, a) in pts.iter().enumerate() {
        let b = pts[(i + 1) % pts.len()];
        if (a.y > q.y) != (b.y > q.y) && (q.x as f64) < a.x as f64 + (q.y - a.y) as f64 * (b.x - a.x) as f64 / (b.y - a.y) as f64 {
            odd = !odd;
        }
    }
    odd
}

/// A pin's number beside its line from `a` (body end) to `b`, as a sheet and the symbol editor show it.
pub fn pin_number(p: &egui::Painter, xf: &Xf, pin: &sch::Pin, a: Point, b: Point, font: &sch::Font) {
    let h = pin.number_height(font);
    let n = look::pin_number(a, b, pin.number.chars().count(), h);
    text_in(p, xf, &font.face, n.at, &pin.number, h, align(n.anchor), n.angle, rgb(PIN));
}

/// A pin's name inside the body with overbars (`~RESET`), as Altium draws it.
fn pin_name(p: &egui::Painter, xf: &Xf, label: Option<sch::PinLabel>, pin: &sch::Pin, font: &sch::Font) {
    let Some(l) = label else { return };
    let size = pin.name_height(font);
    name_in(p, xf, &font.face, sch::LabelPlace { text: pin.name.clone(), at: l.at, anchor: l.anchor, size, angle: l.angle, flipped: false }, rgb(PIN));
}

/// A symbol drawn faintly where it would be placed, for the part tool. `editing` it, pin names show
/// before there is a body to put them in, which on a sheet they do not.
pub fn symbol_ghost(p: &egui::Painter, xf: &Xf, symbol: &sch::Symbol, pl: &coppercraft_model::geom::Placement, editing: bool) {
    let f = |q: Point| pl.apply(q);
    for (i, s) in symbol.shapes.iter().enumerate() {
        if !matches!(s, sch::Shape::Text(_)) {
            shape(p, xf, s, symbol.style(i), &f, pl.rotation, "");
        }
    }
    for pin in symbol.pins.iter().filter(|pin| !pin.hidden && pin.part <= 1) {
        p.line_segment([xf.p(f(pin.at)), xf.p(f(pin.hot()))], xf.stroke(254_000, 1.0, rgb(PIN)));
        let label = if editing { sch::pin_name_label(pin, pl) } else { sch::pin_label(symbol, pin, pl) };
        pin_name(p, xf, label, pin, &sch::Font::default());
    }
}

/// The part being placed on a sheet, drawn as it will land: body, pins, designator and comment.
pub fn component_ghost(p: &egui::Painter, xf: &Xf, c: &sch::Component, pins: &sch::Font) {
    component(p, xf, c, sch::component_labels(c), pins);
}

/// A footprint at `pl`, drawn faintly, for the place tool.
pub fn footprint_ghost(p: &egui::Painter, xf: &Xf, fp: &pcb::Footprint, pl: &coppercraft_model::geom::Placement, designator: &str) {
    footprint_shapes(fp, pl, designator).draw(p, xf, Point::ZERO);
}

/// What [`footprint_ghost`] draws, to keep while the footprint is the same.
pub fn footprint_shapes(fp: &pcb::Footprint, pl: &coppercraft_model::geom::Placement, designator: &str) -> BoardGhost {
    let placement = coppercraft_model::geom::BoardPlacement { at: pl.at, rotation: pl.rotation, mirror: pl.mirror };
    let mut fp = fp.clone();
    coppercraft_parts::label::name_texts(&mut fp, designator, &placement.xf());
    let c = pcb::Component { part: Default::default(), id: coppercraft_model::Id(0), origin: None, designator: String::new(), placement, footprint: fp, params: vec![], unique_id: String::new(), locked: false };
    let b = pcb::Board { components: vec![c].into_iter().map(Into::into).collect(), ..Default::default() };
    BoardGhost::new(&b)
}

/// Copied board objects drawn as they will land, for the paste tool: built once per clipboard.
pub struct BoardGhost {
    prims: Vec<(pcb::Layer, pcb::Kind)>,
    copper: usize,
}

impl BoardGhost {
    pub fn new(b: &pcb::Board) -> Self {
        Self { prims: primitives(b, show_special()).into_iter().map(|(l, k, _)| (l, k)).collect(), copper: b.stack.copper_count().max(2) }
    }

    /// Draw faintly, every object moved by `delta`: the view is shifted rather than the objects.
    pub fn draw(&self, p: &egui::Painter, xf: &Xf, delta: Point) {
        let xf = xf.shifted(delta);
        let mut sink = Sink::new(p);
        for (l, k) in &self.prims {
            prim(&mut sink, &xf, k, None, layer_color(*l, self.copper), 0.6);
        }
        sink.flush(p);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The outline of the part or object `id`.
    fn board_item_outline(b: &pcb::Board, id: u64, min_r: Coord) -> Option<Vec<Vec<Point>>> {
        if let Some(c) = b.components.iter().find(|c| c.id.0 == id) {
            let rings = shape::component_rings(c, min_r);
            return (!rings.is_empty()).then_some(rings);
        }
        kind_outline(&b.items.iter().find(|i| i.id.0 == id)?.kind, min_r)
    }
    use coppercraft_model::geom::pt;

    /// Two windows drawn in turn, as the sheet and the board on two screens: each keeps its text.
    #[test]
    fn text_is_laid_out_once_with_two_windows() {
        let ctx = egui::Context::default();
        let draw = |window: egui::ViewportId, scale: f32| {
            let info = egui::ViewportInfo { native_pixels_per_point: Some(scale), ..Default::default() };
            let input = egui::RawInput { viewport_id: window, viewports: [(window, info)].into_iter().collect(), ..Default::default() };
            let mut kept = None;
            let mut out = ctx.run_ui(input, |ui| kept = Some(laid_out(ui.painter(), "R1", 20.0, Color32::WHITE)));
            out.textures_delta.clear();
            kept.unwrap()
        };
        for scale in [1.0, 2.0] {
            let both = || [draw(egui::ViewportId::ROOT, 1.0), draw(egui::ViewportId::from_hash_of("board"), scale)];
            let _ = both();
            let (before, after) = (both(), both());
            assert!(before.iter().zip(&after).all(|(a, b)| std::sync::Arc::ptr_eq(a, b)), "scale {scale}: laid out again");
        }
    }

    /// What the first click at `q` finds with every layer shown and none active.
    fn picked(b: &pcb::Board, q: Point, tol: Coord) -> Option<(u64, Option<u64>)> {
        let mut cache = BoardPickCache::default();
        cache.update(0, 0, b);
        under(b, q, tol, &Look { cache: &cache, active: None, shown: &|_| true, single: false, on: &|_| true }).first().map(|u| (u.id, u.item))
    }

    fn pick_board(b: &pcb::Board, q: Point, tol: Coord) -> Option<u64> {
        picked(b, q, tol).map(|p| p.0)
    }

    #[test]
    fn a_designator_is_grabbed_where_it_is_drawn() {
        use coppercraft_model::geom::BoardPlacement;
        const H: i64 = 1_000_000;
        let w = coppercraft_model::stroke_font::width_spaced("R12", H, false);
        // Degrees and side of the part, then which way its text runs and which way is up.
        for (rotation, bottom, along, up) in [(0.0, false, (1, 0), (0, 1)), (90.0, false, (0, 1), (-1, 0)), (180.0, false, (-1, 0), (0, -1)), (0.0, true, (1, 0), (0, -1))] {
            let text = pcb::Text { layer: pcb::Layer::TopOverlay, at: pt(0, 0), text: ".Designator".into(), height: H, stroke: H / 10, angle: 0.0, mirror: false, font: Default::default(), text_box: None };
            let item = pcb::Item { id: coppercraft_model::Id(2), origin: None, net: None, kind: pcb::Kind::Text(text) };
            let at = pt(10 * H, 10 * H);
            let part = pcb::Component { part: Default::default(), id: coppercraft_model::Id(1), origin: None, designator: "R12".into(), placement: BoardPlacement { at, rotation, mirror: bottom }, footprint: pcb::Footprint { items: vec![item], ..Default::default() }, params: vec![], unique_id: String::new(), locked: false };
            let b = pcb::Board { components: vec![part.into()], ..Default::default() };
            // `x` hundredths of the width along the text and `y` of the height above its baseline.
            let grab = |x: i64, y: i64| picked(&b, at + pt(along.0, along.1) * (w * x / 100) + pt(up.0, up.1) * (H * y / 100), H / 20) == Some((1, Some(2)));
            let how = (rotation, bottom);
            assert!(grab(10, 20), "{how:?}: the left part");
            assert!(grab(90, 80), "{how:?}: the top right");
            assert!(!grab(-25, 40), "{how:?}: empty board before the text");
            assert!(!grab(50, -40), "{how:?}: below the text");
        }
    }

    /// The shapes one frame of `draw` adds, flattened.
    pub(crate) fn scene(draw: impl Fn(&egui::Painter)) -> Vec<Shape> {
        fn flat(s: Shape, out: &mut Vec<Shape>) {
            match s {
                Shape::Vec(v) => v.into_iter().for_each(|s| flat(s, out)),
                s => out.push(s),
            }
        }
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| draw(&ui.ctx().layer_painter(egui::LayerId::background())));
        out.textures_delta.clear();
        let mut shapes = vec![];
        out.shapes.into_iter().for_each(|cs| flat(cs.shape, &mut shapes));
        shapes
    }

    #[test]
    fn a_hidden_pin_number_is_not_drawn_on_the_canvas() {
        use coppercraft_model::sch::{Component, Pin, PinType, Symbol};
        let xf = Xf { screen: Pos2::new(250.0, 250.0), centre: Pos2::ZERO, zoom: 1.0 };
        let drawn = |hide_number| {
            let pin = Pin { number: "7".into(), name: String::new(), at: pt(0, 0), length: 5_080_000, angle: 0.0, electrical: PinType::Passive, hidden: false, hide_number, hide_name: true, part: 0, number_size: 0, name_size: 0, hidden_net: None, no_connect: false, own_name: None };
            let symbol = Symbol { pins: vec![pin], ..Default::default() };
            let c = Component { designator: "U1".into(), part: 1, part_count: 1, placement: Default::default(), symbol, lib_ref: String::new(), description: String::new(), params: vec![], footprints: vec![], unique_id: String::new(), shown: None, attrs: Default::default() };
            scene(|p| component_ghost(p, &xf, &c, &Default::default())).len()
        };
        assert!(drawn(false) > drawn(true), "the number is one more shape");
    }

    #[test]
    fn truetype_text_reuses_outlines_across_visible_and_clipped_placements() {
        let xf = Xf { screen: Pos2::new(250.0, 250.0), centre: Pos2::ZERO, zoom: 1.0 };
        let font = pcb::TextFont::TrueType { family: "Liberation Sans".into(), bold: false, italic: false };
        let meshes = scene(|p| {
            let p = p.with_clip_rect(egui::Rect::from_center_size(xf.screen, vec2(300.0, 300.0)));
            for at in [pt(0, 0), pt(1_000_000, 0), pt(40_000_000, 0)] {
                text_in(&p, &xf, &font, at, "TEST", 1_000_000, Align2::CENTER_CENTER, 20.0, Color32::WHITE);
            }
        });
        let meshes: Vec<_> = meshes.iter().filter_map(|shape| if let Shape::Mesh(mesh) = shape { Some(mesh) } else { None }).collect();
        assert_eq!(meshes.len(), 2);
        assert_eq!(meshes[0].indices, meshes[1].indices);
        let dx = xf.len(1_000_000);
        for (first, second) in meshes[0].vertices.iter().zip(&meshes[1].vertices) {
            assert!((second.pos.x - first.pos.x - dx).abs() < 0.01);
            assert_eq!(first.pos.y, second.pos.y);
        }
    }

    #[test]
    fn default_schematic_text_scales_within_a_raster_bucket() {
        let ctx = egui::Context::default();
        ctx.run_ui(egui::RawInput::default(), |ui| {
            let p = ui.painter();
            let raster = laid_out(p, "Schematic label", 16.0, Color32::BLACK);
            let first = laid_out(p, "Schematic label", 16.1, Color32::BLACK);
            let second = laid_out(p, "Schematic label", 16.4, Color32::BLACK);
            assert!(first.size().y > raster.size().y && second.size().y > first.size().y);
            let expected = raster.size() * (16.4 / 16.0);
            assert!((second.size() - expected).length() < 0.001);
            assert_eq!(second.rows[0].row.visuals.mesh.vertices[0].uv, raster.rows[0].row.visuals.mesh.vertices[0].uv);
            let stationary = laid_out(p, "Schematic label", 16.4, Color32::BLACK);
            assert!(std::sync::Arc::ptr_eq(&second, &stationary));
        }).drop_without_applying_deltas();
    }

    #[test]
    fn only_shared_symbol_endpoints_receive_joins() {
        let pt = coppercraft_model::geom::pt;
        let line = |a, b| sch::Shape::Line { a, b, width: 10 };
        let symbol = sch::Symbol {
            pins: vec![],
            shapes: vec![
                line(pt(0, 0), pt(50, 0)),
                line(pt(50, 0), pt(100, 50)),
                line(pt(110, 0), pt(150, 0)),
            ],
            ..Default::default()
        };
        assert_eq!(symbol_stroke_joins(&symbol), vec![(pt(50, 0), 10)]);
    }

    fn wire(id: u64, a: Point, b: Point) -> sch::Item {
        sch::Item { id: coppercraft_model::Id(id), origin: None, style: Default::default(), kind: sch::Kind::Wire { points: vec![a, b], style: Default::default() } }
    }

    fn sheet_of(items: Vec<sch::Item>) -> sch::Sheet {
        sch::Sheet { items: items.into_iter().map(Into::into).collect::<Vec<_>>(), ..Default::default() }
    }

    fn label(id: u64, at: Point, t: &str) -> sch::Item {
        sch::Item { id: coppercraft_model::Id(id), origin: None, style: Default::default(), kind: sch::Kind::NetLabel(sch::Label { at, text: t.into(), angle: 0.0, size: 0, justify: Default::default(), font: Default::default() }) }
    }

    fn net_pin(id: u64, at: Point, designator: &str) -> sch::Item {
        let library = coppercraft_parts::Library::default();
        let part = library.get("RES-0603").unwrap();
        let pin = part.symbol.pins.iter().find(|pin| pin.number == "1").unwrap();
        let mut symbol = part.symbol.clone();
        symbol.pins.retain(|pin| pin.number == "1");
        sch::Item { id: coppercraft_model::Id(id), origin: None, style: Default::default(), kind: sch::Kind::Component(sch::Component {
            designator: designator.to_string(), part: 1, part_count: 1,
            placement: coppercraft_model::geom::Placement { at: at - pin.hot(), rotation: 0.0, mirror: false },
            symbol, lib_ref: String::new(), description: String::new(), params: vec![], footprints: vec![],
            unique_id: String::new(), shown: None, attrs: Default::default(),
        }) }
    }

    /// The netlist of a one-sheet project holding `sheet`.
    fn nets_of(sheet: &sch::Sheet) -> coppercraft_connect::Netlist {
        coppercraft_connect::netlist(&coppercraft_model::Project { sheets: vec![sheet.clone().into()], ..Default::default() })
    }

    #[test]
    fn symbol_ellipse_uses_the_body_outline_color() {
        let xf = Xf { screen: Pos2::new(200.0, 200.0), centre: Pos2::new(0.0, 0.0), zoom: 1.0 };
        let ellipse = sch::Shape::Ellipse { centre: pt(0, 0), radius: pt(2_540_000, 1_270_000), width: 254_000, filled: true };
        let shapes = scene(|p| shape(p, &xf, &ellipse, sch::Style::default(), &|q| q, 0.0, ""));
        let path = shapes.iter().find_map(|s| match s {
            Shape::Path(path) => Some(path),
            _ => None,
        }).expect("symbol ellipse path");
        assert!(matches!(&path.stroke.color, egui::epaint::ColorMode::Solid(c) if *c == rgb(BODY_LINE)));
        assert_eq!(path.fill, fill_rgb(BODY_FILL));
    }

    #[test]
    fn every_net_name_on_a_sheet_draws_its_overbar() {
        let xf = Xf { screen: Pos2::new(400.0, 400.0), centre: Pos2::new(400.0, 400.0), zoom: 1.0 };
        let at = pt(5_080_000, 5_080_000);
        // The words drawn, and how many shapes went with them.
        let drawn = |kind: sch::Kind| {
            let sheet = sheet_of(vec![sch::Item { id: coppercraft_model::Id(1), origin: None, style: Default::default(), kind }]);
            let project = coppercraft_model::Project { sheets: vec![sheet.clone().into()], ..Default::default() };
            let mut cache = SheetCache::default();
            cache.update(0, &project, 0, None, None);
            let shapes = scene(|p| sheet_cached(p, &xf, &cache, &sheet));
            let words: Vec<(String, Pos2)> = shapes.iter().filter_map(|s| if let Shape::Text(t) = s { Some((t.galley.text().to_string(), t.pos)) } else { None }).collect();
            (words, shapes.len())
        };
        let kinds = |name: &str| [
            label(1, at, name).kind,
            sch::Kind::PowerPort(sch::PowerPort { at, net: name.into(), show_net: true, ..Default::default() }),
            sch::Kind::Port(sch::Port { at, name: name.into(), width: 20_320_000, height: 2_540_000, ..Default::default() }),
            sch::Kind::SheetSymbol(sch::SheetSymbol { at, size: pt(20_320_000, 10_160_000), entries: vec![sch::SheetEntry { name: name.into(), offset: 5_080_000, ..Default::default() }], ..Default::default() }),
        ];
        for (barred, plain) in kinds("/F/A/U/L/T_NOTFAULT").into_iter().zip(kinds("FAULT_NOTFAULT")) {
            let what = format!("{barred:?}");
            let ((words, n), (bare, m)) = (drawn(barred), drawn(plain));
            assert_eq!(words, bare, "{what}: the text sits where it does without markup");
            assert_eq!(n, m + 1, "{what}: one bar more");
        }
    }

    /// Names on pins 100 mil apart: what is drawn for one (tails, bar and all) stays off its own pin
    /// line and the next one, with clear space on both sides.
    #[test]
    fn text_on_pins_100_mil_apart_fits_between_them() {
        let mil = 25_400;
        let xf = Xf { screen: Pos2::new(1000.0, 1000.0), centre: Pos2::new(0.0, 0.0), zoom: 1.0 };
        // The lowest and highest ink of `kind`'s text, in mil above the origin.
        let ink = |kind: sch::Kind, kept: &dyn Fn(egui::Rect) -> bool| {
            let sheet = sheet_of(vec![sch::Item { id: coppercraft_model::Id(1), origin: None, style: Default::default(), kind }]);
            let project = coppercraft_model::Project { sheets: vec![sheet.clone().into()], ..Default::default() };
            let mut cache = SheetCache::default();
            cache.update(0, &project, 0, None, None);
            let r = scene(|p| sheet_cached(p, &xf, &cache, &sheet)).iter().filter_map(|s| match s {
                Shape::Text(t) => Some(t.galley.mesh_bounds.translate(t.pos.to_vec2())),
                s => Some(s.visual_bounding_rect()).filter(|r| kept(*r)),
            }).fold(egui::Rect::NOTHING, |a, b| a.union(b));
            (1000.0 - r.max.y, 1000.0 - r.min.y)
        };
        let name = "/N/g/p/y/Q_j";
        // Half a wire is 5 mil: at least 5 mil more is clear above and below a net label's text.
        for angle in [0.0, 180.0] {
            let mut l = label(1, Point::ZERO, name).kind;
            if let sch::Kind::NetLabel(l) = &mut l {
                l.angle = angle;
            }
            let (low, high) = ink(l, &|_| true);
            assert!(low >= 5.0 && high > 60.0 && high <= 90.0, "net label at {angle}: {low} to {high} mil");
        }
        // Text centred on its pin's line: it and the same text a pin away keep 10 mil between them.
        let port = sch::Kind::Port(sch::Port { at: Point::ZERO, name: name.into(), width: 1000 * mil, height: 100 * mil, ..Default::default() });
        let power = |angle| sch::Kind::PowerPort(sch::PowerPort { at: Point::ZERO, net: name.into(), show_net: true, angle, ..Default::default() });
        let set = |angle| sch::Kind::ParameterSet(sch::ParameterSet { at: Point::ZERO, name: "Agpyj_".into(), angle, params: vec![], ..Default::default() });
        for (what, kind) in [("port", port), ("power port", power(0.0)), ("power port", power(180.0)), ("directive", set(0.0)), ("directive", set(180.0))] {
            // Of the lines, only the bar over the name counts: it is flat and off the pin's line.
            let (low, high) = ink(kind, &|r| r.height() < 8.0 && r.center().y < 990.0 && r.width() < 400.0 && r.width() > 100.0);
            assert!(low < 0.0 && high > 0.0 && high - low <= 90.0, "{what}: {low} to {high} mil");
        }
        // A No ERC cross has no text; the cross itself stays in its own half of the gap.
        let cross = sch::no_erc_box(Point::ZERO);
        assert!(cross.max.y < 50 * mil && cross.min.y > -50 * mil);
    }

    #[test]
    fn net_label_box_marks_the_connection_point() {
        let mil = 25_400;
        let mut items = vec![wire(1, pt(0, 0), pt(1000 * mil, 0))];
        for (k, angle) in [0.0, 90.0, 180.0, 270.0].into_iter().enumerate() {
            for (id, y) in [(10 + k as u64, 0), (20 + k as u64, 700 * mil)] {
                let mut l = label(id, pt((k as i64 + 1) * 200 * mil, y), "SIG");
                if let sch::Kind::NetLabel(l) = &mut l.kind {
                    l.angle = angle;
                }
                items.push(l);
            }
        }
        let sheet = sheet_of(items);
        let n = nets_of(&sheet);
        let off: Vec<Point> = (1..5).map(|k| pt(k * 200 * mil, 700 * mil)).collect();
        assert_eq!(label_marks(&sheet, 0, Some(&n), &[]), off, "only the labels off the wire, at every rotation");
        assert_eq!(label_marks(&sheet, 0, Some(&n), &[12]).len(), 5, "a selected label shows its box on a wire too");
        // The text starts or ends at the box: to its right at 0 degrees, to its left at 180.
        let text = |id: u64| sheet.items.iter().find(|i| i.id.0 == id).map(|i| sheet_item_box(i)).unwrap();
        assert!(text(20).max.x > off[0].x && text(20).min.x >= off[0].x - mil);
        assert!(text(22).min.x < off[2].x && text(22).max.x <= off[2].x + mil);
        // Only the canvas overlay draws it, never the sheet itself (which pictures are made from).
        let xf = Xf { screen: Pos2::new(400.0, 400.0), centre: Pos2::new(400.0, 400.0), zoom: 1.0 };
        let project = coppercraft_model::Project { sheets: vec![sheet.clone().into()], ..Default::default() };
        let mut cache = SheetCache::default();
        cache.update(0, &project, 0, None, None);
        let drawn = scene(|p| sheet_cached(p, &xf, &cache, &sheet));
        assert!(!drawn.iter().any(|s| matches!(s, Shape::Rect(r) if (r.rect.width() - 7.0).abs() < 0.01)));
        // The same size at every zoom, centred on the point.
        for zoom in [0.05, 1.0, 8.0] {
            let xf = Xf { screen: Pos2::new(200.0, 200.0), centre: Pos2::new(200.0, 700.0), zoom };
            let shapes = scene(|p| label_mark(p, &xf, off[0]));
            let r = shapes.iter().find_map(|s| if let Shape::Rect(r) = s { Some(r.rect) } else { None }).expect("a box");
            assert!((r.center() - xf.p(off[0])).length() < 0.6 && (r.width() - 7.0).abs() < 0.01);
        }
    }

    #[test]
    fn net_colors_follow_the_netlist() {
        let mil = 25_400;
        let sheet = sheet_of(vec![
            wire(1, pt(0, 0), pt(1000 * mil, 0)),
            wire(2, pt(500 * mil, 0), pt(500 * mil, 500 * mil)), // starts on wire 1's side
            wire(3, pt(0, 3000 * mil), pt(1000 * mil, 3000 * mil)),
            wire(4, pt(0, 6000 * mil), pt(1000 * mil, 6000 * mil)),
            label(5, pt(0, 3000 * mil), "SIG"),
            label(6, pt(0, 6000 * mil), "SIG"), // same name, so wire 4 joins wire 3
            label(7, pt(0, 0), "CLK"),
            net_pin(8, pt(0, 0), "R1"),
            net_pin(9, pt(0, 3000 * mil), "R2"),
        ]);
        let n = nets_of(&sheet);
        let c = net_colors(&sheet, &SheetNets { items: &n.items, sheet: 0 }, true, &Default::default());
        assert_eq!(c[0], c[1]);
        assert!(c[0].is_some() && c[2].is_some());
        assert_ne!(c[0], c[2]);
        assert_eq!(c[2], c[3]);
        assert_eq!((c[4], c[5]), (None, None), "only wires are coloured");
    }

    #[test]
    fn net_color_override_colours_only_the_named_net() {
        let mil = 25_400;
        let sheet = sheet_of(vec![
            wire(1, pt(0, 0), pt(1000 * mil, 0)),
            wire(2, pt(0, 3000 * mil), pt(1000 * mil, 3000 * mil)),
            label(3, pt(0, 3000 * mil), "SIG"),
            label(4, pt(0, 0), "CLK"),
            net_pin(5, pt(0, 0), "R1"),
            net_pin(6, pt(0, 3000 * mil), "R2"),
        ]);
        let n = nets_of(&sheet);
        let nets = SheetNets { items: &n.items, sheet: 0 };
        let over: std::collections::BTreeMap<String, [u8; 3]> = [("SIG".to_string(), [255, 0, 0])].into();
        let c = net_colors(&sheet, &nets, false, &over);
        assert_eq!(c[0], None, "a net without an override keeps the sheet colour");
        assert_eq!(c[1], Some(Color32::from_rgb(255, 0, 0)));
        let both = net_colors(&sheet, &nets, true, &over);
        assert!(both[0].is_some());
        assert_eq!(both[1], c[1], "an override beats the automatic colour");
        assert_eq!(parse_colour("#00ff80"), Some([0, 255, 128]));
        assert_eq!(parse_colour("Red"), Some([220, 30, 30]));
        assert_eq!(parse_colour("nope"), None);
    }

    #[test]
    fn show_net_colors_recolours_wires_and_their_junctions() {
        let mil = 25_400;
        let sheet = sheet_of(vec![
            wire(1, pt(0, 0), pt(1000 * mil, 0)),
            wire(2, pt(500 * mil, 0), pt(500 * mil, 500 * mil)), // a T: an automatic junction at its foot
            wire(3, pt(0, 3000 * mil), pt(1000 * mil, 3000 * mil)),
            label(4, pt(0, 0), "CLK"),
            label(5, pt(0, 3000 * mil), "SIG"),
            net_pin(6, pt(0, 0), "R1"),
            net_pin(7, pt(0, 3000 * mil), "R2"),
        ]);
        let project = coppercraft_model::Project { sheets: vec![sheet.clone().into()], ..Default::default() };
        let mut cache = SheetCache::default();
        let xf = Xf { screen: Pos2::new(200.0, 200.0), centre: Pos2::new(0.0, 0.0), zoom: 0.02 };
        let mut draw = |on: bool| {
            SHOW_NET_COLORS.store(on, std::sync::atomic::Ordering::Relaxed);
            assert!(cache.update(0, &project, 0, None, None));
            let shapes = scene(|p| sheet_cached(p, &xf, &cache, &sheet));
            SHOW_NET_COLORS.store(false, std::sync::atomic::Ordering::Relaxed);
            let lines_to_match = [
                [xf.p(pt(0, 0)), xf.p(pt(1000 * mil, 0))],
                [xf.p(pt(500 * mil, 0)), xf.p(pt(500 * mil, 500 * mil))],
                [xf.p(pt(0, 3000 * mil)), xf.p(pt(1000 * mil, 3000 * mil))],
            ];
            let mut lines: Vec<Color32> = shapes.iter().filter_map(|shape| {
                let Shape::Path(path) = shape else { return None };
                if let egui::epaint::ColorMode::Solid(color) = path.stroke.color
                    && lines_to_match.iter().any(|points| path.points.as_slice() == points)
                {
                    return Some(color);
                }
                None
            }).collect();
            lines.dedup();
            let dots: Vec<Color32> = shapes.iter().filter_map(|shape| {
                if let Shape::Circle(circle) = shape && circle.center == xf.p(pt(500 * mil, 0)) {
                    Some(circle.fill)
                } else {
                    None
                }
            }).collect();
            (lines, dots)
        };
        let (lines, dots) = draw(false);
        assert_eq!((lines, dots), (vec![rgb(WIRE)], vec![rgb(WIRE)]), "off: wires and the junction are navy");
        let (lines, dots) = draw(true);
        assert_eq!(lines.len(), 2, "on: two nets, two colours");
        assert_eq!(dots, vec![lines[0]], "the junction takes its net's colour");
    }

    #[test]
    fn a_junction_hidden_from_the_compiler_has_no_net_colour() {
        let mil = 25_400;
        let joint = pt(500 * mil, 0);
        let sheet = sheet_of(vec![
            wire(1, pt(0, 0), pt(1000 * mil, 0)),
            wire(2, pt(500 * mil, -500 * mil), pt(500 * mil, 500 * mil)),
            label(3, pt(0, 0), "CLK"),
            label(4, pt(500 * mil, 500 * mil), "SIG"),
            net_pin(5, pt(0, 0), "R1"),
            net_pin(6, pt(500 * mil, 500 * mil), "R2"),
            sch::Item { id: coppercraft_model::Id(7), origin: None, style: Default::default(), kind: sch::Kind::Junction { at: joint } },
            sch::Item { id: coppercraft_model::Id(8), origin: None, style: Default::default(), kind: sch::Kind::CompileMask {
                a: joint - pt(10 * mil, 10 * mil), b: joint + pt(10 * mil, 10 * mil),
            } },
        ]);
        let nets = nets_of(&sheet);
        let colours = net_colors(&sheet, &SheetNets { items: &nets.items, sheet: 0 }, true, &Default::default());
        assert!(colours[0].is_some() && colours[1].is_some());
        assert_ne!(colours[0], colours[1]);
        assert!(!junction_colours(&sheet, &sch::junction_points(&sheet), &colours).contains_key(&joint));
    }

    #[test]
    fn grips_sit_at_wire_vertices_and_the_nearest_is_hit() {
        let mil = 25_400;
        let sheet = sheet_of(vec![wire(1, pt(0, 0), pt(1000 * mil, 0)), wire(2, pt(0, 500 * mil), pt(300 * mil, 500 * mil))]);
        let g = sheet_grips(&sheet, &[1]);
        assert_eq!(g.iter().map(|g| (g.id, g.index, g.at)).collect::<Vec<_>>(), vec![(1, 0, pt(0, 0)), (1, 1, pt(1000 * mil, 0))], "only the selected wire's vertices");
        assert_eq!(grip_at(&sheet, &[1, 2], pt(990 * mil, 5 * mil), 20 * mil).map(|g| (g.id, g.index)), Some((1, 1)));
        assert_eq!(grip_at(&sheet, &[1, 2], pt(500 * mil, 0), 20 * mil), None, "mid-segment is not a grip");
    }

    #[test]
    fn the_highlight_wins_over_net_colours() {
        let mil = 25_400;
        let sheet = sheet_of(vec![wire(1, pt(0, 0), pt(1000 * mil, 0)), wire(2, pt(0, 3000 * mil), pt(1000 * mil, 3000 * mil))]);
        let xf = Xf { screen: Pos2::new(200.0, 200.0), centre: Pos2::new(0.0, 0.0), zoom: 0.02 };
        let glow = Color32::from_rgba_unmultiplied(0, 0xB4, 0xFF, 130);
        let cache = SheetCache {
            colors: Some(vec![Some(Color32::RED), Some(Color32::GREEN)]),
            ..Default::default()
        };
        let shapes = scene(|p| sheet_glow(p, &xf, &cache, &sheet, &[1, 2], glow, 2.5));
        let strokes: Vec<Color32> = shapes.iter().filter_map(|s| if let Shape::Path(path) = s { if let egui::epaint::ColorMode::Solid(c) = path.stroke.color { Some(c) } else { None } } else { None }).collect();
        assert_eq!(strokes, vec![glow, glow], "net-coloured wires take the highlight colour");
    }

    /// The selected layer is painted over every other one; only pads, vias and holes go over it,
    /// and from the top or the bottom that side's own silk.
    #[test]
    fn the_selected_layer_is_painted_over_the_others() {
        use pcb::Layer::*;
        let all = [Copper(0), Copper(1), Copper(2), Copper(3), Plane(1), TopOverlay, BottomOverlay, TopSolder, BottomSolder, TopPaste, KeepOut, DrillDrawing, Mechanical(13), Mechanical(15), Mechanical(16), MultiLayer];
        for active in all.into_iter().filter(|l| *l != MultiLayer) {
            let own = match active { Copper(0) => vec![TopOverlay], Copper(3) => vec![BottomOverlay], _ => vec![] };
            let want: Vec<_> = [active, MultiLayer].into_iter().chain(own).collect();
            let order = paint_order(all.to_vec(), active);
            assert_eq!(order[order.len() - want.len()..], want, "{active:?}: {order:?}");
        }
    }

    /// A faded layer has one even colour: its tracks and pads are opaque in a faded colour, so they do not
    /// add up where they overlap. A pour, one shape, stays see-through for the layers under it.
    #[test]
    fn a_dimmed_layer_does_not_brighten_where_its_copper_overlaps() {
        let (l, mm) = (pcb::Layer::Copper(1), 1_000_000);
        let track = |a, b| pcb::Kind::Track { layer: l, a, b, width: mm / 4 };
        let square = vec![pt(0, 0), pt(mm, 0), pt(mm, mm), pt(0, mm)];
        let pour = pcb::Kind::Pour(pcb::Pour {
            name: "P".into(), layer: l, fill: vec![coppercraft_model::geom::Polygon::new(square.clone())].into(),
            outline: square, net: None, order: 0, remove_islands: false, settings: Default::default(), poured: 0,
        });
        let kinds = [track(pt(0, 0), pt(mm, 0)), track(pt(mm, 0), pt(mm, mm)), pour];
        let items = kinds.into_iter().zip(1..).map(|(kind, id)| pcb::Item { id: coppercraft_model::Id(id), origin: None, net: None, kind }.into()).collect();
        let b = pcb::Board { items, ..Default::default() };
        let xf = Xf { screen: Pos2::new(350.0, 350.0), centre: Pos2::ZERO, zoom: 1.0 };
        let looks = [LayerLook { dim: 0.4, ..LayerLook::new(l, rgb(0x0000FF), true) }];
        let shapes = scene(|p| board(p, &xf, &b, &looks, pcb::Layer::Copper(0), None));
        let copper: Vec<Color32> = shapes.iter().filter_map(|s| match s {
            Shape::Circle(c) => Some(c.fill),
            _ => None,
        }).collect();
        let want = rgb(0x0000FF).gamma_multiply(0.4);
        let grey = (0.6 * f32::from(DIM_GROUND)).round() as u8;
        assert_eq!(copper, [Color32::from_rgb(grey, grey, want.b() + grey); 4]);
        assert!(shapes.iter().any(|s| matches!(s, Shape::Mesh(m) if m.vertices.iter().any(|v| v.color.a() == want.a()))));
    }

    /// An internal plane covers the whole board, so it is painted at its own depth in the stack:
    /// under the copper, silk and drawings above it, whichever layer is active.
    #[test]
    fn an_internal_plane_is_painted_at_its_depth_in_the_stack() {
        use pcb::Layer::*;
        let all = vec![Copper(0), Plane(0), Copper(2), Plane(1), Copper(4), TopOverlay, BottomOverlay, TopSolder, KeepOut, Mechanical(1), MultiLayer];
        for active in all.clone() {
            let order: Vec<_> = paint_order(all.clone(), active).into_iter().filter(|l| *l != active).collect();
            let want: Vec<_> = [Copper(4), Plane(1), Copper(2), Plane(0), Copper(0)].into_iter().filter(|l| *l != active).collect();
            assert_eq!(order.iter().copied().filter(|l| matches!(l, Copper(_) | Plane(_))).collect::<Vec<_>>(), want, "{active:?}: {order:?}");
            let at = |l| order.iter().position(|x| *x == l);
            for above in [TopOverlay, TopSolder, KeepOut, Mechanical(1)].into_iter().filter(|l| *l != active) {
                assert!(at(above) > at(Plane(0)), "{active:?}: {order:?}");
            }
        }
    }

    /// A bottom-side part's courtyard is on the bottom courtyard layer, painted below the top
    /// copper and dimmed with the far side; the top one stays above.
    #[test]
    fn courtyards_follow_their_part_in_layer_and_paint_order() {
        use pcb::Layer::*;
        let line = pcb::Item { id: coppercraft_model::Id(1), origin: None, net: None, kind: pcb::Kind::Track { layer: pcb::Layer::COURTYARD, a: pt(0, 0), b: pt(1_000_000, 0), width: 50_000 } };
        let part = |mirror| pcb::Component { part: Default::default(), id: coppercraft_model::Id(2), origin: None, designator: "C1".into(), placement: coppercraft_model::geom::BoardPlacement { at: pt(0, 0), rotation: 0.0, mirror }, footprint: coppercraft_model::pcb::Footprint { items: vec![line.clone()], ..Default::default() }, params: vec![], unique_id: String::new(), locked: false };
        let b = pcb::Board { components: vec![part(false).into(), part(true).into()], ..Default::default() };
        let layers: Vec<pcb::Layer> = primitives(&b, true).into_iter().map(|p| p.0).collect();
        assert_eq!(layers, [Mechanical(15), Mechanical(16)]);
        let order = paint_order(vec![Copper(0), Copper(1), Mechanical(15), Mechanical(16), TopOverlay], Copper(0));
        let at = |l| order.iter().position(|x| *x == l).unwrap();
        assert!(at(Mechanical(16)) < at(Copper(1)) && at(Mechanical(16)) < at(Copper(0)), "{order:?}");
        assert!(at(Mechanical(15)) > at(Copper(1)), "{order:?}");
        assert!(bottom_side(Mechanical(16)) && !bottom_side(Mechanical(15)));
    }

    /// A part with one 3D body, a 2 mm square on Mechanical 13, and a Comment of 10k.
    fn bodied() -> pcb::Board {
        let body = pcb::Body { model: None, layer: pcb::Layer::Mechanical(13), outline: vec![pt(0, 0), pt(2_000_000, 0), pt(2_000_000, 2_000_000), pt(0, 2_000_000)], standoff: 0, height: 1_000_000, params: vec![], placement: None, file: String::new(), origin: None };
        let c = pcb::Component { part: Default::default(),
            id: coppercraft_model::Id(1),
            origin: None,
            designator: "R1".into(),
            placement: coppercraft_model::geom::BoardPlacement { at: pt(0, 0), rotation: 0.0, mirror: false },
            footprint: pcb::Footprint { bodies: vec![body], ..Default::default() },
            params: vec![coppercraft_model::Param { name: "Comment".into(), value: "10k".into() }],
            unique_id: String::new(),
            locked: false,
        };
        pcb::Board { components: vec![c].into_iter().map(Into::into).collect(), ..Default::default() }
    }

    #[test]
    fn special_strings_show_the_parts_values() {
        let b = bodied();
        let c = &b.components[0];
        assert_eq!(part_text::special(c, ".Designator"), "R1");
        assert_eq!(part_text::special(c, ".comment"), "10k");
        // No such parameter, or not a special string: drawn as typed.
        assert_eq!(part_text::special(c, ".Mfr"), ".Mfr");
        assert_eq!(part_text::special(c, "TOP"), "TOP");
    }

    #[test]
    fn three_d_bodies_draw_their_outline_and_hide_with_the_view_option() {
        let _held = BODIES_OFF.lock();
        let b = bodied();
        let xf = Xf { screen: Pos2::new(200.0, 200.0), centre: Pos2::new(0.0, 0.0), zoom: 1.0 };
        let mech = |visible: bool| [LayerLook::new(pcb::Layer::Mechanical(13), rgb(0xFF00FF), visible)];
        let paths = |looks: &[LayerLook]| scene(|p| board(p, &xf, &b, looks, pcb::Layer::Copper(0), None)).iter().filter(|s| matches!(s, Shape::Path(_))).count();
        assert_eq!(paths(&mech(true)), 1, "the body's outline");
        assert_eq!(paths(&mech(false)), 0, "hidden with its layer");
        SHOW_BODIES.store(false, std::sync::atomic::Ordering::Relaxed);
        let off = paths(&mech(true));
        SHOW_BODIES.store(true, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(off, 0, "3D Bodies off");
    }

    #[test]
    fn show_hidden_fields_writes_the_parameters_a_part_does_not_draw() {
        let part = |shown: Option<Vec<coppercraft_model::params::ParamText>>| sch::Component {
            designator: "R1".into(),
            part: 1,
            part_count: 1,
            placement: coppercraft_model::geom::Placement { at: pt(0, 0), rotation: 0.0, mirror: false },
            symbol: sch::Symbol::default(),
            lib_ref: "RES".into(),
            description: String::new(),
            params: ["Designator=R1", "Comment=10k", "Mfr=Acme", "Tol=1%"].iter().map(|kv| { let (n, v) = kv.split_once('=').unwrap(); coppercraft_model::Param { name: n.into(), value: v.into() } }).collect(),
            footprints: vec![],
            unique_id: String::new(), attrs: Default::default(),
            shown,
        };
        let xf = Xf { screen: Pos2::new(200.0, 200.0), centre: Pos2::new(0.0, 0.0), zoom: 1.0 };
        let texts = |c: &sch::Component, on: bool| {
            SHOW_HIDDEN_FIELDS.store(on, std::sync::atomic::Ordering::Relaxed);
            let n = scene(|p| component(p, &xf, c, sch::component_labels(c), &sch::Font::default())).iter().filter(|s| matches!(s, Shape::Text(_))).count();
            SHOW_HIDDEN_FIELDS.store(false, std::sync::atomic::Ordering::Relaxed);
            n
        };
        let c = part(None);
        let (off, on) = (texts(&c, false), texts(&c, true));
        assert_eq!(on, off + 2, "Mfr and Tol appear");
        // A parameter the part already draws is not written twice.
        let shown = vec![coppercraft_model::params::ParamText { name: "Mfr".into(), at: pt(0, 0), size: 1_270_000, angle: 0.0, justify: Default::default(), show_name: false }];
        let c = part(Some(shown));
        assert_eq!(texts(&c, true), texts(&c, false) + 1, "only Tol is added");
        // View > Show Parameters off: Mfr goes, the designator and comment stay.
        let shown = texts(&c, false);
        SHOW_PARAMETERS.store(false, std::sync::atomic::Ordering::Relaxed);
        let hidden = texts(&c, false);
        SHOW_PARAMETERS.store(true, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(hidden, shown - 1);
        // Show Differential Pair Identifiers off hides the directive CopperCraft places (it has no name).
        let q = coppercraft_model::Param { name: "DifferentialPair".into(), value: "USB".into() };
        let pair = sch::Kind::ParameterSet(sch::ParameterSet { at: Point { x: 0, y: 0 }, angle: 0.0, name: String::new(), params: vec![q], ..Default::default() });
        let set = |on| SHOW_DIFF_PAIRS.store(on, std::sync::atomic::Ordering::Relaxed);
        set(false);
        let off = sch_shown(&pair);
        set(true);
        assert!(!off && sch_shown(&pair));
    }

    #[test]
    fn a_selected_diagonal_track_is_outlined_as_a_capsule_not_its_box() {
        let mm = 1_000_000;
        let (a, b, w) = (pt(0, 0), pt(10 * mm, 10 * mm), mm / 4);
        let item = pcb::Item { id: coppercraft_model::Id(7), origin: None, net: None, kind: pcb::Kind::Track { layer: pcb::Layer::Copper(0), a, b, width: w } };
        let board = pcb::Board { items: vec![item].into_iter().map(Into::into).collect(), ..Default::default() };
        let rings = board_item_outline(&board, 7, 0).unwrap();
        assert_eq!(rings.len(), 1);
        // Every outline point hugs the segment, so none sits at the box corners.
        assert!(rings[0].iter().all(|q| seg_dist(*q, a, b) <= (w / 2) as f64 + 2.0), "{:?}", rings[0]);
        let bx: coppercraft_model::geom::Rect = rings[0].iter().copied().collect();
        assert!(bx.max.x >= 10 * mm && bx.min.x <= 0);
        assert!(!rings[0].iter().any(|q| q.x > 9 * mm && q.y < mm), "no point near the lower right box corner");
        // Hit tests follow the shape too: the box corner is a miss, the track a hit.
        assert_eq!(pick_board(&board, pt(9 * mm, mm), 100_000), None);
        assert_eq!(pick_board(&board, pt(5 * mm, 5 * mm), 100_000), Some(7));
        // Boards with an arc: the band follows the arc.
        let arc = coppercraft_model::geom::Arc::from_angles(pt(0, 0), 5 * mm, 0.0, 90.0);
        let b2 = pcb::Board { items: vec![pcb::Item { id: coppercraft_model::Id(8), origin: None, net: None, kind: pcb::Kind::Arc { layer: pcb::Layer::Copper(0), arc, width: w } }].into_iter().map(Into::into).collect(), ..Default::default() };
        let band = &board_item_outline(&b2, 8, 0).unwrap()[0];
        assert!(band.iter().all(|q| ((q.distance(pt(0, 0)) - 5.0 * mm as f64).abs()) <= (w / 2) as f64 + 2.0 || q.distance(arc.start_point()) <= (w / 2 + 2) as f64 || q.distance(arc.end_point()) <= (w / 2 + 2) as f64));
        assert_eq!(pick_board(&b2, pt(5 * mm, 5 * mm), 100_000), None, "the box corner of the arc is a miss");
        assert_eq!(pick_board(&b2, Point::polar(pt(0, 0), 5 * mm, 45.0), 100_000), Some(8));
    }

    #[test]
    fn a_rotated_part_is_outlined_by_its_own_pads_not_an_axis_aligned_box() {
        let mm = 1_000_000;
        let pad = |x: i64| pcb::Item { id: coppercraft_model::Id(0), origin: None, net: None, kind: pcb::Kind::Pad(pcb::Pad { name: "1".into(), at: pt(x, 0), angle: 0.0, layer: pcb::Layer::Copper(0), shape: pcb::PadShape::Rect, size: pt(mm * 8 / 10, mm * 6 / 10), bottom: None, mid: None, expansion: Default::default(), hole: None, net: None }) };
        let fp = pcb::Footprint { name: "0603".into(), items: vec![pad(-mm), pad(mm)], ..Default::default() };
        let placement = coppercraft_model::geom::BoardPlacement { at: pt(10 * mm, 10 * mm), rotation: 23.0, mirror: false };
        let c = pcb::Component { part: Default::default(), id: coppercraft_model::Id(5), origin: None, designator: "R203".into(), placement, footprint: fp, params: vec![], unique_id: "u".into(), locked: false };
        let board = pcb::Board { components: vec![c.clone()].into_iter().map(Into::into).collect(), ..Default::default() };
        let rings = board_item_outline(&board, 5, 0).unwrap();
        assert_eq!(rings.len(), 2, "one outline per pad");
        // Each pad's first edge runs at the part's 23 degrees.
        for r in &rings {
            let (d, e) = (r[1] - r[0], r[2] - r[1]);
            assert!((((d.y as f64).atan2(d.x as f64).to_degrees()) - 23.0).abs() < 0.01, "{r:?}");
            assert!(((d.x * e.x + d.y * e.y) as f64).abs() / (d.distance(pt(0, 0)) * e.distance(pt(0, 0))) < 1e-4, "square corners");
        }
        // The old box's corner is empty copper and a miss; between the pads is a hit.
        let fb = footprint_box(&c);
        assert!(fb.max.x - fb.min.x > 2 * mm);
        assert_eq!(pick_board(&board, pt(fb.max.x, fb.max.y), 50_000), None);
        assert_eq!(pick_board(&board, pt(fb.min.x, fb.max.y), 50_000), None);
        assert_eq!(pick_board(&board, c.placement.at, 50_000), Some(5));
        // A turned text outlines as its turned box.
        let t = pcb::Text { layer: pcb::Layer::TopOverlay, at: pt(0, 0), text: "R203".into(), height: mm, stroke: mm / 10, angle: 23.0, mirror: false, font: Default::default(), text_box: None };
        let r = text_ring(&t);
        let d = r[1] - r[0];
        assert!((((d.y as f64).atan2(d.x as f64).to_degrees()) - 23.0).abs() < 0.01, "{r:?}");
    }

    #[test]
    fn layer_tabs_follow_the_stack_and_the_mechanical_layers_in_use() {
        use pcb::Layer::*;
        let sl = |l: pcb::Layer, name: &str| pcb::StackLayer { layer: Some(l), name: name.into(), kind: pcb::StackKind::Signal, thickness: 35_000, material: String::new(), dielectric_constant: None, ply: None, altium: None };
        let mut b = pcb::Board::default();
        b.stack.layers = vec![sl(Copper(0), ""), sl(Copper(1), ""), sl(Copper(2), "GND"), sl(Copper(3), "")];
        let tabs = board_layers(&b, &[Mechanical(13), Copper(0), Mechanical(2), DrillDrawing]);
        let names: Vec<&str> = tabs.iter().map(|t| t.1.as_str()).collect();
        assert_eq!(&names[..7], ["Top Layer", "Mid-Layer 1", "GND", "Bottom Layer", "Mechanical 1", "Mechanical 2", "Mechanical 13"]);
        assert_eq!(names.last(), Some(&"Multi-Layer"));
        assert_eq!(layer_color(Copper(3), 4), rgb(0x0000FF));
        assert_ne!(layer_color(Copper(1), 4), layer_color(Copper(2), 4));
        assert_ne!(layer_color(Mechanical(2), 4), layer_color(Mechanical(13), 4));
        // A board without a stack still gets top and bottom.
        assert_eq!(board_layers(&pcb::Board::default(), &[])[..2].iter().map(|t| t.0).collect::<Vec<_>>(), [Copper(0), Copper(1)]);
    }

    #[test]
    fn pcb_labels_follow_copper_visibility_and_paint_order() {
        let (top, inner, multi) = (pcb::Layer::Copper(0), pcb::Layer::Copper(1), pcb::Layer::MultiLayer);
        let mm = 1_000_000;
        let outline = vec![pt(-4 * mm, -2 * mm), pt(4 * mm, -2 * mm), pt(4 * mm, 2 * mm), pt(-4 * mm, 2 * mm)];
        let item = |id, net, kind| pcb::Item { id: coppercraft_model::Id(id), origin: None, net, kind }.into();
        let b = pcb::Board {
            nets: ["Signal", "Via"].map(|name| pcb::Net { name: name.into() }).into(),
            items: vec![
                item(1, Some(pcb::NetId(0)), pcb::Kind::Track { layer: inner, a: pt(-3 * mm, 0), b: pt(3 * mm, 0), width: mm / 2 }),
                item(2, None, pcb::Kind::Pour(pcb::Pour {
                    name: "Top copper".into(), layer: top, fill: vec![coppercraft_model::geom::Polygon::new(outline.clone())].into(),
                    outline, net: None, order: 0, remove_islands: false, settings: Default::default(), poured: 0,
                })),
                item(3, Some(pcb::NetId(1)), pcb::Kind::Via(pcb::Via { at: pt(0, mm), diameter: mm, hole: mm / 2, from: top, to: inner, mask: Default::default() })),
                item(4, None, pcb::Kind::Fill { layer: pcb::Layer::TopSolder, a: pt(-mm, mm / 2), b: pt(mm, 3 * mm / 2), angle: 0.0 }),
                item(5, None, pcb::Kind::Pad(pcb::Pad {
                    name: "1".into(), at: pt(0, 0), angle: 0.0, layer: inner, shape: pcb::PadShape::Rect,
                    size: pt(2 * mm, mm), bottom: None, mid: None, expansion: Default::default(), hole: None, net: None,
                })),
            ],
            ..Default::default()
        };
        let xf = Xf { screen: Pos2::new(350.0, 350.0), centre: Pos2::ZERO, zoom: 1.0 };
        let shapes = |active, inner_visible| {
            let looks = [
                LayerLook::new(top, rgb(0xFF0000), true),
                LayerLook::new(inner, rgb(0x0000FF), inner_visible),
                LayerLook::new(multi, rgb(0xC0C0C0), true),
                LayerLook::new(pcb::Layer::TopSolder, rgb(0x00FF00), true),
            ];
            scene(|p| board(p, &xf, &b, &looks, active, None))
        };
        let label = |shapes: &[Shape], name: &str| shapes.iter().position(|s| matches!(s, Shape::Text(t) if t.galley.job.text == name));
        let pour = |shapes: &[Shape]| shapes.iter().position(|s| matches!(s, Shape::Mesh(m) if m.vertices.iter().any(|v| v.color.r() > 0 && v.color.a() == 255))).unwrap();
        let foreground = shapes(top, true);
        assert!(label(&foreground, "Signal").unwrap() < pour(&foreground), "opaque foreground copper covers inner-layer labels");
        let inner_active = shapes(inner, true);
        assert!(pour(&inner_active) < label(&inner_active, "Signal").unwrap(), "the active copper layer and its labels come forward");
        let pad = inner_active.iter().position(|s| matches!(s, Shape::Rect(r) if r.fill == rgb(0x0000FF))).unwrap();
        assert!(label(&inner_active, "Signal").unwrap() < pad, "same-layer pads cover labels on incoming tracks");
        assert_eq!(label(&shapes(top, false), "Signal"), None);
        let mask = foreground.iter().position(|s| matches!(s, Shape::Rect(r) if r.fill == rgb(0x00FF00))).unwrap();
        let hole = foreground.iter().position(|s| matches!(s, Shape::Circle(c) if c.fill == rgb(0x404040))).unwrap();
        assert!(mask < hole, "the drill stays visible through later layers");
        assert!(hole < label(&foreground, "Via").unwrap(), "a via label remains legible over its drill hole");
    }

    #[test]
    fn cached_picking_obeys_the_filter_and_tracks_edits() {
        let text = pcb::Text {
            layer: pcb::Layer::TopOverlay, at: pt(0, 0), text: "TEST".into(),
            height: 1_000_000, stroke: 100_000, angle: 30.0, mirror: false, font: Default::default(), text_box: None,
        };
        let mut board = pcb::Board {
            items: vec![pcb::Item { id: coppercraft_model::Id(11), origin: None, net: None, kind: pcb::Kind::Text(text) }.into()],
            ..Default::default()
        };
        let mut cache = BoardPickCache::default();
        cache.update(0, 0, &board);
        let q = pt(0, 0);
        let tol = 250_000;
        let look = |cache: &BoardPickCache, board: &pcb::Board, q: Point, on: bool| under(board, q, tol, &Look { cache, active: None, shown: &|_| true, single: false, on: &|_| on }).first().map(|u| u.id);
        assert_eq!(pick_board(&board, q, tol), Some(11));
        assert_eq!(look(&cache, &board, q, true), Some(11));
        assert_eq!(look(&cache, &board, q, false), None);
        if let pcb::Kind::Text(t) = &mut board.items[0].kind {
            t.at = pt(10_000_000, 0);
        }
        cache.update(1, 0, &board);
        assert_eq!(look(&cache, &board, q, true), None);
        assert_eq!(look(&cache, &board, pt(10_000_000, 0), true), Some(11));
    }

    /// A slot drawn as edges, one that runs over the board's edge and a cutout in a footprint are
    /// all open: no black over them, and a line round each edge.
    #[test]
    fn cutouts_are_openings_in_the_board_shape() {
        let mm = |v: i64| v * 1_000_000;
        let rect = |x0, y0, x1, y1| vec![pt(mm(x0), mm(y0)), pt(mm(x1), mm(y0)), pt(mm(x1), mm(y1)), pt(mm(x0), mm(y1))];
        let edges = |r: Vec<Point>| -> Vec<pcb::Edge> { (0..4).map(|i| pcb::Edge::Line { a: r[i], b: r[(i + 1) % 4] }).collect() };
        let cut = pcb::Kind::Region { layer: pcb::Layer::MultiLayer, polygon: coppercraft_model::geom::Polygon::new(rect(-1, -1, 1, 1)), kind: pcb::RegionKind::BoardCutout };
        let part = pcb::Component {
            footprint: pcb::Footprint { items: vec![pcb::Item { id: coppercraft_model::Id(2), origin: None, net: None, kind: cut }], ..Default::default() },
            placement: coppercraft_model::geom::BoardPlacement { at: pt(mm(15), mm(5)), rotation: 0.0, mirror: false },
            part: Default::default(), id: coppercraft_model::Id(1), origin: None, designator: "J1".into(), params: vec![], unique_id: String::new(), locked: false,
        };
        let mut b = pcb::Board { outline: edges(rect(0, 0, 20, 10)), ..Default::default() };
        let black = |b: &pcb::Board, q: Point| {
            let mut c = BoardCache::default();
            c.update(0, b);
            let on = c.shape.tris.chunks(3).any(|t| inside(&[0, 1, 2].map(|i| c.shape.pts[t[i] as usize]), q));
            (on, c.edges.len())
        };
        assert_eq!(black(&b, pt(mm(3), mm(4))), (true, 1));
        b.cutouts = vec![edges(rect(2, 2, 5, 8)), edges(rect(8, 6, 10, 12))];
        b.components.push(part.into());
        for open in [pt(mm(3), mm(4)), pt(mm(9), mm(8)), pt(mm(15) + 100_000, mm(5))] {
            assert_eq!(black(&b, open), (false, 3), "{open:?} is an opening");
        }
        assert_eq!(black(&b, pt(mm(12), mm(4))), (true, 3));
    }

    /// A large imported board with cut corners, seen from far off. Its edges meet to within a hair
    /// (each runs `over` nm past the start of the next), so on screen the line turns back on itself
    /// for a fraction of a pixel. No join may shoot out of the outline.
    #[test]
    fn a_zoomed_out_outline_stays_inside_its_own_bounds() {
        let mm = |v: f64| (v * 1e6) as i64;
        let (w, h, c) = (400.0, 300.0, 5.0);
        // Far from the origin, as an imported board often is.
        let (ox, oy) = (700.0, 500.0);
        let ring = [(c, 0.0), (w - c, 0.0), (w, c), (w, h - c), (w - c, h), (c, h), (0.0, h - c), (0.0, c)].map(|(x, y)| pt(mm(ox + x), mm(oy + y)));
        let ctx = egui::Context::default();
        let (mut worst, mut lost) = ((0.0_f32, 0.0_f32, 0), 0);
        for over in [0, 10, 100, 200, 1_000, 10_000] {
            let outline = (0..8).map(|i| {
                let (a, b) = (ring[i], ring[(i + 1) % 8]);
                pcb::Edge::Line { a, b: b + pt((b.x - a.x).signum() * over, (b.y - a.y).signum() * over) }
            }).collect();
            let b = pcb::Board { outline, ..Default::default() };
            let mut cache = BoardCache::default();
            cache.update(0, &b);
            for step in 0..400 {
                let zoom = 0.004 * 1.01_f32.powi(step);
                let xf = Xf { screen: Pos2::new(733.0, 411.0), centre: Pos2::new(mm(ox + w / 2.0) as f32 / NM_PER_MIL, mm(oy + h / 2.0) as f32 / NM_PER_MIL), zoom };
                let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(1466.0, 822.0))), ..Default::default() }, |ui| {
                    board_cached(ui.painter(), &xf, &mut cache, &b, &[], pcb::Layer::Copper(0), None);
                });
                out.textures_delta.clear();
                let bounds = egui::Rect::from_two_pos(xf.p(pt(mm(ox), mm(oy))), xf.p(pt(mm(ox + w), mm(oy + h))));
                for q in ctx.tessellate(out.shapes, 1.0).iter().filter_map(|c| if let egui::epaint::Primitive::Mesh(m) = &c.primitive { Some(m) } else { None }).flat_map(|m| &m.vertices) {
                    let d = bounds.distance_to_pos(q.pos);
                    lost += usize::from(!d.is_finite());
                    if d.is_finite() && d > worst.0 {
                        worst = (d, zoom, over);
                    }
                }
            }
        }
        assert!(worst.0 < 4.0 && lost == 0, "the outline reaches {} px outside itself at zoom {}, {} nm over; {lost} corners are nowhere", worst.0, worst.1, worst.2);
    }

    #[test]
    fn what_is_lit_is_a_net_a_part_or_one_of_its_pads() {
        let item = |id, kind| pcb::Item { id: coppercraft_model::Id(id), origin: None, net: None, kind };
        let track = pcb::Kind::Track { layer: pcb::Layer::Copper(0), a: pt(0, 0), b: pt(1_000_000, 0), width: 200_000 };
        let footprint = pcb::Footprint { items: vec![item(1, track.clone()), item(2, track.clone())], ..Default::default() };
        let placement = coppercraft_model::geom::BoardPlacement { at: pt(0, 0), rotation: 0.0, mirror: false };
        let part = pcb::Component { part: String::new(), id: coppercraft_model::Id(7), origin: None, designator: "U1".into(), placement, footprint, params: vec![], unique_id: String::new(), locked: false };
        let b = pcb::Board { items: vec![item(5, track).into()], components: vec![part.into()], ..Default::default() };
        let mut c = BoardCache::default();
        c.update(1, &b);
        let count = c.prims.len();
        assert_eq!((c.owners[0], &c.owners[count - 2..], c.owners.len()), ((5, 0), &[(7, 1), (7, 2)][..], count));
        let shown = |lit: Lit| c.owners.iter().map(|o| lit.fade(*o, None)).filter(|a| *a == 1.0).count();
        assert_eq!(shown(None.into()), count, "nothing lit: all as it is");
        assert_eq!(shown(Some(pcb::NetId(3)).into()), 0);
        for (ids, lit) in [(vec![(5, 0)], 1), (vec![(7, 2)], 1), (vec![(7, 0)], 2), (vec![], 0)] {
            assert_eq!(shown(Lit { net: None, ids: Some(&ids.into_iter().collect()), rest: 0.1 }), lit);
        }
    }

    #[test]
    fn the_board_cache_culls_to_the_view_and_rebuilds_on_a_new_key() {
        let track = |x: i64| pcb::Item { id: coppercraft_model::Id(x as u64), origin: None, net: None, kind: pcb::Kind::Track { layer: pcb::Layer::Copper(0), a: pt(x, 0), b: pt(x + 1_000_000, 0), width: 200_000 } };
        let mut b = pcb::Board { items: vec![track(0), track(50_000_000)].into_iter().map(Into::into).collect(), ..Default::default() };
        let mut c = BoardCache::default();
        c.update(1, &b);
        let near = coppercraft_model::geom::Rect::new(pt(-1_000_000, -1_000_000), pt(2_000_000, 1_000_000));
        assert_eq!(c.cull(near), vec![0]);
        assert_eq!(c.cull(near.union(coppercraft_model::geom::Rect::new(pt(50_500_000, 0), pt(50_500_000, 0)))), vec![0, 1]);
        // The same key keeps the old drawing; a new key (an edit) picks up the change.
        b.items.push(track(1_500_000).into());
        c.update(1, &b);
        assert_eq!(c.cull(near).len(), 1);
        c.update(2, &b);
        assert_eq!(c.cull(near), vec![0, 2]);
    }

    #[test]
    fn the_sheet_cache_rebuilds_on_a_new_key_and_boxes_cover_what_is_drawn() {
        let wire = |id: u64, x: i64| sch::Item { id: coppercraft_model::Id(id), origin: None, style: Default::default(), kind: sch::Kind::Wire { points: vec![pt(x, 0), pt(x + 10_000_000, 0)], style: Default::default() } };
        let tee = sch::Item { id: coppercraft_model::Id(3), origin: None, style: Default::default(), kind: sch::Kind::Wire { points: vec![pt(5_000_000, 0), pt(5_000_000, 5_000_000)], style: Default::default() } };
        let mut project = coppercraft_model::Project {
            sheets: vec![sheet_of(vec![wire(1, 0), wire(2, 500_000_000)]).into()],
            ..Default::default()
        };
        let mut c = SheetCache::default();
        assert!(c.update(1, &project, 0, None, None));
        assert!(c.junctions.is_empty());
        let near = coppercraft_model::geom::Rect::new(pt(-1_000_000, -1_000_000), pt(12_000_000, 1_000_000));
        let shown: Vec<bool> = c.boxes.iter().map(|b| b.is_none_or(|b| b.intersects(&near))).collect();
        assert_eq!(shown, vec![true, false], "the far wire is culled");
        // The same key keeps the old work; a new key (an edit) picks up the tee and its dot.
        project.sheets[0].items.push(tee.into());
        assert!(!c.update(1, &project, 0, None, None));
        assert!(c.update(2, &project, 0, None, None));
        assert_eq!(c.junctions, vec![pt(5_000_000, 0)]);
        assert_eq!(c.boxes.len(), 3);
    }

    #[test]
    fn copper_under_the_cursor_reports_its_net() {
        let mut b = pcb::Board { nets: vec![pcb::Net { name: "VIN".into() }], ..Default::default() };
        let vin = b.net("VIN");
        let track = pcb::Kind::Track { layer: pcb::Layer::Copper(0), a: pt(0, 0), b: pt(10_000_000, 0), width: 250_000 };
        let via = pcb::Kind::Via(pcb::Via { at: pt(0, 5_000_000), diameter: 600_000, hole: 300_000, from: pcb::Layer::Copper(0), to: pcb::Layer::Copper(1), mask: Default::default() });
        b.items.push(pcb::Item { id: coppercraft_model::Id(1), origin: None, net: vin, kind: track }.into());
        b.items.push(pcb::Item { id: coppercraft_model::Id(2), origin: None, net: None, kind: via }.into());
        let mut cache = BoardPickCache::default();
        cache.update(0, 0, &b);
        assert_eq!(cache.copper_at(&b, pt(5_000_000, 100_000), 0, &|_| Some(0)), Some(vin));
        assert_eq!(cache.copper_at(&b, pt(0, 5_200_000), 0, &|_| Some(0)), Some(None));
        assert_eq!(cache.copper_at(&b, pt(5_000_000, 2_000_000), 0, &|_| Some(0)), None);
        // Track ends and the via are places a route may start, each with its net.
        let a = anchors(&b, &|_| true, &|_| true);
        assert!(a.contains(&(pt(10_000_000, 0), 125_000, vin)) && a.contains(&(pt(0, 5_000_000), 300_000, None)));
    }
    #[test]
    fn turned_fills_are_drawn_and_boxed_turned() {
        let mm = 1_000_000;
        let kind = pcb::Kind::Fill { layer: pcb::Layer::Copper(0), a: pt(-mm, -mm), b: pt(mm, mm), angle: 0.0 };
        let footprint = pcb::Footprint { name: "F".into(), items: vec![pcb::Item { id: coppercraft_model::Id(1), origin: None, net: None, kind }], ..Default::default() };
        let part = pcb::Component { part: Default::default(), id: coppercraft_model::Id(2), origin: None, designator: "U1".into(), placement: coppercraft_model::geom::BoardPlacement { at: pt(0, 0), rotation: 45.0, mirror: false }, footprint, params: vec![], unique_id: String::new(), locked: false };
        let b = pcb::Board { components: vec![part.into()], ..Default::default() };
        let (_, fill, _) = primitives(&b, true).pop().unwrap();
        // Turned 45 degrees, the 2 mm square reaches root two millimetres along each axis.
        let half = 1_414_214;
        let r = bounds(&fill, None);
        assert!((r.max.x - half).abs() <= 2 && (r.max.y - half).abs() <= 2, "{r:?}");
        let xf = Xf { screen: Pos2::new(250.0, 250.0), centre: Pos2::ZERO, zoom: 1.0 };
        let drawn = scene(|p| {
            let mut sink = Sink::new(p);
            prim(&mut sink, &xf, &fill, None, Color32::WHITE, 1.0);
            sink.flush(p);
        });
        let [Shape::Path(path)] = &drawn[..] else { panic!("{drawn:?}") };
        assert_eq!(path.points.len(), 4);
        assert!(path.points.iter().any(|q| (q.x - xf.p(pt(0, 0)).x).abs() < 0.01), "no corner above the centre: {:?}", path.points);
        let mut free = pcb::Board::default();
        free.items = vec![pcb::Item { id: coppercraft_model::Id(3), origin: None, net: None, kind: fill }.into()].into();
        assert_eq!(board_item_box(&free, 3), Some(r));
    }

    #[test]
    fn the_text_hit_box_is_the_gerber_extent() {
        // Free text at several angles, mirrored or not: the app's hit and selection box is the
        // stroke extent the Gerber plots, grown by half the stroke, never the old centred guess.
        for (angle, mirror) in [(0.0, false), (90.0, false), (180.0, false), (270.0, true), (30.0, true)] {
            let t = pcb::Text { layer: pcb::Layer::TopOverlay, at: pt(5_000_000, 2_000_000), text: "R12".into(), height: 1_000_000, stroke: 150_000, angle, mirror, font: Default::default(), text_box: None };
            let g: coppercraft_model::geom::Rect = coppercraft_gerber::font::board_text(&t).into_iter().flat_map(|(a, b)| [a, b]).collect();
            let want = g.inflate(75_001);
            assert_eq!(text_box(&t), want, "{angle} {mirror}");
            assert_eq!(bounds(&pcb::Kind::Text(t.clone()), None), want);
            let b = pcb::Board { items: vec![pcb::Item { id: coppercraft_model::Id(7), origin: None, net: None, kind: pcb::Kind::Text(t) }].into_iter().map(Into::into).collect(), ..Default::default() };
            assert_eq!(board_item_box(&b, 7), Some(want));
        }
        let t = pcb::Text { layer: pcb::Layer::TopOverlay, at: pt(0, 0), text: "R12".into(), height: 600_000, stroke: 0, angle: 0.0, mirror: false, font: Default::default(), text_box: None };
        // It starts at the anchor and is one glyph height tall; three glyphs run past two cells.
        let r = text_box(&t);
        assert_eq!((r.min, r.max.y), (pt(-1, -1), 600_001));
        assert!((1_300_000..=1_800_000).contains(&r.max.x), "{r:?}");
    }

    /// A title block drawn on the sheet shows its values, as the exports do (#888).
    #[test]
    fn sheet_text_shows_the_parameter_it_names() {
        let xf = Xf { screen: Pos2::new(200.0, 200.0), centre: Pos2::ZERO, zoom: 1.0 };
        let t = sch::Text { at: pt(0, 0), text: "=project_title".into(), size: 10, angle: 0.0, justify: Default::default(), font: Default::default() };
        for kind in [sch::Kind::Text(t.clone()), sch::Kind::Shape(sch::Shape::Text(t))] {
            let sheet = sch::Sheet {
                params: vec![coppercraft_model::Param { name: "Project_Title".into(), value: "Clock".into() }],
                items: vec![sch::Item { id: coppercraft_model::Id(1), origin: None, style: Default::default(), kind }.into()],
                ..Default::default()
            };
            let cache = SheetCache::default();
            let words: String = scene(|p| sheet_cached(p, &xf, &cache, &sheet)).iter().filter_map(|s| if let Shape::Text(t) = s { Some(t.galley.text().to_string()) } else { None }).collect();
            assert_eq!(words, "Clock");
        }
    }

    #[test]
    fn a_notes_author_is_not_drawn_on_the_canvas() {
        let xf = Xf { screen: Pos2::new(200.0, 200.0), centre: Pos2::new(0.0, 0.0), zoom: 1.0 };
        let note = |author: &str| sch::TextFrame { a: pt(0, 0), b: pt(30_480_000, 20_320_000), text: "Check this".into(), size: 2_032_000, border: false, fill: false, note: true, author: author.into(), font: Default::default(), color: None, style: Default::default() };
        let texts = |f: &sch::TextFrame| scene(|p| text_frame(p, &xf, f)).iter().filter(|s| matches!(s, Shape::Text(_))).count();
        assert_eq!(texts(&note("DR")), texts(&note("")), "the author adds no text");
        assert!(texts(&note("")) > 0);
    }

    /// Text frames: the underline runs under the words, from their first letter to their last.
    #[test]
    fn a_text_frames_underline_is_below_the_words_it_was_drawn_with() {
        let frame: sch::TextFrame = serde_json::from_value(serde_json::json!({"a": [0, 0], "b": [40_000_000, 20_000_000], "text": "Underlined", "size": 2_540_000})).unwrap();
        let xf = Xf { screen: Pos2::new(400.0, 300.0), centre: Pos2::ZERO, zoom: 1.0 };
        let mut out = egui::Context::default().run_ui(egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))), ..Default::default() }, |ui| {
            let p = ui.painter();
            let words = laid_out(p, &frame.text, xf.len(frame.size), Color32::BLACK).size();
            for ax in [0.0, 0.5, 1.0] {
                let [a, b] = underline(p, &xf, &frame, &frame.text, pt(0, 0), ax);
                let top = xf.p(pt(0, 0));
                assert!((b.x - a.x - words.x).abs() < 0.5 && (a.x - (top.x - ax as f32 * words.x)).abs() < 0.5, "as wide as the words at {ax}");
                let rise = words::rise(align((ax, 1.0))) * xf.len(frame.size);
                assert!(a.y == b.y && (a.y - top.y - words.y + rise).abs() < 0.5, "under them, not through them");
            }
        });
        out.textures_delta.clear();
    }
}
