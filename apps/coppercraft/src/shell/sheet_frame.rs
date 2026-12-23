//! The sheet's border and title block on the schematic canvas: the same [`Prim`]s the PDF and
//! the screenshot draw (`coppercraft_model::frame`), painted in the UI font, or in Inter where the
//! template asks for it.

use crate::view::Xf;
use coppercraft_model::Project;
use coppercraft_model::frame::{Font, Prim, inter};
use eframe::egui::{self, Color32, FontId, Painter, Rect, Stroke, pos2, vec2};

fn rgb(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

/// Font size per cap height for the UI font.
const CAP: f32 = 0.72;

pub(super) fn paint(p: &Painter, xf: &Xf, project: &Project, sheet: usize) {
    let thin = |w: i64| xf.len(w).max(0.6);
    for prim in coppercraft_model::frame::draw(project, sheet) {
        match prim {
            Prim::Line { a, b, width, rgb: c } => {
                p.line_segment([xf.p(a), xf.p(b)], Stroke::new(thin(width), rgb(c)));
            }
            Prim::Rect { min, max, width, rgb: c, fill } => {
                let r = Rect::from_two_pos(xf.p(min), xf.p(max));
                if let Some(f) = fill {
                    p.rect_filled(r, 0.0, rgb(f));
                }
                if width > 0 {
                    p.rect_stroke(r, 0.0, Stroke::new(thin(width), rgb(c)), egui::StrokeKind::Middle);
                }
            }
            Prim::Text { text, at, height, anchor, bold, rgb: c, fit, font: Font::Inter } => {
                let wide = inter::width(&text, bold, height);
                let height = if fit > 0 && wide > fit { height * fit / wide } else { height };
                let side = |a: f64, lo, hi| if a < 0.25 { lo } else if a > 0.75 { hi } else { egui::Align::Center };
                let anchor = egui::Align2([side(anchor.0, egui::Align::Min, egui::Align::Max), side(anchor.1, egui::Align::Max, egui::Align::Min)]);
                let face = coppercraft_model::pcb::TextFont::TrueType { family: "Inter".into(), bold, italic: false };
                crate::view::text_in(p, xf, &face, at, &text, inter::cell(height), anchor, 0.0, rgb(c));
            }
            Prim::Text { text, at, height, anchor, bold, rgb: c, fit, .. } => label(p, xf, &text, at, height, anchor, bold, rgb(c), fit),
            Prim::Logo { min, max, fallback, art } => {
                let r = Rect::from_two_pos(xf.p(min), xf.p(max));
                if !logo(p, r, coppercraft_model::frame::logo_png(&project.logo, art)) {
                    let h = ((max.y - min.y) / 5).min(3_000_000);
                    let c = coppercraft_model::geom::pt((min.x + max.x) / 2, (min.y + max.y) / 2);
                    label(p, xf, &fallback, c, h, (0.5, 0.5), true, rgb(coppercraft_model::frame::INK), max.x - min.x);
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn label(p: &Painter, xf: &Xf, text: &str, at: coppercraft_model::geom::Point, height: i64, anchor: (f64, f64), bold: bool, c: Color32, fit: i64) {
    let mut px = xf.len(height) / CAP;
    if px < 2.5 || text.is_empty() {
        return;
    }
    let mut galley = p.layout_no_wrap(text.to_string(), FontId::proportional(px), c);
    let w = galley.size().x;
    if fit > 0 && w > xf.len(fit) {
        px *= xf.len(fit) / w;
        if px < 2.5 {
            return;
        }
        galley = p.layout_no_wrap(text.to_string(), FontId::proportional(px), c);
    }
    // Place by the cap box: the baseline sits `anchor.1` cap heights below `at`.
    let cap = px * CAP;
    let size = galley.size();
    let row = galley.rows.first().map_or(size.y * 0.8, |r| r.row.glyphs.first().map_or(size.y * 0.8, |g| g.pos.y));
    let at = xf.p(at);
    let baseline = at.y + anchor.1 as f32 * cap;
    let min = pos2(at.x - anchor.0 as f32 * size.x, baseline - row);
    p.galley(min, galley.clone(), c);
    if bold {
        p.galley(min + vec2(px * 0.035, 0.0), galley, c);
    }
}

thread_local! {
    /// The logos on screen by the hash of their file: the project's and CopperCraft's own.
    static LOGO: std::cell::RefCell<std::collections::HashMap<u64, Option<egui::TextureHandle>>> = Default::default();
}

/// The project logo fitted into `r` and centred; false when there is none or it will not decode.
fn logo(p: &Painter, r: Rect, png: &[u8]) -> bool {
    if png.is_empty() {
        return false;
    }
    let key = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        png.hash(&mut h);
        h.finish()
    };
    let tex = LOGO.with(|cell| {
        let mut cell = cell.borrow_mut();
        if cell.len() > 8 {
            cell.clear();
        }
        cell.entry(key).or_insert_with(|| image::load_from_memory(png).ok().map(|img| {
            let img = img.to_rgba8();
            let size = [img.width() as usize, img.height() as usize];
            p.ctx().load_texture("project-logo", egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()), egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear)))
        })).clone()
    });
    let Some(tex) = tex else { return false };
    let s = tex.size_vec2();
    let k = (r.width() / s.x).min(r.height() / s.y);
    let img = Rect::from_center_size(r.center(), s * k);
    p.image(tex.id(), img, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    true
}

/// The title block fields Sheet Properties edits: label, field name, `sch.sheet.set` key.
const SHEET_FIELDS: [(&str, &str, &str); 7] = [
    ("Title", "Title", "title"),
    ("Subtitle", "Subtitle", "subtitle"),
    ("Number", "DocumentNumber", "number"),
    ("Revision", "Revision", "rev"),
    ("Drawn By", "DrawnBy", "drawn_by"),
    ("Checked By", "CheckedBy", "checked_by"),
    ("Date", "Date", "date"),
];

impl super::Shell {
    /// Sheet Properties (Altium's Document Options): paper, orientation, template and the title
    /// block, every change through `sch.sheet.set` (or `sch.sheet.template.apply` for the whole
    /// project).
    pub(super) fn sheet_props(&mut self, ui: &mut egui::Ui) {
        use coppercraft_model::frame::{self, Fields, Orientation, PAPERS};
        use serde_json::json;
        let index = self.docs[self.active].index;
        let project = &self.session.project;
        let Some(sheet) = project.sheets.get(index) else { return };
        let paper = frame::paper_of(sheet.size);
        let (frame_opts, mm, sys_font) = (sheet.frame, self.units_mm, sheet.system_font.clone());
        let orient = Orientation::of(sheet.size);
        let choices = frame::templates(project);
        let has_default_logo = frame::find(&choices, &sheet.template).or_else(|| frame::find(&choices, frame::DEFAULT)).is_some_and(|t| t.has_logo());
        let templates: Vec<String> = choices.into_iter().map(|t| t.name).collect();
        let template = if sheet.template.is_empty() { frame::DEFAULT.to_string() } else { sheet.template.clone() };
        let mut own = Fields::default();
        for p in &sheet.params {
            own.set(&p.name, &p.value);
        }
        let shown = Fields::of(project, index);
        let company = project.params.iter().find(|p| p.name.eq_ignore_ascii_case("company")).map(|p| p.value.clone()).unwrap_or_default();
        let has_logo = !project.logo.is_empty();
        let mut run: Vec<(&str, serde_json::Value)> = vec![];
        egui::CollapsingHeader::new("Sheet").id_salt(("sheet-props", index)).default_open(true).show(ui, |ui| {
            egui::Grid::new(("sheet-grid", index)).num_columns(2).show(ui, |ui| {
                ui.label("Size");
                let label = paper.map_or("Custom", |p| p.label);
                egui::ComboBox::from_id_salt(("sheet-size", index)).selected_text(label).width(190.0).show_ui(ui, |ui| {
                    for p in &PAPERS {
                        if ui.selectable_label(paper.is_some_and(|q| q.name == p.name), p.label).clicked() {
                            run.push(("sch.sheet.set", json!({"sheet": index, "size": p.name, "orientation": orient.name()})));
                        }
                    }
                    // Custom: keep the shape but nudge the width off every standard paper, then edit it below.
                    if ui.selectable_label(paper.is_none(), "Custom").clicked() && paper.is_some() {
                        run.push(("sch.sheet.set", json!({"sheet": index, "width": sheet.size.x + 1_000_000})));
                    }
                });
                ui.end_row();
                if paper.is_none() {
                    for (label, key, v) in [("Width", "width", sheet.size.x), ("Height", "height", sheet.size.y)] {
                        ui.label(label);
                        if let Some(t) = text_field(ui, ("sheet-custom", index, key), &show_len(v, mm), "e.g. 11000mil or 280mm") {
                            run.push(("sch.sheet.set", json!({"sheet": index, key: t})));
                        }
                        ui.end_row();
                    }
                }
                for (label, key, v) in [("X Region Count", "x_zones", frame_opts.x_zones), ("Y Region Count", "y_zones", frame_opts.y_zones)] {
                    ui.label(label);
                    if let Some(t) = text_field(ui, ("sheet-zones", index, key), &if v > 0 { v.to_string() } else { String::new() }, "from template") {
                        run.push(("sch.sheet.set", json!({"sheet": index, key: t.trim().parse::<u32>().unwrap_or(0)})));
                    }
                    ui.end_row();
                }
                ui.label("Margin Width");
                if let Some(t) = text_field(ui, ("sheet-margin", index), &if frame_opts.margin > 0 { show_len(frame_opts.margin, mm) } else { String::new() }, "from template") {
                    run.push(("sch.sheet.set", json!({"sheet": index, "margin": if t.trim().is_empty() { json!(0) } else { json!(t) }})));
                }
                ui.end_row();
                ui.label("Document Font");
                ui.horizontal(|ui| {
                    if let Some(f) = super::font_pick::picker_as(ui, &format!("sheet-font-{index}"), &sys_font.face, "Default", "The schematic's stroke look on screen") {
                        run.push(("sch.sheet.set", json!({"sheet": index, "font": match &f { coppercraft_model::pcb::TextFont::Stroke | coppercraft_model::pcb::TextFont::StrokeAltium => "stroke".to_string(), coppercraft_model::pcb::TextFont::TrueType { family, .. } => family.clone() }})));
                    }
                });
                ui.end_row();
                ui.label("Border Colour");
                if let Some(t) = text_field(ui, ("sheet-border", index), &frame_opts.border_color.map_or(String::new(), |c| format!("#{c:06X}")), "#RRGGBB, or from template") {
                    run.push(("sch.sheet.set", json!({"sheet": index, "border_color": if t.trim().is_empty() { serde_json::Value::Null } else { json!(t.trim()) }})));
                }
                ui.end_row();
                display_rows(ui, index, &frame_opts, &mut run);
                ui.label("Orientation");
                egui::ComboBox::from_id_salt(("sheet-orient", index)).selected_text(if orient == Orientation::Landscape { "Landscape" } else { "Portrait" }).show_ui(ui, |ui| {
                    for (o, name) in [(Orientation::Landscape, "Landscape"), (Orientation::Portrait, "Portrait")] {
                        if ui.selectable_label(o == orient, name).clicked() && o != orient {
                            run.push(("sch.sheet.set", json!({"sheet": index, "orientation": o.name()})));
                        }
                    }
                });
                ui.end_row();
                ui.label("Template");
                egui::ComboBox::from_id_salt(("sheet-template", index)).selected_text(&template).show_ui(ui, |ui| {
                    for t in &templates {
                        if ui.selectable_label(*t == template, t).clicked() && *t != template {
                            run.push(("sch.sheet.set", json!({"sheet": index, "template": t})));
                        }
                    }
                });
                ui.end_row();
                for (label, field, key) in SHEET_FIELDS {
                    ui.label(label);
                    let hint = shown.get(field).unwrap_or("").to_string();
                    if let Some(v) = text_field(ui, ("sheet-field", index, field), own.get(field).unwrap_or(""), &hint) {
                        run.push(("sch.sheet.set", json!({"sheet": index, key: v})));
                    }
                    ui.end_row();
                }
                ui.label("Company");
                if let Some(v) = text_field(ui, ("project-company", 0, "Company"), &company, "for every sheet") {
                    run.push(("sch.sheet.template.apply", json!({"company": v})));
                }
                ui.end_row();
                ui.label("Logo");
                ui.horizontal(|ui| {
                    if ui.button(if has_logo || has_default_logo { "Replace PNG..." } else { "Choose PNG..." }).clicked()
                        && let Some(path) = crate::shell::dialog::FileDialog::new().add_filter("PNG image", &["png"]).set_title("Company logo for title blocks").pick_file()
                    {
                        run.push(("project.logo", json!({"path": path})));
                    }
                    if has_logo && ui.button(if has_default_logo { "Use default" } else { "Remove" }).clicked() {
                        run.push(("project.logo", json!({"clear": true})));
                    }
                });
                ui.end_row();
            });
            if ui.button("Apply to All Sheets").on_hover_text("Give every sheet this size, orientation and template").clicked() {
                let size = paper.map_or(serde_json::Value::Null, |p| json!(p.name));
                run.push(("sch.sheet.template.apply", json!({"template": template, "size": size, "orientation": orient.name()})));
            }
        });
        let params = project.sheets[index].params.clone();
        egui::CollapsingHeader::new("Parameters").id_salt(("sheet-params", index)).default_open(false).show(ui, |ui| parameter_rows(ui, index, &params, &mut run));
        for (id, params) in run {
            self.engine(id, params);
        }
    }
}

/// Sheet Color, Show Border and Show Reference Zones, each through `sch.sheet.set`.
fn display_rows(ui: &mut egui::Ui, index: usize, f: &coppercraft_model::sch::SheetFrame, run: &mut Vec<(&str, serde_json::Value)>) {
    use serde_json::json;
    ui.label("Sheet Colour");
    if let Some(t) = text_field(ui, ("sheet-colour", index), &f.sheet_color.map_or(String::new(), |c| format!("#{c:06X}")), "#RRGGBB, or the usual paper") {
        run.push(("sch.sheet.set", json!({"sheet": index, "sheet_color": if t.trim().is_empty() { serde_json::Value::Null } else { json!(t.trim()) }})));
    }
    ui.end_row();
    for (label, key, mut on) in [("Show Border", "show_border", !f.hide_border), ("Show Reference Zones", "show_zones", !f.hide_zones)] {
        ui.label(label);
        if ui.checkbox(&mut on, "").changed() {
            run.push(("sch.sheet.set", json!({"sheet": index, key: on})));
        }
        ui.end_row();
    }
}

/// The sheet's own parameters as a table: change a value, remove a row, or add one.
fn parameter_rows(ui: &mut egui::Ui, index: usize, params: &[coppercraft_model::Param], run: &mut Vec<(&str, serde_json::Value)>) {
    use serde_json::json;
    egui::Grid::new(("sheet-params-grid", index)).num_columns(3).show(ui, |ui| {
        for p in params {
            ui.label(&p.name);
            if let Some(v) = text_field(ui, ("sheet-param", index, &p.name), &p.value, "") {
                run.push(("sch.sheet.set", json!({"sheet": index, "params": [{"name": p.name, "value": v}]})));
            }
            if ui.small_button("Remove").clicked() {
                run.push(("sch.sheet.set", json!({"sheet": index, "remove_params": [p.name]})));
            }
            ui.end_row();
        }
    });
    let id = egui::Id::unique(("sheet-param-new", index));
    let mut name = ui.data_mut(|d| d.get_temp::<String>(id)).unwrap_or_default();
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(&mut name).hint_text("New parameter name").desired_width(150.0));
        if ui.add_enabled(!name.trim().is_empty(), egui::Button::new("Add Parameter")).clicked() {
            run.push(("sch.sheet.set", json!({"sheet": index, "params": [{"name": name.trim(), "value": ""}]})));
            name.clear();
        }
    });
    ui.data_mut(|d| d.insert_temp(id, name));
}

/// A one-line edit that shows `value` (or `hint` greyed when empty) and returns the new text
/// once editing ends with a change.
fn text_field(ui: &mut egui::Ui, id: impl std::hash::Hash + std::fmt::Debug, value: &str, hint: &str) -> Option<String> {
    let id = egui::Id::NULL.with(id);
    let mut text = ui.data_mut(|d| d.get_temp::<String>(id)).unwrap_or_else(|| value.to_string());
    let r = ui.add(egui::TextEdit::singleline(&mut text).hint_text(hint).desired_width(190.0));
    if r.has_focus() || r.changed() {
        ui.data_mut(|d| d.insert_temp(id, text.clone()));
    }
    if r.lost_focus() {
        ui.data_mut(|d| d.remove::<String>(id));
        if text != value {
            return Some(text);
        }
    }
    None
}

/// A length as text the commands read back: mil or mm to match the document units.
fn show_len(v: i64, mm: bool) -> String {
    if mm { format!("{}mm", (v as f64 / 1e4).round() / 1e2) } else { format!("{}mil", (v as f64 / 2540.0).round() / 10.0) }
}
