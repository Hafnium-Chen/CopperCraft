//! Design > Make Part: a dialog that builds a part that is not in the library. The form is turned
//! into `library.create_part` params every frame, so the symbol and footprint previews and the
//! error line always show what Create would do.

use super::Shell;
use crate::view::{self, Xf};
use coppercraft_model::geom::{Placement, Point};
use coppercraft_model::{pcb, sch};
use coppercraft_parts::generate::GENERATORS;
use egui::{Color32, Pos2, Rect, Sense, Stroke, TextEdit, Ui, pos2, vec2};
use serde_json::{Value, json};

/// The footprint choices: first the IPC-7351B kinds that take the datasheet's package numbers
/// (`ipc::KINDS`), then the quick generators (`GENERATORS`). Name, help, and whether it is IPC.
fn choice(i: usize) -> (&'static str, &'static str, bool) {
    let n = coppercraft_parts::ipc::KINDS.len();
    if i < n { (coppercraft_parts::ipc::KINDS[i].0, coppercraft_parts::ipc::KINDS[i].1, true) } else { (GENERATORS[i - n].0, GENERATORS[i - n].1, false) }
}

fn choices() -> usize {
    coppercraft_parts::ipc::KINDS.len() + GENERATORS.len()
}

/// The choice an IPC kind name is at.
fn ipc_choice(kind: &str) -> Option<usize> {
    coppercraft_parts::ipc::KINDS.iter().position(|k| k.0 == kind)
}

/// A form value as the generators read it: a range, a number, or text such as a chip size code.
fn dim_value(t: &str) -> Value {
    if t.contains(',') {
        let nums: Vec<f64> = t.split(',').filter_map(|x| x.trim().parse().ok()).collect();
        if nums.len() == t.split(',').count() {
            return json!(nums);
        }
    }
    // A chip size code such as 0603 stays text.
    if t.len() > 1 && t.starts_with('0') && !t.contains('.') {
        return json!(t);
    }
    if let Ok(n) = t.parse::<i64>() {
        return json!(n);
    }
    t.parse::<f64>().map(|n| json!(n)).unwrap_or_else(|_| json!(t))
}

/// A generator's example value as form text: [0.3, 0.5] reads "0.3, 0.5".
fn dim_text(v: &Value) -> String {
    match v {
        Value::Array(a) => a.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(", "),
        Value::String(x) => x.clone(),
        Value::Null => String::new(),
        x => x.to_string(),
    }
}

pub(super) const EP_FIELDS: [(&str, &str); 2] = [
    ("ep_w", "Exposed pad W (D2)"),
    ("ep_h", "Exposed pad H (E2)"),
];

pub(super) fn ep_axis_text(ep: Option<&Value>, axis: usize) -> String {
    ep.and_then(|v| v.get(axis)).map(dim_text).unwrap_or_default()
}

/// The generators take nominal [width, height] in mm. Each form field accepts one
/// dimension or its tolerance range. Invalid or incomplete input reaches generator validation.
pub(super) fn exposed_pad(width: &str, height: &str) -> Option<Value> {
    if width.trim().is_empty() && height.trim().is_empty() {
        return None;
    }
    let nominal = |text: &str| -> Value {
        let numbers = text.split(',').map(|s| s.trim().parse::<f64>().ok()).collect::<Vec<_>>();
        let valid = |v: f64| v.is_finite() && v > 0.0;
        match numbers.as_slice() {
            [Some(v)] if valid(*v) => json!(v),
            [Some(lo), Some(hi)] if valid(*lo) && valid(*hi) && lo <= hi => json!(lo.midpoint(*hi)),
            _ => Value::Null,
        }
    };
    Some(Value::Array(vec![nominal(width), nominal(height)]))
}

/// The fields a choice shows: key, label, default. IPC kinds show their dims and a density level.
fn fields_of(i: usize) -> Vec<(&'static str, String, String)> {
    let (name, _, ipc) = choice(i);
    if !ipc {
        return gen_fields(name).iter().map(|(k, l, d)| (*k, (*l).to_string(), (*d).to_string())).collect();
    }
    let ex: Value = coppercraft_parts::ipc::KINDS.iter().find(|k| k.0 == name).and_then(|k| serde_json::from_str(k.2).ok()).unwrap_or_default();
    let mut v = Vec::new();
    for &key in coppercraft_parts::ipc::fields(name) {
        if key == "ep" {
            v.extend(EP_FIELDS.iter().enumerate().map(|(axis, &(key, label))| {
                (key, label.into(), ep_axis_text(ex.get("ep"), axis))
            }));
        } else {
            v.push((key, key.replace('_', " "), ex.get(key).map(dim_text).unwrap_or_default()));
        }
    }
    v.push(("density", "density".into(), "B".into()));
    v
}

/// Quick generator fields: key, label, default.
fn gen_fields(g: &str) -> &'static [(&'static str, &'static str, &'static str)] {
    match g {
        "soic" | "tssop" | "sot23" => &[("pins", "Pins", "8")],
        "jst_ph" => &[("pins", "Pins", "2")],
        "chip" => &[("size", "Size", "0603")],
        "pin_header" => &[("rows", "Rows", "1"), ("cols", "Pins per row", "4")],
        "qfn" => &[("pins", "Pins", "16"), ("pitch", "Pitch mm", "0.5"), ("body", "Body mm", "3"), ("ep_w", "Exposed pad W (D2)", ""), ("ep_h", "Exposed pad H (E2)", "")],
        "dfn" => &[("pins", "Pins", "8"), ("pitch", "Pitch mm", "0.5"), ("body_w", "Body W mm", "3"), ("body_h", "Body H mm", "3"), ("ep_w", "Exposed pad W (D2)", ""), ("ep_h", "Exposed pad H (E2)", "")],
        "qfp" => &[("pins", "Pins", "44"), ("pitch", "Pitch mm", "0.8"), ("body", "Body mm", "10"), ("lead_span", "Lead span mm", "")],
        _ => &[],
    }
}

const PIN_HEADER: &str = "number, name, type, side\n";

pub struct Wizard {
    pub open: bool,
    mpn: String,
    manufacturer: String,
    description: String,
    value: String,
    prefix: String,
    datasheet: String,
    params: String,
    pins: String,
    generator: usize,
    vals: std::collections::HashMap<String, String>,
    /// The pin count field follows the pin table until it is edited by hand.
    pins_auto: bool,
    status: Option<String>,
    /// A running MPN lookup (Look Up), and what the last one found.
    look: Option<std::sync::mpsc::Receiver<Result<(), String>>>,
    look_asked: String,
    look_note: Option<String>,
    /// Where Create puts the part: "" for the project's own library, or a pinned library's name
    /// (`file` picks its .cclib when it pins a folder); `share` commits and pushes it after.
    library: String,
    file: String,
    share: bool,
    /// More parts to make after this one (dev hook).
    pub queue: Vec<Value>,
}

impl Default for Wizard {
    fn default() -> Self {
        let mut w = Wizard {
            open: false,
            mpn: String::new(),
            manufacturer: String::new(),
            description: String::new(),
            value: String::new(),
            prefix: "U".into(),
            datasheet: String::new(),
            params: String::new(),
            pins: PIN_HEADER.into(),
            generator: ipc_choice("soic").unwrap_or(0),
            vals: Default::default(),
            pins_auto: true,
            status: None,
            look: None,
            look_asked: String::new(),
            look_note: None,
            library: String::new(),
            file: String::new(),
            share: true,
            queue: vec![],
        };
        w.reset_vals();
        w
    }
}

impl Wizard {
    fn generator_name(&self) -> &'static str {
        choice(self.generator).0
    }
    fn is_ipc(&self) -> bool {
        choice(self.generator).2
    }
    fn reset_vals(&mut self) {
        self.vals.clear();
        for (k, _, d) in fields_of(self.generator) {
            self.vals.insert(k.into(), d);
        }
        self.pins_auto = true;
    }

    /// Fill the form from a supplier search hit (part.search.supplier): maker, description,
    /// datasheet and LCSC number, and the footprint kind, pin count and body its package names.
    /// Fields already typed are kept, except the footprint, which follows the package.
    pub fn fill_from_hit(&mut self, hit: &Value) {
        let s = |k: &str| hit.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
        for (field, key) in [(&mut self.manufacturer, "manufacturer"), (&mut self.description, "description"), (&mut self.datasheet, "datasheet")] {
            if field.trim().is_empty() {
                *field = s(key);
            }
        }
        if !s("mpn").is_empty() {
            self.mpn = s("mpn");
        }
        if !s("lcsc").is_empty() && !self.params.lines().any(|l| l.trim_start().to_ascii_uppercase().starts_with("LCSC")) {
            if !self.params.is_empty() && !self.params.ends_with('\n') {
                self.params.push('\n');
            }
            self.params += &format!("LCSC = {}\n", s("lcsc"));
        }
        let package = s("package");
        let mut note = format!("Found {} by {}, package {}", s("mpn"), s("manufacturer"), if package.is_empty() { "not given" } else { &package });
        if let Some(g) = coppercraft_parts::pkgname::guess(&package)
            && let Some(i) = ipc_choice(g.kind)
        {
            self.generator = i;
            self.reset_vals();
            if let Some(n) = g.pins {
                self.vals.insert("pins".into(), n.to_string());
                self.pins_auto = false;
            }
            if let Some(sz) = g.size {
                self.vals.insert("size".into(), sz);
            }
            if let Some((w, l)) = g.body {
                let keys: &[(&str, f64)] = if g.kind == "dfn" { &[("body_w", w), ("body_l", l)] } else { &[("body", w)] };
                for (k, v) in keys {
                    if self.vals.contains_key(*k) {
                        self.vals.insert((*k).into(), v.to_string());
                    }
                }
            }
            note += &format!(". Footprint set to IPC {}: enter the datasheet's [min, max] numbers before Create", g.kind);
        }
        self.look_note = Some(note);
    }

    /// Fill the form from `library.create_part` params.
    pub fn from_params(v: &Value) -> Wizard {
        let mut w = Wizard { open: true, ..Default::default() };
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        (w.mpn, w.manufacturer, w.description, w.value, w.datasheet) = (s("mpn"), s("manufacturer"), s("description"), s("value"), s("datasheet"));
        if !s("prefix").is_empty() {
            w.prefix = s("prefix");
        }
        if let Some(pins) = v.get("pins").and_then(Value::as_array) {
            for p in pins {
                let f = |k: &str| p.get(k).and_then(Value::as_str).unwrap_or("");
                w.pins += &format!("{}, {}, {}{}\n", f("number"), f("name"), f("type"), if f("side").is_empty() { String::new() } else { format!(", {}", f("side")) });
            }
        } else if let Some(t) = v.get("pins_csv").and_then(Value::as_str) {
            w.pins = t.to_string();
        }
        if let Some(fp) = v.get("footprint").filter(|f| f.is_object()) {
            if let Some(i) = fp.get("ipc").and_then(Value::as_str).and_then(ipc_choice) {
                w.generator = i;
                w.reset_vals();
                for (k, val) in fp.get("dims").and_then(Value::as_object).into_iter().flatten() {
                    if k == "ep" {
                        for (axis, &(key, _)) in EP_FIELDS.iter().enumerate() {
                            w.vals.insert(key.into(), ep_axis_text(Some(val), axis));
                        }
                    } else {
                        w.vals.insert(k.clone(), dim_text(val));
                    }
                }
                if let Some(d) = fp.get("density").and_then(Value::as_str) {
                    w.vals.insert("density".into(), d.into());
                }
                w.pins_auto = fp.get("dims").and_then(|d| d.get("pins")).is_none();
            } else if let Some(i) = fp.get("generator").and_then(Value::as_str).and_then(|g| GENERATORS.iter().position(|x| x.0 == g).map(|p| p + coppercraft_parts::ipc::KINDS.len())) {
                w.generator = i;
                w.reset_vals();
                for (k, val) in fp.as_object().into_iter().flatten() {
                    match (k.as_str(), val) {
                        ("generator", _) => {}
                        ("ep", Value::Array(a)) if a.len() == 2 => {
                            w.vals.insert("ep_w".into(), a[0].to_string());
                            w.vals.insert("ep_h".into(), a[1].to_string());
                        }
                        (_, Value::String(x)) => {
                            w.vals.insert(k.clone(), x.clone());
                        }
                        (_, x) => {
                            w.vals.insert(k.clone(), x.to_string());
                        }
                    }
                }
                w.pins_auto = !fp.get("pins").is_some();
            }
        }
        w
    }

    fn pin_rows(&self) -> usize {
        self.pins.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#') && !l.to_ascii_uppercase().starts_with("EP")).count().saturating_sub(usize::from(self.pins.lines().next().is_some_and(|l| l.trim_start().to_ascii_lowercase().starts_with("number"))))
    }

    /// The `library.create_part` params this form describes.
    pub fn params(&self) -> Value {
        let mut fp = serde_json::Map::new();
        if self.is_ipc() {
            let mut dims = serde_json::Map::new();
            for (k, _, _) in fields_of(self.generator) {
                let t = self.vals.get(k).map(|s| s.trim()).unwrap_or("");
                if !t.is_empty() && !matches!(k, "density" | "ep_w" | "ep_h") {
                    dims.insert(k.into(), dim_value(t));
                }
            }
            if let Some(ep) = self.ep() {
                dims.insert("ep".into(), ep);
            }
            fp.insert("ipc".into(), json!(self.generator_name()));
            fp.insert("dims".into(), Value::Object(dims));
            fp.insert("density".into(), json!(self.vals.get("density").map(|s| s.trim()).unwrap_or("B")));
        } else {
            self.quick_fields(&mut fp);
        }
        let params: Vec<Value> = self.params.lines().filter_map(|l| l.split_once('=')).map(|(n, v)| json!({"name": n.trim(), "value": v.trim()})).collect();
        json!({"mpn": self.mpn.trim(), "manufacturer": self.manufacturer.trim(), "description": self.description.trim(), "value": self.value.trim(), "prefix": self.prefix.trim(),
            "datasheet": self.datasheet.trim(), "params": params, "pins_csv": self.pins, "footprint": fp, "library": self.library, "file": (!self.file.trim().is_empty()).then(|| self.file.trim())})
    }

    fn quick_fields(&self, fp: &mut serde_json::Map<String, Value>) {
        fp.insert("generator".into(), json!(self.generator_name()));
        for (k, _, _) in gen_fields(self.generator_name()) {
            let t = self.vals.get(*k).map(|s| s.trim()).unwrap_or("");
            if t.is_empty() || k.starts_with("ep_") || *k == "lead_span" && t.is_empty() {
                continue;
            }
            fp.insert((*k).into(), t.parse::<f64>().map(|n| json!(n)).unwrap_or_else(|_| json!(t)));
        }
        if let Some(ep) = self.ep() {
            fp.insert("ep".into(), ep);
        }
    }

    fn ep(&self) -> Option<Value> {
        let text = |k| self.vals.get(k).map(String::as_str).unwrap_or_default();
        exposed_pad(text("ep_w"), text("ep_h"))
    }
}

/// Fit `(min, max)` in mils to `rect` and return the transform.
fn fit(rect: Rect, lo: Pos2, hi: Pos2) -> Xf {
    let (w, h) = ((hi.x - lo.x).max(50.0), (hi.y - lo.y).max(50.0));
    let zoom = ((rect.width() - 24.0) / w).min((rect.height() - 24.0) / h).clamp(0.01, 2.0);
    Xf { screen: rect.center(), centre: pos2((lo.x + hi.x) / 2.0, (lo.y + hi.y) / 2.0), zoom }
}

fn mils(p: Point) -> Pos2 {
    pos2(p.x as f32 / 25_400.0, p.y as f32 / 25_400.0)
}

fn bounds(pts: impl Iterator<Item = Pos2>) -> (Pos2, Pos2) {
    let (mut lo, mut hi) = (pos2(f32::MAX, f32::MAX), pos2(f32::MIN, f32::MIN));
    for p in pts {
        lo = pos2(lo.x.min(p.x), lo.y.min(p.y));
        hi = pos2(hi.x.max(p.x), hi.y.max(p.y));
    }
    if lo.x > hi.x { (pos2(-100.0, -100.0), pos2(100.0, 100.0)) } else { (lo, hi) }
}

fn draw_symbol(ui: &mut Ui, sym: &sch::Symbol, size: egui::Vec2) {
    let (r, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter_at(r);
    p.rect_filled(r, 4.0, Color32::from_rgb(0xfb, 0xf6, 0xe6));
    let (lo, hi) = bounds(sym.pins.iter().flat_map(|q| [mils(q.at), mils(q.hot())]).chain(sym.shapes.iter().filter_map(|s| if let sch::Shape::Rect { a, b, .. } = s { Some([mils(*a), mils(*b)]) } else { None }).flatten()));
    let xf = fit(r, lo, hi);
    view::symbol_ghost(&p, &xf, sym, &Placement::default());
    let font = egui::FontId::proportional((xf.zoom * 50.0).clamp(8.0, 13.0));
    for q in &sym.pins {
        let (dir, anchor) = match q.angle as i32 {
            0 => (vec2(1.0, 0.0), egui::Align2::LEFT_CENTER),
            180 => (vec2(-1.0, 0.0), egui::Align2::RIGHT_CENTER),
            90 => (vec2(0.0, -1.0), egui::Align2::CENTER_BOTTOM),
            _ => (vec2(0.0, 1.0), egui::Align2::CENTER_TOP),
        };
        // Name inside the body, number outside above the wire.
        p.text(xf.p(q.at) - dir * 4.0, anchor.flipped(), &q.name, font.clone(), Color32::from_rgb(0x10, 0x2a, 0x6a));
        let mid = (xf.p(q.at) + xf.p(q.hot()).to_vec2()) / 2.0;
        p.text(mid + vec2(0.0, if dir.y == 0.0 { -2.0 } else { 0.0 }), if dir.y == 0.0 { egui::Align2::CENTER_BOTTOM } else { egui::Align2::LEFT_CENTER }, &q.number, egui::FontId::proportional(font.size - 1.0), Color32::from_rgb(0x80, 0x20, 0x20));
    }
}

fn draw_footprint(ui: &mut Ui, fp: &pcb::Footprint, size: egui::Vec2) {
    let (r, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter_at(r);
    p.rect_filled(r, 4.0, Color32::from_rgb(0x12, 0x16, 0x1c));
    let pts = fp.items.iter().flat_map(|i| match &i.kind {
        pcb::Kind::Pad(a) => vec![mils(Point { x: a.at.x - a.size.x / 2, y: a.at.y - a.size.y / 2 }), mils(Point { x: a.at.x + a.size.x / 2, y: a.at.y + a.size.y / 2 })],
        pcb::Kind::Track { a, b, .. } => vec![mils(*a), mils(*b)],
        _ => vec![],
    });
    let (lo, hi) = bounds(pts);
    let xf = fit(r, lo, hi);
    view::footprint_ghost(&p, &xf, fp, &Placement::default(), "");
    let font = egui::FontId::proportional(10.0);
    let many = fp.items.len() > 40;
    for i in &fp.items {
        if let pcb::Kind::Pad(a) = &i.kind {
            let big = xf.len(a.size.x.min(a.size.y)) > 11.0;
            if big || !many {
                p.text(xf.p(a.at), egui::Align2::CENTER_CENTER, &a.name, font.clone(), Color32::WHITE);
            }
        }
    }
    p.rect_stroke(r, 4.0, Stroke::new(1.0, Color32::from_gray(60)), egui::StrokeKind::Inside);
}

impl Shell {
    /// Dev hook: open the wizard filled from the file named by COPPERCRAFT_WIZARD.
    pub(super) fn dev_wizard(&mut self) {
        let Some(v) = std::env::var("COPPERCRAFT_WIZARD").ok().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| serde_json::from_str::<Value>(&t).ok()) else { return };
        let mut list = match v {
            Value::Array(a) => a,
            one => vec![one],
        };
        if list.is_empty() {
            return;
        }
        let first = list.remove(0);
        self.wiz = Wizard::from_params(&first);
        self.wiz.queue = list;
    }

    /// Look Up: search the supplier catalogue for the MPN on a background thread.
    pub(super) fn wizard_look_start(&mut self, ctx: &egui::Context) {
        let q = self.wiz.mpn.trim().to_string();
        if q.is_empty() || self.wiz.look.is_some() {
            return;
        }
        let (dir, fixture) = (self.session.supplier_cache.clone(), self.session.supplier_fixture.clone());
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = ctx.clone();
        self.wiz.look = Some(rx);
        self.wiz.look_asked = q.clone();
        self.wiz.look_note = None;
        std::thread::spawn(move || {
            let _ = tx.send(coppercraft_engine::commands::supplier::warm(dir, fixture, &q, 10));
            ctx.request_repaint();
        });
    }

    /// Pick up a finished Look Up: the hit whose MPN matches exactly fills the form.
    fn wizard_look_poll(&mut self) {
        let Some(rx) = &self.wiz.look else { return };
        let done = match rx.try_recv() {
            Ok(r) => r,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(_) => Err("the lookup stopped unexpectedly; try again".into()),
        };
        self.wiz.look = None;
        let q = self.wiz.look_asked.clone();
        let found = done.and_then(|()| self.session.run("part.search.supplier", json!({"query": q, "limit": 10, "cache_only": true})).map_err(|e| e.to_string()));
        match found {
            Ok(r) => {
                let hits = r["results"].as_array().cloned().unwrap_or_default();
                match hits.iter().find(|h| h["mpn"].as_str().is_some_and(|m| m.eq_ignore_ascii_case(&q))) {
                    Some(h) => self.wiz.fill_from_hit(h),
                    None if hits.is_empty() => self.wiz.look_note = Some(format!("No catalogue part matches {q}")),
                    None => self.wiz.look_note = Some(format!("No exact match for {q}; close ones: {}", hits.iter().take(4).filter_map(|h| h["mpn"].as_str()).collect::<Vec<_>>().join(", "))),
                }
            }
            Err(e) => self.wiz.look_note = Some(format!("Look Up failed: {e}")),
        }
    }

    pub(super) fn open_part_wizard(&mut self) {
        self.wiz = Wizard { open: true, ..Default::default() };
    }

    /// Make the part the form describes. True when it was made.
    pub(super) fn wizard_create(&mut self) -> bool {
        if self.session.path.is_none() {
            self.dispatch("app.save");
            if self.session.path.is_none() {
                self.wiz.status = Some("Save the project first: parts are kept in a parts/ folder beside it.".into());
                return false;
            }
        }
        let params = self.wiz.params();
        match self.session.run("library.create_part", params) {
            Ok(v) => {
                let id = v["id"].as_str().unwrap_or("").to_string();
                self.messages.push(format!("Make Part: made {id} ({} pins, {})", v["pins"], v["footprint"].as_str().unwrap_or("")));
                if let Some(lib) = v["library"].as_str().filter(|_| self.wiz.share) {
                    match self.session.run("library.commit", json!({"name": lib})) {
                        Ok(c) => self.messages.push(format!("Make Part: committed {id} to {lib} ({}) and moved the pin; save the project to keep it", c["rev"].as_str().unwrap_or("").get(..10).unwrap_or(""))),
                        Err(e) => self.messages.push(format!("Make Part: {id} is in {lib}'s checkout but not shared: {e}")),
                    }
                }
                self.show_panel("view.panel.components");
                self.opts.search = id;
                self.wiz.open = false;
                if !self.wiz.queue.is_empty() {
                    let next = self.wiz.queue.remove(0);
                    let rest = std::mem::take(&mut self.wiz.queue);
                    self.wiz = Wizard::from_params(&next);
                    self.wiz.queue = rest;
                }
                true
            }
            Err(e) => {
                self.wiz.status = Some(e.to_string());
                false
            }
        }
    }

    pub(super) fn part_wizard(&mut self, ctx: &egui::Context) {
        if !self.wiz.open {
            return;
        }
        self.wizard_look_poll();
        if self.wiz.pins_auto && fields_of(self.wiz.generator).iter().any(|f| f.0 == "pins") {
            let n = self.wiz.pin_rows();
            if n > 0 {
                self.wiz.vals.insert("pins".into(), n.to_string());
            }
        }
        let params = self.wiz.params();
        let built = coppercraft_engine::commands::library::build_part(&self.session, &params);
        let mut open = true;
        let (mut create, mut cancel, mut look) = (false, false, false);
        super::dialog::window(ctx, "Make Part", super::dialog::Size::Large).open(&mut open).show(ctx, |ui| {
            let w = &mut self.wiz;
            ui.columns(3, |cols| {
                let ui = &mut cols[0];
                ui.strong("Part");
                ui.horizontal(|ui| {
                    ui.label("MPN");
                    ui.add(TextEdit::singleline(&mut w.mpn).desired_width(150.0).hint_text("USB2514B-I/M2"));
                    if w.look.is_some() {
                        ui.spinner();
                    } else if ui.add_enabled(!w.mpn.trim().is_empty(), egui::Button::new("Look Up")).on_hover_text("Find this MPN at the JLC/LCSC catalogue and fill the maker, description, datasheet, LCSC number and footprint kind from it. Only the MPN is sent.").clicked() {
                        look = true;
                    }
                });
                if let Some(n) = &w.look_note {
                    ui.weak(n);
                }
                egui::Grid::new("wiz_fields").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
                    for (label, text) in [("Manufacturer", &mut w.manufacturer), ("Description", &mut w.description), ("Value", &mut w.value), ("Designator prefix", &mut w.prefix), ("Datasheet URL", &mut w.datasheet)] {
                        ui.label(label);
                        ui.add(TextEdit::singleline(text).desired_width(170.0));
                        ui.end_row();
                    }
                });
                ui.add_space(6.0);
                ui.label("Parameters (Name = value, one per line)");
                ui.add(TextEdit::multiline(&mut w.params).desired_rows(4).desired_width(f32::INFINITY).font(egui::TextStyle::Monospace));
                ui.add_space(8.0);
                ui.strong("Footprint");
                let before = w.generator;
                let label = |i: usize| if choice(i).2 { format!("IPC {}", choice(i).0) } else { format!("Quick {}", choice(i).0) };
                egui::ComboBox::from_id_salt("wiz_gen").selected_text(label(w.generator)).show_ui(ui, |ui| {
                    for i in 0..choices() {
                        if i == coppercraft_parts::ipc::KINDS.len() {
                            ui.separator();
                        }
                        ui.selectable_value(&mut w.generator, i, label(i)).on_hover_text(choice(i).1);
                    }
                });
                if before != w.generator {
                    w.reset_vals();
                }
                egui::Grid::new("wiz_gen_fields").num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
                    let ipc = w.is_ipc();
                    for (k, label, _) in fields_of(w.generator) {
                        let l = ui.label(label);
                        if ipc && !matches!(k, "ep_w" | "ep_h") {
                            l.on_hover_text(coppercraft_parts::ipc::describe(k));
                        }
                        let t = w.vals.entry(k.into()).or_default();
                        if ui.add(TextEdit::singleline(t).desired_width(if ipc { 110.0 } else { 80.0 })).changed() && k == "pins" {
                            w.pins_auto = false;
                        }
                        ui.end_row();
                    }
                });
                ui.weak(if w.is_ipc() { "From the datasheet's package drawing, in mm. Ranges as min, max (0.3, 0.5). IPC-7351B, density A most, B nominal, C least." } else { choice(w.generator).1 });
                if !w.is_ipc() && matches!(w.generator_name(), "qfn" | "dfn") {
                    ui.weak("Exposed pad dimensions in mm. Enter a nominal size or a min, max range.");
                }

                let ui = &mut cols[1];
                ui.strong("Pins");
                ui.weak("Paste a datasheet pin table here, or type: number, name, type, side. Types: in out bidir power_in power_out passive nc. Side is optional.");
                egui::ScrollArea::vertical().max_height(400.0).show(ui, |ui| {
                    ui.add(TextEdit::multiline(&mut w.pins).desired_rows(22).desired_width(f32::INFINITY).font(egui::TextStyle::Monospace).hint_text("1, VCC, power_in\n2, GND, power_in"));
                });
                if ui.button("Clear pins").clicked() {
                    w.pins = PIN_HEADER.into();
                }

                let ui = &mut cols[2];
                ui.strong("Symbol");
                match &built {
                    Ok((part, _)) => draw_symbol(ui, &part.symbol, vec2(ui.available_width(), 250.0)),
                    Err(_) => draw_symbol(ui, &sch::Symbol::default(), vec2(ui.available_width(), 250.0)),
                }
                ui.add_space(6.0);
                ui.strong("Footprint");
                match &built {
                    Ok((part, _)) => draw_footprint(ui, &part.footprint, vec2(ui.available_width(), 200.0)),
                    Err(_) => draw_footprint(ui, &pcb::Footprint::default(), vec2(ui.available_width(), 200.0)),
                }
            });
            ui.separator();
            match &built {
                Ok((part, guessed)) => {
                    let mut s = format!("{}: {} pins, {}", part.id, part.symbol.pins.len(), part.footprint.name);
                    if !guessed.is_empty() {
                        s += &format!(". Pin types guessed from the names for pins {}", guessed.join(", "));
                    }
                    ui.colored_label(solidcraft_theme::Tokens::get().form_success, s);
                }
                Err(e) => {
                    ui.colored_label(solidcraft_theme::Tokens::get().error, e.to_string());
                }
            }
            if let Some(s) = &w.status {
                ui.colored_label(solidcraft_theme::Tokens::get().error, s);
            }
            let pinned: Vec<(String, bool)> = self.session.project.libraries.iter().filter(|l| !l.url.is_empty()).map(|l| (l.name.clone(), coppercraft_engine::commands::libs::is_folder(&l.path))).collect();
            if !w.library.is_empty() && !pinned.iter().any(|(n, _)| *n == w.library) {
                w.library.clear();
            }
            ui.horizontal(|ui| {
                ui.label("Save to");
                let shown = if w.library.is_empty() { "Project library".to_string() } else { w.library.clone() };
                egui::ComboBox::from_id_salt("wiz_lib").selected_text(shown).show_ui(ui, |ui| {
                    ui.selectable_value(&mut w.library, String::new(), "Project library").on_hover_text("<project>.cclib beside the project file");
                    for (n, _) in &pinned {
                        ui.selectable_value(&mut w.library, n.clone(), n).on_hover_text("A pinned git library: the part goes into its checkout, for every project that pins it");
                    }
                });
                if pinned.iter().any(|(n, folder)| *n == w.library && *folder) {
                    ui.label("File");
                    ui.add(TextEdit::singleline(&mut w.file).desired_width(120.0).hint_text("parts.cclib"));
                }
                if !w.library.is_empty() {
                    ui.checkbox(&mut w.share, "Commit and push").on_hover_text("library.commit after Create: commit the library's change, push it and move this project's pin");
                }
            });
            ui.horizontal(|ui| {
                if ui.add_enabled(built.is_ok(), egui::Button::new("Create")).clicked() {
                    create = true;
                }
                if ui.button("Cancel").clicked() {
                    cancel = true;
                }
            });
        });
        if look {
            self.wizard_look_start(ctx);
        }
        if create {
            self.wizard_create();
        }
        if cancel || !open {
            self.wiz.open = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use coppercraft_model::geom::{mm, pt};

    #[test]
    fn form_values_read_as_datasheet_numbers() {
        assert_eq!(dim_value("0.3, 0.5"), json!([0.3, 0.5]));
        assert_eq!(dim_value("36"), json!(36));
        assert_eq!(dim_value("0.5"), json!(0.5));
        assert_eq!(dim_value("0603"), json!("0603"));
        assert_eq!(dim_value("EP"), json!("EP"));
        assert_eq!(dim_text(&json!([2.9, 3.1])), "2.9, 3.1");
    }

    /// Look Up on a QFN, then the datasheet's numbers: the form makes an IPC QFN part.
    #[test]
    fn a_looked_up_qfn_becomes_an_ipc_part() {
        let mut w = Wizard { mpn: "usb2514b-i/m2".into(), ..Default::default() };
        w.fill_from_hit(&json!({"mpn": "USB2514B-I/M2", "manufacturer": "Microchip Tech", "description": "USB HUB Controllers: USB2.0", "package": "SQFN-36-EP(6x6)", "lcsc": "C220679", "datasheet": "https://example.com/ds.pdf"}));
        assert_eq!((w.mpn.as_str(), w.manufacturer.as_str(), w.generator_name()), ("USB2514B-I/M2", "Microchip Tech", "qfn"));
        assert_eq!((w.vals["pins"].as_str(), w.vals["body"].as_str()), ("36", "6"));
        assert!(w.params.contains("LCSC = C220679"));
        for (k, v) in [("pitch", "0.5"), ("body", "5.9, 6.1"), ("lead_len", "0.3, 0.5"), ("lead_w", "0.18, 0.3"), ("ep_w", "3.6, 3.8"), ("ep_h", "3.6, 3.8")] {
            w.vals.insert(k.into(), v.into());
        }
        w.pins = PIN_HEADER.to_string() + &(1..=36).map(|n| format!("{n}, P{n}, bidir\n")).collect::<String>();
        let p = w.params();
        assert_eq!(p["footprint"]["ipc"], "qfn");
        assert_eq!(p["footprint"]["dims"]["lead_w"], json!([0.18, 0.3]));
        let (part, _) = coppercraft_engine::commands::library::build_part(&coppercraft_engine::Session::default(), &p).unwrap();
        assert_eq!(part.footprint.items.iter().filter(|i| matches!(i.kind, pcb::Kind::Pad(_))).count(), 37);
        assert_eq!(part.param("LCSC"), Some("C220679"));
        // The form reads its own params back.
        let back = Wizard::from_params(&p);
        assert_eq!(back.generator_name(), "qfn");
        assert_eq!(back.vals["ep_w"], "3.7");
        assert_eq!(back.vals["ep_h"], "3.7");
        assert_eq!(p["footprint"]["dims"]["ep"], json!([3.7, 3.7]));
        assert!(part.footprint.items.iter().any(|item| matches!(&item.kind,
            pcb::Kind::Pad(p) if p.name == "37" && p.size == pt(mm(3.7), mm(3.7)))));
        // A quick generator still works.
        let mut q = Wizard::default();
        q.generator = coppercraft_parts::ipc::KINDS.len();
        q.reset_vals();
        assert_eq!(q.params()["footprint"]["generator"], "soic");
        q.generator = coppercraft_parts::ipc::KINDS.len() + GENERATORS.iter().position(|g| g.0 == "qfn").unwrap();
        q.reset_vals();
        q.vals.insert("ep_w".into(), "1.4, 1.6".into());
        q.vals.insert("ep_h".into(), "1.3".into());
        assert_eq!(q.params()["footprint"]["ep"], json!([1.5, 1.3]));
    }
}
