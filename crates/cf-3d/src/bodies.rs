//! Component bodies: the part's own 3D model when one can be read, else a body generated from
//! the footprint (its body outlines, its courtyard or its pads) at a height the package suggests.

use std::sync::Arc;

use cad_mesh::Mesh;
use cad_values::Vec3;
use cf_geom::{Rect, pt};
use cf_model::pcb::{self, Component, Kind, Layer};
use solidcraft_viewport::Rgb;

use crate::geo::{self, Builder, mm};

/// Where a component's 3D model comes from.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ModelRef {
    /// A model embedded in the project (an Altium import's STEP), by its id in `Project::models`.
    Embedded(cf_model::Id),
    /// A STEP file, `${KICAD10_3DMODEL_DIR}`-style variables allowed.
    Path(String),
}

/// Finds and tessellates 3D models: `None` when the model cannot be read (or STEP reading is
/// not built in), and the body is generated instead.
pub trait Models {
    fn mesh(&self, model: &ModelRef) -> Option<Arc<Mesh>>;
}

/// No models at all: every body is generated.
pub struct NoModels;

impl Models for NoModels {
    fn mesh(&self, _: &ModelRef) -> Option<Arc<Mesh>> {
        None
    }
}

/// How a component's body was made.
#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    /// From its 3D model.
    Model(ModelRef),
    /// Extruded from the footprint's body outlines, courtyard or pads.
    Generated { from: &'static str },
}

/// One component in 3D: what it is made of, how tall it stands and its mesh pieces in colour.
pub struct Body3d {
    pub designator: String,
    pub source: Source,
    /// Height above the board surface, mm.
    pub height: f64,
    pub bottom: bool,
    pub pieces: Vec<(Rgb, Mesh)>,
}

const PLASTIC: Rgb = Rgb(38, 38, 42);
const CERAMIC: Rgb = Rgb(196, 168, 122);
const RESISTOR: Rgb = Rgb(30, 30, 32);
const METAL: Rgb = Rgb(200, 202, 206);
const TIN: Rgb = Rgb(214, 214, 218);
const GOLD: Rgb = Rgb(222, 184, 92);
const LED: Rgb = Rgb(236, 240, 228);
const BUTTON: Rgb = Rgb(70, 70, 76);

/// The model a component refers to: an embedded one on its footprint's bodies, else a KiCad
/// stock model for a KiCad-named chip footprint.
pub fn model_of(c: &Component) -> Option<(ModelRef, Option<&pcb::Body>)> {
    if let Some(b) = c.footprint.bodies.iter().find(|b| b.model.is_some()) {
        return Some((ModelRef::Embedded(b.model?), Some(b)));
    }
    let p = cf_model::param(&c.params, "3D Model").or_else(|| cf_model::param(&c.params, "Model3D")).map(str::to_string);
    p.or_else(|| cf_kicad::models::model_path(&c.footprint.name)).map(|p| (ModelRef::Path(p), None))
}

/// A package's body height in mm from the component's `Height` parameter, else its footprint
/// name, else 1 mm for surface mount and 5 mm through hole.
pub fn default_height(c: &Component) -> f64 {
    if let Some(h) = cf_model::param(&c.params, "Height").and_then(length_mm) {
        return h;
    }
    let n = c.footprint.name.to_ascii_uppercase();
    let has = |s: &str| n.contains(s);
    let th = c.footprint.items.iter().any(|i| matches!(&i.kind, Kind::Pad(p) if p.hole.is_some()));
    for (code, h) in [("0201", 0.3), ("0402", 0.35), ("0603", 0.5), ("0805", 0.6), ("1206", 0.65), ("1210", 0.65), ("2010", 0.65), ("2512", 0.65)] {
        if has(code) && !th {
            return h;
        }
    }
    if has("SOT-223") {
        1.7
    } else if has("SOT-23") || has("SOT23") || has("SC-70") || has("SOT-363") {
        1.1
    } else if has("TSSOP") || has("MSOP") || has("SSOP") {
        1.1
    } else if has("SOIC") || has("SO-") {
        1.75
    } else if has("QFN") || has("DFN") {
        0.9
    } else if has("QFP") {
        1.6
    } else if has("USB_C") || has("USB-C") || has("TYPE-C") {
        3.2
    } else if has("USB") {
        3.5
    } else if has("SW_PUSH") || has("TACT") {
        4.3
    } else if has("HEADER") || has("PINHEADER") || has("PIN_HEADER") || has("HDR") {
        8.5
    } else if th {
        5.0
    } else {
        1.0
    }
}

/// `"1.2mm"`, `"1.2"` (mm) or `"50mil"` in millimetres.
fn length_mm(s: &str) -> Option<f64> {
    let s = s.trim().to_ascii_lowercase();
    if let Some(v) = s.strip_suffix("mil") {
        return v.trim().parse::<f64>().ok().map(|v| v * 0.0254);
    }
    s.trim_end_matches("mm").trim().parse().ok().filter(|v: &f64| *v > 0.0 && *v < 100.0)
}

/// A footprint-frame point and height to board space: the component's turn and side, `base` the
/// board face it stands on and `bottom` whether it hangs below.
pub struct Frame {
    pl: cf_geom::Placement,
    base: f64,
    bottom: bool,
}

impl Frame {
    pub fn new(c: &Component, top: f64, bottom_face: f64) -> Frame {
        let bottom = c.placement.mirror;
        Frame { pl: c.placement.xf(), base: if bottom { bottom_face } else { top }, bottom }
    }
    /// A footprint-frame point (mm) at height `h` above the board face.
    pub fn p(&self, v: Vec3) -> Vec3 {
        let q = self.pl.apply(pt((v.x * 1e6).round() as i64, (v.y * 1e6).round() as i64));
        let x = (q.x as f64) / 1e6;
        let y = (q.y as f64) / 1e6;
        Vec3::new(x, y, if self.bottom { self.base - v.z } else { self.base + v.z })
    }
    /// A footprint-frame direction to board space (exact, no rounding).
    pub fn n(&self, v: Vec3) -> Vec3 {
        let (vx, vy) = if self.pl.mirror { (-v.x, v.y) } else { (v.x, v.y) };
        let (s, c) = self.pl.rotation.to_radians().sin_cos();
        Vec3::new(vx * c - vy * s, vx * s + vy * c, if self.bottom { -v.z } else { v.z })
    }
    /// Whether mapping flips handedness (bottom side): triangles turn over.
    pub fn flips(&self) -> bool {
        self.bottom
    }
}

/// Footprint-local pads (the footprint's own frame, nm).
fn pads(c: &Component) -> Vec<&pcb::Pad> {
    c.footprint.items.iter().filter_map(|i| match &i.kind {
        Kind::Pad(p) => Some(p),
        _ => None,
    }).collect()
}

fn pad_box(p: &pcb::Pad) -> Rect {
    cf_render::pad_outline(p.at, p.angle, p.shape, p.size).into_iter().collect()
}

/// The courtyard's extent in the footprint frame (Mechanical 15), if drawn.
fn courtyard(c: &Component) -> Rect {
    let mut r = Rect::EMPTY;
    for i in &c.footprint.items {
        match &i.kind {
            Kind::Track { layer, a, b, .. } if *layer == Layer::COURTYARD => {
                r.add(*a);
                r.add(*b);
            }
            Kind::Arc { layer, arc, .. } if *layer == Layer::COURTYARD => arc.flatten(10_000).into_iter().for_each(|p| r.add(p)),
            Kind::Region { layer, polygon, .. } if *layer == Layer::COURTYARD => polygon.outline.iter().for_each(|p| r.add(*p)),
            _ => {}
        }
    }
    r
}

fn rect_mm(r: Rect, shrink: f64) -> (f64, f64, f64, f64) {
    let (x0, y0, x1, y1) = (mm(r.min.x) + shrink, mm(r.min.y) + shrink, mm(r.max.x) - shrink, mm(r.max.y) - shrink);
    if x1 - x0 < 0.1 || y1 - y0 < 0.1 {
        let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        return (cx - 0.25, cy - 0.25, cx + 0.25, cy + 0.25);
    }
    (x0, y0, x1, y1)
}

/// Pieces in the footprint frame, then mapped to the board.
struct Local {
    pieces: Vec<(Rgb, Builder)>,
}

impl Local {
    fn piece(&mut self, col: Rgb) -> &mut Builder {
        if let Some(i) = self.pieces.iter().position(|(c, _)| *c == col) {
            return &mut self.pieces[i].1;
        }
        self.pieces.push((col, Builder::default()));
        &mut self.pieces.last_mut().expect("just pushed").1
    }
    fn cuboid(&mut self, col: Rgb, x0: f64, y0: f64, z0: f64, x1: f64, y1: f64, z1: f64) {
        self.piece(col).cuboid(Vec3::new(x0.min(x1), y0.min(y1), z0), Vec3::new(x0.max(x1), y0.max(y1), z1));
    }
}

/// The generated body of a component in its footprint frame, mm, z up from the board face.
fn generate(c: &Component, h: f64) -> (Local, &'static str) {
    let mut l = Local { pieces: vec![] };
    let ps = pads(c);
    let name = c.footprint.name.to_ascii_uppercase();
    // Footprint body outlines (Altium 3D bodies without a model).
    let outlines: Vec<&pcb::Body> = c.footprint.bodies.iter().filter(|b| b.outline.len() > 2).collect();
    if !outlines.is_empty() {
        for b in outlines {
            let mut cs = vec![];
            geo::polygon(&b.outline, &[], &mut cs);
            let colour = cf_model::param(&b.params, "BODYCOLOR3D").and_then(altium_colour).unwrap_or(PLASTIC);
            let top = if b.height > 0 { mm(b.height) } else { h };
            l.piece(colour).prism(&geo::union(&cs), mm(b.standoff), top.max(mm(b.standoff) + 0.05));
        }
        return (l, "body outline");
    }
    let smd: Vec<&&pcb::Pad> = ps.iter().filter(|p| p.hole.is_none()).collect();
    // A two-terminal chip: a body between the pads with metal end caps.
    if ps.len() == 2 && smd.len() == 2 && ps[0].name != ps[1].name {
        let (a, b) = (ps[0].at, ps[1].at);
        let (dx, dy) = (mm(b.x - a.x), mm(b.y - a.y));
        let span = dx.hypot(dy);
        if span > 0.05 {
            let along_x = dx.abs() >= dy.abs();
            let pw = if along_x { mm(ps[0].size.y.min(ps[0].size.x.max(ps[0].size.y))) } else { mm(ps[0].size.x) };
            let pw = if along_x { pw.min(mm(pad_box(ps[0]).height())) } else { pw.min(mm(pad_box(ps[0]).width())) };
            let (len, wid) = (span * 1.03, pw * 0.85);
            let (cx, cy) = (mm(a.x + b.x) / 2.0, mm(a.y + b.y) / 2.0);
            let cap = (len * 0.2).min(0.5);
            let (hl, hw) = (len / 2.0, wid / 2.0);
            let led = name.starts_with("LED");
            let body = if led { LED } else if name.starts_with("R_") { RESISTOR } else { CERAMIC };
            let mut boxes = |col: Rgb, u0: f64, u1: f64, z1: f64| {
                if along_x {
                    l.cuboid(col, cx + u0, cy - hw, 0.0, cx + u1, cy + hw, z1);
                } else {
                    l.cuboid(col, cx - hw, cy + u0, 0.0, cx + hw, cy + u1, z1);
                }
            };
            boxes(TIN, -hl, -hl + cap, h);
            boxes(body, -hl + cap, hl - cap, if led { h * 0.6 } else { h * 0.98 });
            boxes(TIN, hl - cap, hl, h);
            if led {
                // A clear dome over a body: a lens block above the middle.
                boxes(Rgb(250, 250, 236), -hl + cap, hl - cap, h);
            }
            return (l, "pads");
        }
    }
    let court = courtyard(c);
    let pad_ext: Rect = ps.iter().flat_map(|p| [pad_box(p).min, pad_box(p).max]).collect();
    let th: Vec<&&pcb::Pad> = ps.iter().filter(|p| p.hole.is_some()).collect();
    let header = ["HEADER", "PINHEADER", "PIN_HEADER", "HDR"].iter().any(|s| name.contains(s));
    if header && !th.is_empty() {
        // A pin header: a plastic strip 2.5 mm tall with square gold posts up to the height.
        let ext = if court.is_empty() { pad_ext } else { court };
        let (x0, y0, x1, y1) = rect_mm(ext, 0.2);
        l.cuboid(PLASTIC, x0, y0, 0.0, x1, y1, 2.5_f64.min(h));
        for p in &th {
            let (x, y) = (mm(p.at.x), mm(p.at.y));
            l.cuboid(GOLD, x - 0.32, y - 0.32, -3.0, x + 0.32, y + 0.32, h);
        }
        return (l, "header");
    }
    let (ext, from, shrink) = if !court.is_empty() { (court, "courtyard", 0.25) } else { (pad_ext, "pads", 0.0) };
    if ext.is_empty() {
        let (x, y) = (0.0, 0.0);
        l.cuboid(PLASTIC, x - 0.5, y - 0.5, 0.0, x + 0.5, y + 0.5, h);
        return (l, "origin");
    }
    let (mut x0, mut y0, mut x1, mut y1) = rect_mm(ext, shrink);
    // Packages with gull-wing or J leads: the moulded body sits inside the leads' row, and the
    // leads are drawn as tin feet over the pads.
    let leaded = smd.len() >= 3 && th.is_empty() && !name.contains("USB") && !name.contains("SW");
    if leaded {
        let pe = pad_ext;
        let (w, hgt) = (mm(pe.width()), mm(pe.height()));
        let inner: Rect = smd.iter().map(|p| p.at).collect();
        // The leads run out along the axis where pad centres spread less across the body.
        let (iw, ih) = (mm(inner.width()), mm(inner.height()));
        let (cx, cy) = (mm(pe.min.x + pe.max.x) / 2.0, mm(pe.min.y + pe.max.y) / 2.0);
        if ih >= iw * 0.98 && iw > 0.0 {
            // Rows left and right: the body between them.
            let half = (iw / 2.0 - 0.35).max(0.4);
            (x0, x1, y0, y1) = (cx - half, cx + half, cy - hgt / 2.0 + 0.05, cy + hgt / 2.0 - 0.05);
        } else if ih > 0.0 {
            let half = (ih / 2.0 - 0.35).max(0.4);
            (x0, x1, y0, y1) = (cx - w / 2.0 + 0.05, cx + w / 2.0 - 0.05, cy - half, cy + half);
        }
        if name.contains("QFN") || name.contains("DFN") || name.contains("QFP") {
            (x0, y0, x1, y1) = rect_mm(if court.is_empty() { pe } else { court }, if court.is_empty() { 0.0 } else { 0.35 });
        }
        for p in &smd {
            let b = pad_box(p);
            let (px0, py0, px1, py1) = rect_mm(b, 0.05);
            l.cuboid(TIN, px0, py0, 0.0, px1, py1, 0.15);
        }
        l.cuboid(PLASTIC, x0, y0, 0.05, x1, y1, h);
        return (l, from);
    }
    let usb = name.contains("USB");
    let sw = name.contains("SW_PUSH") || name.contains("TACT");
    if usb {
        // A metal shell over the pads' rows, open at the board edge side it faces.
        l.cuboid(METAL, x0, y0, 0.0, x1, y1, h);
        l.cuboid(Rgb(20, 20, 22), x0 + 0.3, y1 - 0.01, 0.4, x1 - 0.3, y1 + 0.01, h - 0.4);
    } else if sw {
        l.cuboid(METAL, x0, y0, 0.0, x1, y1, h * 0.8);
        let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        let r = ((x1 - x0).min(y1 - y0) * 0.3).max(0.5);
        l.cuboid(BUTTON, cx - r, cy - r, h * 0.8, cx + r, cy + r, h);
    } else {
        l.cuboid(PLASTIC, x0, y0, 0.0, x1, y1, h);
    }
    for p in &th {
        let (x, y) = (mm(p.at.x), mm(p.at.y));
        let r = p.hole.as_ref().map_or(0.3, |hl| mm(hl.diameter) * 0.35);
        l.cuboid(TIN, x - r, y - r, -1.5, x + r, y + r, 0.2);
    }
    (l, from)
}

/// Altium's BODYCOLOR3D, a decimal BGR integer.
fn altium_colour(s: &str) -> Option<Rgb> {
    let v: u32 = s.trim().parse().ok()?;
    Some(Rgb((v & 0xFF) as u8, ((v >> 8) & 0xFF) as u8, ((v >> 16) & 0xFF) as u8))
}

/// A model's placement in the footprint frame (mm): Altium's model rotation about X, Y and Z,
/// then the turn on the board, then the offset and height above the layer.
fn model_xf(body: Option<&pcb::Body>) -> impl Fn(Vec3) -> Vec3 + Clone {
    let pl = body.and_then(|b| b.placement).unwrap_or_default();
    let standoff = body.map_or(0.0, |b| mm(b.standoff));
    let [rx, ry, rz] = pl.rotation.map(f64::to_radians);
    let a = pl.angle.to_radians();
    let (ox, oy, dz) = (mm(pl.offset.x), mm(pl.offset.y), mm(pl.dz) + standoff);
    move |v: Vec3| {
        let (s, c) = rx.sin_cos();
        let v = Vec3::new(v.x, v.y * c - v.z * s, v.y * s + v.z * c);
        let (s, c) = ry.sin_cos();
        let v = Vec3::new(v.x * c + v.z * s, v.y, -v.x * s + v.z * c);
        let (s, c) = (rz + a).sin_cos();
        let v = Vec3::new(v.x * c - v.y * s, v.x * s + v.y * c, v.z);
        Vec3::new(v.x + ox, v.y + oy, v.z + dz)
    }
}

/// A component's body in board space (mm).
pub fn body(c: &Component, frame: &Frame, models: &dyn Models) -> Body3d {
    let h = default_height(c);
    let colour = if c.footprint.name.to_ascii_uppercase().starts_with("R_") { RESISTOR } else { PLASTIC };
    if let Some((r, b)) = model_of(c)
        && let Some(m) = models.mesh(&r)
    {
        let xf = model_xf(b);
        let turn = {
            let pl = b.and_then(|b| b.placement).unwrap_or_default();
            let [rx, ry, rz] = pl.rotation.map(f64::to_radians);
            let a = pl.angle.to_radians();
            move |v: Vec3| {
                let (s, c) = rx.sin_cos();
                let v = Vec3::new(v.x, v.y * c - v.z * s, v.y * s + v.z * c);
                let (s, c) = ry.sin_cos();
                let v = Vec3::new(v.x * c + v.z * s, v.y, -v.x * s + v.z * c);
                let (s, c) = (rz + a).sin_cos();
                Vec3::new(v.x * c - v.y * s, v.x * s + v.y * c, v.z)
            }
        };
        let mut out = Builder::default();
        out.append(&m, |p| frame.p(xf(p)), |n| frame.n(turn(n)), frame.flips());
        let height = m.positions.iter().map(|p| xf(*p).z).fold(0.0_f64, f64::max);
        let col = model_colour(b).unwrap_or(colour);
        return Body3d { designator: c.designator.clone(), source: Source::Model(r), height, bottom: frame.bottom, pieces: vec![(col, out.mesh)] };
    }
    let (local, from) = generate(c, h);
    let pieces = local.pieces.into_iter().map(|(col, b)| {
        let mut out = Builder::default();
        out.append(&b.mesh, |p| frame.p(p), |n| frame.n(n), frame.flips());
        (col, out.mesh)
    }).collect();
    Body3d { designator: c.designator.clone(), source: Source::Generated { from }, height: h, bottom: frame.bottom, pieces }
}

fn model_colour(b: Option<&pcb::Body>) -> Option<Rgb> {
    b.and_then(|b| cf_model::param(&b.params, "BODYCOLOR3D")).and_then(altium_colour)
}
