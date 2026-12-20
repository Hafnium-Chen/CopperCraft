//! Design > Make Part: a dialog that builds a part that is not in the library. The form is turned
//! into `library.create_part` params every frame, so the symbol and footprint previews and the
//! error line always show what Create would do.

use super::Shell;
use crate::view::{self, Xf};
use cf_model::geom::{Placement, Point};
use cf_model::{pcb, sch};
use cf_parts::generate::GENERATORS;
use egui::{Color32, Pos2, Rect, Sense, Stroke, TextEdit, Ui, pos2, vec2};
use serde_json::{Value, json};

/// Generator fields: key, label, default.
fn gen_fields(g: &str) -> &'static [(&'static str, &'static str, &'static str)] {
    match g {
        "soic" | "tssop" | "sot23" => &[("pins", "Pins", "8")],
        "jst_ph" => &[("pins", "Pins", "2")],
        "chip" => &[("size", "Size", "0603")],
        "pin_header" => &[("rows", "Rows", "1"), ("cols", "Pins per row", "4")],
        "qfn" => &[("pins", "Pins", "16"), ("pitch", "Pitch mm", "0.5"), ("body", "Body mm", "3"), ("ep_w", "Exposed pad W", ""), ("ep_h", "Exposed pad H", "")],
        "dfn" => &[("pins", "Pins", "8"), ("pitch", "Pitch mm", "0.5"), ("body_w", "Body W mm", "3"), ("body_h", "Body H mm", "3"), ("ep_w", "Exposed pad W", ""), ("ep_h", "Exposed pad H", "")],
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
            generator: 0,
            vals: Default::default(),
            pins_auto: true,
            status: None,
            queue: vec![],
        };
        w.reset_vals();
        w
    }
}

impl Wizard {
    fn generator_name(&self) -> &'static str {
        GENERATORS[self.generator].0
    }
    fn reset_vals(&mut self) {
        self.vals.clear();
        for (k, _, d) in gen_fields(self.generator_name()) {
            self.vals.insert((*k).into(), (*d).into());
        }
        self.pins_auto = true;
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
            if let Some(i) = fp.get("generator").and_then(Value::as_str).and_then(|g| GENERATORS.iter().position(|x| x.0 == g)) {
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
        self.pins.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).count().saturating_sub(usize::from(self.pins.lines().next().is_some_and(|l| l.trim_start().to_ascii_lowercase().starts_with("number"))))
    }

    /// The `library.create_part` params this form describes.
    pub fn params(&self) -> Value {
        let mut fp = serde_json::Map::new();
        fp.insert("generator".into(), json!(self.generator_name()));
        for (k, _, _) in gen_fields(self.generator_name()) {
            let t = self.vals.get(*k).map(|s| s.trim()).unwrap_or("");
            if t.is_empty() || k.starts_with("ep_") || *k == "lead_span" && t.is_empty() {
                continue;
            }
            fp.insert((*k).into(), t.parse::<f64>().map(|n| json!(n)).unwrap_or_else(|_| json!(t)));
        }
        let num = |k: &str| self.vals.get(k).and_then(|s| s.trim().parse::<f64>().ok());
        if let (Some(w), Some(h)) = (num("ep_w"), num("ep_h")) {
            fp.insert("ep".into(), json!([w, h]));
        }
        let params: Vec<Value> = self.params.lines().filter_map(|l| l.split_once('=')).map(|(n, v)| json!({"name": n.trim(), "value": v.trim()})).collect();
        json!({"mpn": self.mpn.trim(), "manufacturer": self.manufacturer.trim(), "description": self.description.trim(), "value": self.value.trim(), "prefix": self.prefix.trim(),
            "datasheet": self.datasheet.trim(), "params": params, "pins_csv": self.pins, "footprint": fp})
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
        if self.wiz.pins_auto && gen_fields(self.wiz.generator_name()).iter().any(|f| f.0 == "pins") {
            let n = self.wiz.pin_rows();
            if n > 0 {
                self.wiz.vals.insert("pins".into(), n.to_string());
            }
        }
        let params = self.wiz.params();
        let built = cf_engine::commands::library::build_part(&self.session, &params);
        let mut open = true;
        let (mut create, mut cancel) = (false, false);
        egui::Window::new("Make Part").open(&mut open).collapsible(false).default_size([940.0, 580.0]).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            let w = &mut self.wiz;
            ui.columns(3, |cols| {
                let ui = &mut cols[0];
                ui.strong("Part");
                egui::Grid::new("wiz_fields").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
                    for (label, text) in [("MPN", &mut w.mpn), ("Manufacturer", &mut w.manufacturer), ("Description", &mut w.description), ("Value", &mut w.value), ("Designator prefix", &mut w.prefix), ("Datasheet URL", &mut w.datasheet)] {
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
                egui::ComboBox::from_id_salt("wiz_gen").selected_text(w.generator_name()).show_ui(ui, |ui| {
                    for (i, g) in GENERATORS.iter().enumerate() {
                        ui.selectable_value(&mut w.generator, i, g.0).on_hover_text(g.1);
                    }
                });
                if before != w.generator {
                    w.reset_vals();
                }
                egui::Grid::new("wiz_gen_fields").num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
                    for (k, label, _) in gen_fields(w.generator_name()) {
                        ui.label(*label);
                        let t = w.vals.entry((*k).into()).or_default();
                        if ui.add(TextEdit::singleline(t).desired_width(80.0)).changed() && *k == "pins" {
                            w.pins_auto = false;
                        }
                        ui.end_row();
                    }
                });
                ui.weak(GENERATORS[w.generator].1);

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
            ui.horizontal(|ui| {
                if ui.add_enabled(built.is_ok(), egui::Button::new("Create")).clicked() {
                    create = true;
                }
                if ui.button("Cancel").clicked() {
                    cancel = true;
                }
            });
        });
        if create {
            self.wizard_create();
        }
        if cancel || !open {
            self.wiz.open = false;
        }
    }
}
