//! The sheet's border and title block on the schematic canvas: the same [`Prim`]s the PDF and
//! the screenshot draw (`cf_model::frame`), painted in the UI font.

use crate::view::Xf;
use cf_model::Project;
use cf_model::frame::Prim;
use eframe::egui::{self, Color32, FontId, Painter, Rect, Stroke, pos2, vec2};

fn rgb(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

/// Font size per cap height for the UI font.
const CAP: f32 = 0.72;

pub(super) fn paint(p: &Painter, xf: &Xf, project: &Project, sheet: usize) {
    let thin = |w: i64| xf.len(w).max(0.6);
    for prim in cf_model::frame::draw(project, sheet) {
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
            Prim::Text { text, at, height, anchor, rgb: c, fit, font: font @ cf_model::pcb::TextFont::TrueType { .. }, .. } => {
                let cf_model::pcb::TextFont::TrueType { family, bold, .. } = &font else { unreachable!() };
                let cell = cf_render::frame::fitted_cell(&text, family, *bold, height, fit);
                crate::view::text_frac(p, xf, &font, at, &text, cell, anchor, 0.0, rgb(c));
            }
            Prim::Text { text, at, height, anchor, bold, rgb: c, fit, .. } => label(p, xf, &text, at, height, anchor, bold, rgb(c), fit),
            Prim::Logo { min, max, fallback } => {
                let r = Rect::from_two_pos(xf.p(min), xf.p(max));
                if !logo(p, r, &project.logo) {
                    let h = ((max.y - min.y) / 5).min(3_000_000);
                    let c = cf_model::geom::pt((min.x + max.x) / 2, (min.y + max.y) / 2);
                    label(p, xf, &fallback, c, h, (0.5, 0.5), true, rgb(cf_model::frame::INK), max.x - min.x);
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn label(p: &Painter, xf: &Xf, text: &str, at: cf_model::geom::Point, height: i64, anchor: (f64, f64), bold: bool, c: Color32, fit: i64) {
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
    static LOGO: std::cell::RefCell<Option<(u64, Option<egui::TextureHandle>)>> = const { std::cell::RefCell::new(None) };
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
        if cell.as_ref().is_none_or(|c| c.0 != key) {
            let tex = image::load_from_memory(png).ok().map(|img| {
                let img = img.to_rgba8();
                let size = [img.width() as usize, img.height() as usize];
                p.ctx().load_texture("project-logo", egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()), egui::TextureOptions::LINEAR)
            });
            *cell = Some((key, tex));
        }
        cell.as_ref().and_then(|c| c.1.clone())
    });
    let Some(tex) = tex else { return false };
    let s = tex.size_vec2();
    let k = (r.width() / s.x).min(r.height() / s.y);
    let img = Rect::from_center_size(r.center(), s * k);
    p.image(tex.id(), img, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    true
}

/// The title block fields Sheet Properties edits: label, field name, `sch.sheet.set` key.
const SHEET_FIELDS: [(&str, &str, &str); 6] = [
    ("Title", "Title", "title"),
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
        use cf_model::frame::{self, Fields, Orientation, PAPERS};
        use serde_json::json;
        let index = self.docs[self.active].index;
        let project = &self.session.project;
        let Some(sheet) = project.sheets.get(index) else { return };
        let paper = frame::paper_of(sheet.size);
        let orient = Orientation::of(sheet.size);
        let templates: Vec<String> = frame::templates(project).into_iter().map(|t| t.name).collect();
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
                });
                ui.end_row();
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
                    if ui.button(if has_logo { "Change..." } else { "Choose PNG..." }).clicked()
                        && let Some(path) = crate::shell::dialog::FileDialog::new().add_filter("PNG image", &["png"]).set_title("Company logo for title blocks").pick_file()
                    {
                        run.push(("project.logo", json!({"path": path})));
                    }
                    if has_logo && ui.button("Remove").clicked() {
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
        for (id, params) in run {
            self.engine(id, params);
        }
    }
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
