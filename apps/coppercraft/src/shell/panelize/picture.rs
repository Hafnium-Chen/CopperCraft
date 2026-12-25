//! The panel at a glance, for the Panelize window's preview: the material that is left once the
//! gaps are routed, with its holes, fiducials, V-scores and the text on its strips.

use crate::view::{NM_PER_MIL, Xf, fill_ring};
use coppercraft_model::geom::{Coord, Point, Rect};
use coppercraft_model::panel::ring;
use coppercraft_model::pcb::{Board, Item, Kind, Layer};
use egui::{Align2, Color32, FontId, Shape, Stroke, pos2, vec2};

/// Behind the panel, in its holes and where it is routed away.
pub(super) const GROUND: Color32 = Color32::from_rgb(0x1C, 0x1D, 0x22);
const BOARD: Color32 = Color32::from_rgb(0x24, 0x66, 0x3B);
const EDGE: Color32 = Color32::from_rgb(0x3C, 0x8A, 0x57);

/// Draw `panel`, its text filled in, in `area`; `child` is the board it holds copies of.
pub(super) fn draw(p: &egui::Painter, area: egui::Rect, panel: &Board, child: &Board) {
    let outline = ring(&panel.outline);
    let bb: Rect = outline.iter().copied().collect();
    if bb.width() <= 0 || bb.height() <= 0 {
        return;
    }
    let (w, h, mid) = (bb.width() as f32 / NM_PER_MIL, bb.height() as f32 / NM_PER_MIL, bb.centre());
    let xf = Xf { screen: area.center(), centre: pos2(mid.x as f32 / NM_PER_MIL, mid.y as f32 / NM_PER_MIL), zoom: (area.width() / w).min(area.height() / h) };
    fill_ring(p, &xf, &outline, BOARD);
    for c in &panel.cutouts {
        let r = ring(c);
        if r.len() > 2 {
            fill_ring(p, &xf, &r, GROUND);
        }
    }
    let child_ring = ring(&child.outline);
    // The holes large enough to see: a board's mounting holes, not its vias.
    let hole_of = |i: &Item| if let Kind::Pad(p) = &i.kind { Some((p.at, p.hole.as_ref()?.diameter)).filter(|h| h.1 >= 1_500_000) } else { None };
    let own = child.items.iter().filter_map(|i| hole_of(i));
    let holes: Vec<(Point, Coord)> = own.chain(child.components.iter().flat_map(|c| c.footprint.items.iter().filter_map(hole_of).map(|(at, d)| (c.placement.apply(at), d)))).collect();
    let mut n = 0;
    for a in &panel.arrays {
        for at in coppercraft_model::panel::copies(a) {
            let r: Vec<Point> = child_ring.iter().map(|q| at.apply(*q)).collect();
            p.add(Shape::closed_line(r.iter().map(|q| xf.p(*q)).collect(), Stroke::new(1.0, EDGE)));
            for (h, across) in &holes {
                hole(p, &xf, at.apply(*h), *across);
            }
            n += 1;
            let b: Rect = r.into_iter().collect();
            name(p, &xf, b, &child.name, n);
        }
    }
    for i in &panel.items {
        match &i.kind {
            Kind::Track { layer: Layer::VSCORE, a, b, .. } => {
                p.add(Shape::dashed_line(&[xf.p(*a), xf.p(*b)], Stroke::new(1.2, Color32::from_rgb(0xE0, 0x50, 0x40)), 5.0, 4.0));
            }
            Kind::Pad(pad) if pad.name == "Fiducial" => {
                p.circle_filled(xf.p(pad.at), (xf.len(pad.size.x) / 2.0).max(2.0), Color32::from_rgb(0xD8, 0xB0, 0x40));
            }
            Kind::Pad(pad) if pad.hole.is_some() => hole(p, &xf, pad.at, pad.hole.as_ref().map_or(0, |h| h.diameter)),
            Kind::Text(t) if matches!(t.layer, Layer::TopOverlay | Layer::BottomOverlay) => {
                // The far side's silkscreen shows through, faint.
                let ink = if t.layer == Layer::TopOverlay { Color32::WHITE } else { Color32::from_white_alpha(0x60) };
                let pen = Stroke::new(xf.len(t.stroke).clamp(0.7, 3.0), ink);
                p.extend(coppercraft_gerber::font::board_text(t).into_iter().map(|(a, b)| Shape::line_segment([xf.p(a), xf.p(b)], pen)));
            }
            _ => {}
        }
    }
}

fn hole(p: &egui::Painter, xf: &Xf, at: Point, across: Coord) {
    p.circle_filled(xf.p(at), (xf.len(across) / 2.0).max(0.8), GROUND);
}

/// The board's name on copy `n`, or the number where there is no room for the name.
fn name(p: &egui::Painter, xf: &Xf, copy: Rect, name: &str, n: usize) {
    let room = vec2(xf.len(copy.width()) - 8.0, xf.len(copy.height()) - 4.0);
    let ink = Color32::from_gray(0xE0);
    let long = p.layout_no_wrap(name.to_string(), FontId::proportional(14.0), ink);
    let text = if long.size().x <= room.x && long.size().y <= room.y { long } else { p.layout_no_wrap(n.to_string(), FontId::proportional(12.0), ink) };
    let at = Align2::CENTER_CENTER.anchor_size(xf.p(copy.centre()), text.size()).min;
    p.galley(at, text, ink);
}
