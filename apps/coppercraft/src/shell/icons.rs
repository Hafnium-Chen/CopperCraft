//! Coppercraft's own tool icons, painted in code on a 16 x 16 grid. Same meaning and position as
//! the Altium tools they stand for, our own drawing.

use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, pos2, vec2};

pub fn paint(p: &Painter, r: Rect, name: &str, ink: Color32) {
    let s = r.width() / 16.0;
    let at = |x: f32, y: f32| -> Pos2 { r.min + vec2(x * s, y * s) };
    let thin = Stroke::new(1.2 * s.max(1.0), ink);
    let thick = Stroke::new(2.4 * s.max(1.0), ink);
    let line = |pts: &[(f32, f32)], st: Stroke| p.add(Shape::line(pts.iter().map(|&(x, y)| at(x, y)).collect(), st));
    match name {
        "select" => {
            for (a, b) in [((2., 2.), (10., 2.)), ((10., 2.), (10., 10.)), ((10., 10.), (2., 10.)), ((2., 10.), (2., 2.))] {
                p.add(Shape::dashed_line(&[at(a.0, a.1), at(b.0, b.1)], thin, 1.5 * s, 1.5 * s));
            }
            line(&[(8., 8.), (14., 14.)], thin);
            p.add(Shape::convex_polygon(vec![at(7., 7.), at(12., 8.5), at(8.5, 12.)], ink, Stroke::NONE));
        }
        "move" => {
            line(&[(8., 1.), (8., 15.)], thin);
            line(&[(1., 8.), (15., 8.)], thin);
            for (a, b, c) in [((8., 1.), (6., 3.5), (10., 3.5)), ((8., 15.), (6., 12.5), (10., 12.5)), ((1., 8.), (3.5, 6.), (3.5, 10.)), ((15., 8.), (12.5, 6.), (12.5, 10.))] {
                p.add(Shape::convex_polygon(vec![at(a.0, a.1), at(b.0, b.1), at(c.0, c.1)], ink, Stroke::NONE));
            }
        }
        "align" => {
            line(&[(2., 1.), (2., 15.)], thin);
            p.rect_filled(Rect::from_min_max(at(3.5, 3.), at(13., 6.)), 0.0, ink);
            p.rect_filled(Rect::from_min_max(at(3.5, 9.), at(9., 12.)), 0.0, ink);
        }
        "wire" | "track" => {
            line(&[(1., 13.), (6., 13.), (11., 4.), (15., 4.)], if name == "track" { thick } else { thin });
        }
        "bus" => {
            line(&[(1., 12.), (15., 12.)], thick);
            line(&[(4., 12.), (4., 5.)], thin);
            line(&[(10., 12.), (10., 5.)], thin);
        }
        "power" => {
            line(&[(8., 1.), (8., 8.)], thin);
            line(&[(3., 8.), (13., 8.)], thick);
            line(&[(5., 11.), (11., 11.)], thin);
            line(&[(7., 14.), (9., 14.)], thin);
        }
        "power-arrow" | "power-bar" | "power-wave" | "power-circle" | "power-signal" | "power-earth" => {
            use coppercraft_model::sch::{PowerPort, PowerStyle};
            let style = match name {
                "power-arrow" => PowerStyle::Arrow,
                "power-wave" => PowerStyle::Wave,
                "power-circle" => PowerStyle::Circle,
                "power-signal" => PowerStyle::SignalGround,
                "power-earth" => PowerStyle::Earth,
                _ => PowerStyle::Bar,
            };
            let ground = matches!(style, PowerStyle::SignalGround | PowerStyle::Earth);
            let power = PowerPort { style, angle: if ground { 270.0 } else { 90.0 }, ..Default::default() };
            let geometry = coppercraft_model::sch_look::power_port(&power);
            let scale = 0.055 / 25_400.0;
            let origin_y = if ground { 3.0 } else { 13.0 };
            let screen = |q: coppercraft_model::geom::Point| at(8.0 + q.x as f32 * scale, origin_y - q.y as f32 * scale);
            for [a, b] in geometry.lines {
                p.line_segment([screen(a), screen(b)], thin);
            }
            if let Some((centre, radius)) = geometry.ring {
                p.circle_stroke(screen(centre), radius as f32 * scale * s, thin);
            }
        }
        "part" | "component" => {
            p.rect_stroke(Rect::from_min_max(at(4., 2.), at(12., 14.)), 1.0, thin, egui::StrokeKind::Middle);
            for y in [5., 8., 11.] {
                line(&[(1., y), (4., y)], thin);
                line(&[(12., y), (15., y)], thin);
            }
        }
        "net" => {
            line(&[(1., 12.), (15., 12.)], thin);
            p.text(at(8., 7.), egui::Align2::CENTER_CENTER, "N", egui::FontId::proportional(9.0 * s), ink);
        }
        "port" => {
            p.add(Shape::convex_polygon(vec![at(1., 5.), at(11., 5.), at(15., 8.), at(11., 11.), at(1., 11.)], Color32::TRANSPARENT, thin));
        }
        "text" | "string" => {
            p.text(at(8., 8.5), egui::Align2::CENTER_CENTER, "A", egui::FontId::proportional(13.0 * s), ink);
        }
        "route" => {
            line(&[(1., 14.), (5., 14.), (11., 8.), (11., 2.)], thick);
            p.circle_stroke(at(13., 13.), 2.0 * s, thin);
        }
        "via" => {
            p.circle_stroke(at(8., 8.), 5.5 * s, thick);
            p.circle_filled(at(8., 8.), 1.8 * s, ink);
        }
        "pad" => {
            p.rect_filled(Rect::from_min_max(at(3., 4.), at(13., 12.)), 2.0 * s, ink);
        }
        "polygon" => {
            let pts = vec![at(8., 1.5), at(14.5, 6.), at(12., 14.5), at(4., 14.5), at(1.5, 6.)];
            p.add(Shape::convex_polygon(pts, ink.gamma_multiply(0.35), thin));
        }
        "fill" => {
            p.rect_filled(Rect::from_min_max(at(2., 3.), at(14., 13.)), 0.0, ink);
        }
        "dimension" => {
            line(&[(1., 4.), (1., 13.)], thin);
            line(&[(15., 4.), (15., 13.)], thin);
            line(&[(2., 9.), (14., 9.)], thin);
            p.add(Shape::convex_polygon(vec![at(2., 9.), at(5., 7.), at(5., 11.)], ink, Stroke::NONE));
            p.add(Shape::convex_polygon(vec![at(14., 9.), at(11., 7.), at(11., 11.)], ink, Stroke::NONE));
        }
        "sheet" => {
            p.rect_stroke(Rect::from_min_max(at(3., 1.), at(13., 15.)), 1.0, thin, egui::StrokeKind::Middle);
            line(&[(5., 5.), (11., 5.)], thin);
            line(&[(5., 8.), (11., 8.)], thin);
        }
        "job" | "notes" | "drawing" | "schematic" => {
            // A page with a folded corner, marked by what is on it.
            line(&[(3., 1.), (10., 1.), (13., 4.), (13., 15.), (3., 15.), (3., 1.)], thin);
            line(&[(10., 1.), (10., 4.), (13., 4.)], thin);
            match name {
                "job" => {
                    for y in [6., 9.5, 13.] {
                        line(&[(4.8, y - 0.8), (5.8, y + 0.2), (7.3, y - 1.6)], thin);
                        line(&[(8.5, y - 0.5), (11.5, y - 0.5)], thin);
                    }
                }
                "notes" => {
                    for (y, x) in [(6., 11.), (8.5, 11.), (11., 11.), (13.5, 8.)] {
                        line(&[(5., y), (x, y)], thin);
                    }
                }
                "drawing" => {
                    p.rect_stroke(Rect::from_min_max(at(5., 5.), at(11., 10.)), 0.0, thin, egui::StrokeKind::Middle);
                    line(&[(5., 12.5), (11., 12.5)], thin);
                    line(&[(5., 11.5), (5., 13.5)], thin);
                    line(&[(11., 11.5), (11., 13.5)], thin);
                }
                _ => {
                    line(&[(4.5, 9.), (5.5, 9.), (6.2, 7.), (7.4, 11.), (8.6, 7.), (9.8, 11.), (10.5, 9.), (11.5, 9.)], thin);
                }
            }
        }
        "table" => {
            p.rect_stroke(Rect::from_min_max(at(1.5, 2.5), at(14.5, 13.5)), 1.0, thin, egui::StrokeKind::Middle);
            p.rect_filled(Rect::from_min_max(at(1.5, 2.5), at(14.5, 5.5)), 1.0, ink.gamma_multiply(0.5));
            for y in [5.5, 9.5] {
                line(&[(1.5, y), (14.5, y)], thin);
            }
            line(&[(6., 2.5), (6., 13.5)], thin);
        }
        "board" => {
            p.rect_stroke(Rect::from_min_max(at(1., 3.), at(15., 13.)), 1.0, thin, egui::StrokeKind::Middle);
            line(&[(4., 6.), (8., 6.), (11., 10.)], thin);
            p.circle_filled(at(12., 10.), 1.5 * s, ink);
        }
        "panel-menu" => {
            for y in [4., 8., 12.] {
                line(&[(3., y), (13., y)], thin);
            }
        }
        "panel-close" => {
            line(&[(4., 4.), (12., 12.)], thin);
            line(&[(12., 4.), (4., 12.)], thin);
        }
        _ => {
            p.rect_stroke(Rect::from_center_size(r.center(), r.size() * 0.6), 2.0, thin, egui::StrokeKind::Middle);
        }
    }
    let _ = pos2;
}

/// Document type icons, in colour, from `assets/doctypes` (made by `scripts/doctype_icons.py`, which
/// also makes the Finder `.icns` of each). Names: project, schematic, pcb, panel, outjob, rules,
/// sheet, library and import (an Altium or KiCad document).
const DOC_PNGS: [(&str, &[u8]); 9] = [
    ("project", include_bytes!("../../assets/doctypes/png/project.png")),
    ("schematic", include_bytes!("../../assets/doctypes/png/schematic.png")),
    ("pcb", include_bytes!("../../assets/doctypes/png/pcb.png")),
    ("panel", include_bytes!("../../assets/doctypes/png/panel.png")),
    ("outjob", include_bytes!("../../assets/doctypes/png/outjob.png")),
    ("rules", include_bytes!("../../assets/doctypes/png/rules.png")),
    ("sheet", include_bytes!("../../assets/doctypes/png/sheet.png")),
    ("library", include_bytes!("../../assets/doctypes/png/library.png")),
    ("import", include_bytes!("../../assets/doctypes/png/import.png")),
];

/// The document icon for a file name or bare extension: `USB.ccpcb` or `ccpcb` gives "pcb".
/// A board that is a panel (it has embedded board arrays) should use "panel" instead.
pub fn doc_type(file: &str) -> &'static str {
    let ext = file.rsplit('.').next().unwrap_or(file).to_ascii_lowercase();
    match ext.as_str() {
        "ccprj" => "project",
        "ccsch" => "schematic",
        "ccpcb" => "pcb",
        "ccpanel" => "panel",
        "ccoutjob" | "outjob" => "outjob",
        "ccrules" => "rules",
        "ccsheet" => "sheet",
        "cclib" => "library",
        _ => "import",
    }
}

/// Paints document icon `name` (see [`doc_type`]) filling `r`; 16 x 16 points is the usual size.
pub fn doc(p: &Painter, r: Rect, name: &str) {
    use std::{cell::RefCell, collections::HashMap};
    thread_local!(static TEX: RefCell<HashMap<&'static str, egui::TextureHandle>> = RefCell::new(HashMap::new()));
    let Some(&(key, png)) = DOC_PNGS.iter().find(|(n, _)| *n == name).or(DOC_PNGS.last()) else { return };
    let id = TEX.with(|t| {
        t.borrow_mut()
            .entry(key)
            .or_insert_with(|| {
                let img = image::load_from_memory(png).map(|i| i.to_rgba8()).unwrap_or_default();
                let size = [img.width() as usize, img.height() as usize];
                p.ctx().load_texture(format!("doc-{key}"), egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()), egui::TextureOptions::LINEAR)
            })
            .id()
    });
    p.image(id, r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
}

/// A square tool button with a painted icon.
pub fn button(ui: &mut egui::Ui, name: &str, size: f32) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(egui::Vec2::splat(size), egui::Sense::click());
    let v = ui.style().interact(&resp);
    if resp.hovered() {
        ui.painter().rect_filled(r, 3.0, v.bg_fill);
    }
    paint(ui.painter(), r.shrink(size * 0.18), name, v.fg_stroke.color);
    resp
}


/// A vector chevron, independent of the UI font's supported characters.
pub fn chevron_button(ui: &mut egui::Ui) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(12.0, 26.0), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "More tools"));
    let visuals = ui.style().interact(&response);
    if response.hovered() {
        ui.painter().rect_filled(rect, 3.0, visuals.bg_fill);
    }
    let centre = rect.center();
    ui.painter().add(Shape::line(
        vec![centre + vec2(-3.0, -1.5), centre + vec2(0.0, 1.5), centre + vec2(3.0, -1.5)],
        Stroke::new(1.5, visuals.fg_stroke.color),
    ));
    response
}
