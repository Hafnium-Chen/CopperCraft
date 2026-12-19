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
        "board" => {
            p.rect_stroke(Rect::from_min_max(at(1., 3.), at(15., 13.)), 1.0, thin, egui::StrokeKind::Middle);
            line(&[(4., 6.), (8., 6.), (11., 10.)], thin);
            p.circle_filled(at(12., 10.), 1.5 * s, ink);
        }
        _ => {
            p.rect_stroke(Rect::from_center_size(r.center(), r.size() * 0.6), 2.0, thin, egui::StrokeKind::Middle);
        }
    }
    let _ = pos2;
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
