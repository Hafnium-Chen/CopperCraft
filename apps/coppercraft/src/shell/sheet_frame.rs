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
                let cell = inter::cell(height);
                // The frame sets text by its baseline, not by the bottom of its line.
                let drop = if anchor.y() == egui::Align::Max { coppercraft_gerber::ttf::descent(&face, cell) } else { 0 };
                crate::view::text_in(p, xf, &face, at - coppercraft_model::geom::pt(0, drop), &text, cell, anchor, 0.0, rgb(c));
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
