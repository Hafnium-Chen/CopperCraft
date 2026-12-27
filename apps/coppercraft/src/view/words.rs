//! Where the letters of sheet text really are on screen: the box they are clicked and marked by.

use super::{SheetCache, Xf};
use coppercraft_model::geom::{Coord, Point, Rect, pt};
use coppercraft_model::part_text::{self, COMMENT_TEXT, DESIGNATOR_TEXT};
use coppercraft_model::pcb::TextFont;
use coppercraft_model::sch::{self, LabelPlace};
use coppercraft_model::sch_look::{self, PowerLook};
use egui::{Align, Align2, Color32, Stroke};

/// The letter widths of egui's default font (Ubuntu Light), which the canvas draws the default
/// sheet font in, for ASCII 32..=126 in 1/1000 of the text's size. The PDF uses Arial's.
const ADVANCE: [u16; 95] = [
    228, 274, 392, 653, 564, 831, 648, 240, 310, 310, 472, 564, 246, 282, 246, 359, 564, 564, 564, 564, 564, 564, 564, 564, 564, 564, 246, 246, 564, 564, 564, 380, 940, 641, 630, 609, 702, 555, 520, 658, 692, 248, 487, 599, 502, 865, 709, 774, 592, 774, 618, 517, 548, 680, 624, 921, 608, 569, 560, 310, 359, 310, 564, 490, 376, 509, 583, 460, 583, 548, 376, 573, 569, 237, 237, 495, 255, 863, 569, 582, 583, 583, 374, 428, 387, 569, 480, 775, 499, 474, 455, 319, 262, 319, 564,
];

/// The room that font leaves above its capitals, and as much below its baseline, as a part of its size.
const ROOM: f32 = 0.225;

/// How far up the canvas moves a line of the default font set by `anchor`, as a part of its size, so
/// that its letters stand where [`sch::text_baseline`] has them and not where egui's line box does.
pub(super) fn rise(anchor: Align2) -> f32 {
    match anchor.y() {
        Align::Min => ROOM,
        Align::Center => 0.0,
        Align::Max => (sch::EM * sch::DESCENT) as f32 - ROOM,
    }
}

/// The box the letters of `l` cover on the canvas, drawn in `font`.
pub fn label_box(font: &TextFont, l: &LabelPlace) -> Rect {
    let width = match font {
        TextFont::TrueType { family, bold, italic } => coppercraft_gerber::ttf::advance_styled(&l.text, family, *bold, *italic, l.size),
        _ => {
            let part = |c: char| if (' '..='~').contains(&c) { ADVANCE[c as usize - 32] } else { 564 };
            l.text.chars().map(|c| Coord::from(part(c))).sum::<Coord>() * l.size / 1000
        }
    };
    sch::label_rect_wide(l, width)
}

/// How far letters such as f and l stand above the capitals, as a part of their em.
const TALL: f64 = 0.1;

/// [`label_box`] with room for the tails of letters such as g, on the side of the baseline they hang
/// from, and for letters taller than the capitals where there are any.
pub fn tailed_box(font: &TextFont, l: &LabelPlace) -> Rect {
    let turned = if l.flipped { l.angle + 180.0 } else { l.angle };
    let r = label_box(font, l);
    let tall = if l.text.contains(['b', 'd', 'f', 'h', 'i', 'j', 'k', 'l', 't']) { TALL } else { 0.0 };
    [-sch::DESCENT, tall].into_iter().fold(r, |all, em| {
        let out = pt(0, (l.size as f64 * sch::EM * em).round() as Coord).rotated(turned);
        all.union(Rect::new(r.min + out, r.max + out))
    })
}

/// A net label's letters as [`label_box`] takes them, without the marks for its overbars.
fn net_label_place(l: &sch::Label) -> LabelPlace {
    let (angle, anchor) = l.readable();
    LabelPlace { text: sch::parse_overbar(&l.text).0, at: l.box_bottom(), anchor, size: l.height(), angle, flipped: false }
}

/// The box of a net label's letters, down to its connection point.
pub(super) fn net_label_box(l: &sch::Label) -> Rect {
    let mut r = label_box(&l.font, &net_label_place(l));
    r.add(l.at);
    r
}

/// The box a selected net label is marked by.
pub(super) fn net_label_mark(l: &sch::Label) -> Rect {
    net_label_box(l).union(tailed_box(&l.font, &net_label_place(l)))
}

/// Where the net name of a power port drawn as `look` stands.
pub(super) fn power_name(pp: &sch::PowerPort, look: &PowerLook) -> LabelPlace {
    let h = pp.font.height();
    // In the stroke font the look places the baseline itself, so take back the descent.
    let on_line = pp.font.face.is_stroke() && look.anchor.1 < 0.25;
    let at = look.label - pt(0, if on_line { coppercraft_gerber::ttf::descent(&pp.font.face, h) } else { 0 });
    LabelPlace { text: pp.net.clone(), at, anchor: look.anchor, size: h, angle: 0.0, flipped: false }
}

/// The box of a power port as drawn: its lines, ring and net name.
pub(super) fn power_port_box(pp: &sch::PowerPort) -> Rect {
    let look = sch_look::power_port(pp);
    let mut r: Rect = look.lines.iter().flatten().copied().collect();
    if let Some((c, radius)) = look.ring {
        r = r.union(Rect::new(c, c).inflate(radius));
    }
    if pp.show_net && !pp.net.is_empty() {
        r = r.union(label_box(&pp.font.face, &LabelPlace { text: sch::parse_overbar(&pp.net).0, ..power_name(pp, &look) }));
    }
    r
}

/// The mark of a selected or pointed-at text: a box a little outside `r`, its letters with their
/// tails, with a light fill, as strong as `color`.
pub fn text_mark(p: &egui::Painter, xf: &Xf, r: Rect, color: Color32) {
    let r = egui::Rect::from_two_pos(xf.p(r.min), xf.p(r.max));
    let r = r.expand((0.08 * r.width().min(r.height())).clamp(1.0, 4.0));
    let color = color.to_srgba_unmultiplied();
    let of = |a: u8| Color32::from_rgba_unmultiplied(color[0], color[1], color[2], a);
    p.rect(r, 0.0, of(color[3] / 2), Stroke::new(1.5, of(color[3].saturating_mul(2))), egui::StrokeKind::Outside);
}

/// The box of the designator or comment under `q`, from the places the canvas keeps for them.
pub fn hovered_label(cache: &SheetCache, sheet: &sch::Sheet, q: Point, tol: Coord) -> Option<Rect> {
    sheet.items.iter().enumerate().rev().find_map(|(i, item)| {
        let sch::Kind::Component(c) = &item.kind else { return None };
        let (d, v) = cache.labels.get(i)?.as_ref()?;
        let on = |l: &LabelPlace, which| (!l.text.is_empty() && label_box(&part_text::get(c, which).font, l).inflate(tol).contains(q)).then(|| tailed_box(&part_text::get(c, which).font, l));
        on(d, DESIGNATOR_TEXT).or_else(|| on(v.as_ref()?, COMMENT_TEXT))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::{align, text_in};
    use coppercraft_model::sch::Justify;
    use egui::{Pos2, Shape};

    /// The letters of the text shapes in `shapes`, as drawn: the box round their ink, turned with them.
    fn ink(shapes: &[Shape]) -> egui::Rect {
        let mut r = egui::Rect::NOTHING;
        for s in shapes {
            match s {
                Shape::Text(t) => {
                    let turn = egui::emath::Rot2::from_angle(t.angle);
                    let at = |q: Pos2| t.pos + turn * q.to_vec2();
                    for row in &t.galley.rows {
                        for v in &row.visuals.mesh.vertices {
                            r.extend_with(at(row.pos + v.pos.to_vec2()));
                        }
                    }
                }
                Shape::Mesh(m) => m.vertices.iter().for_each(|v| r.extend_with(v.pos)),
                _ => {}
            }
        }
        r
    }

    /// The box a text is clicked and marked by is the box its letters are drawn in.
    #[test]
    fn a_labels_box_is_round_the_letters_drawn() {
        let xf = Xf { screen: Pos2::new(400.0, 400.0), centre: Pos2::ZERO, zoom: 1.0 };
        let h: Coord = 1_800_000;
        // No text starts or ends in a 1: that digit carries a fifth of its height in blank beside it.
        let mut wrong = vec![];
        for font in [TextFont::Stroke, TextFont::TrueType { family: "Arial".into(), bold: false, italic: false }] {
            for text in ["24MHZ", "R2", "VCC3V3", "220NF", "USB_DP"] {
                for angle in [0.0, 90.0, 180.0, 270.0] {
                    for anchor in [(0.0, 0.0), (0.5, 0.5), (1.0, 1.0), (0.0, 1.0), (1.0, 0.0)] {
                        let l = sch::LabelPlace { text: text.into(), at: pt(0, 0), anchor, size: h, angle, flipped: false };
                        let drawn = ink(&crate::view::tests::scene(|p| text_in(p, &xf, &font, l.at, text, h, align(anchor), angle, Color32::BLACK)));
                        let r = label_box(&font, &l);
                        let want = egui::Rect::from_two_pos(xf.p(r.min), xf.p(r.max));
                        let px = xf.len(h);
                        let off = [drawn.min.x - want.min.x, drawn.min.y - want.min.y, drawn.max.x - want.max.x, drawn.max.y - want.max.y].map(|d| d / px);
                        let hang = if text.contains('_') { 0.3 } else { 0.1 };
                        if off.iter().any(|d| d.abs() > hang) {
                            wrong.push(format!("{text} at {angle}, {anchor:?}, default font {}: off by {off:.2?} of its height", font.is_stroke()));
                        }
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    /// Free text turned half round reads upright on the canvas, as in the PDF and in Altium, inside its box.
    #[test]
    fn upside_down_free_text_reads_upright() {
        let xf = Xf { screen: Pos2::new(400.0, 400.0), centre: Pos2::ZERO, zoom: 1.0 };
        for (justify, angle, reads) in [(Justify::BottomLeft, 180.0, 0.0), (Justify::TopRight, 180.0, 0.0), (Justify::MiddleCentre, 180.0, 0.0), (Justify::BottomLeft, 0.0, 0.0), (Justify::BottomLeft, 270.0, 90.0_f32)] {
            let t = sch::Text { at: pt(0, 0), text: "VCC3V3".into(), size: 2_540_000, angle, justify, font: TextFont::Stroke };
            let shapes = crate::view::tests::scene(|p| crate::view::sheet_draw::free_text(p, &xf, &t, &t.text, Color32::BLACK));
            let turn = shapes.iter().find_map(|s| if let Shape::Text(t) = s { Some(-t.angle.to_degrees()) } else { None });
            assert!((turn.unwrap() - reads).abs() < 0.01, "{angle}: drawn at {turn:?}");
            let r = label_box(&t.font, &t.place());
            let want = egui::Rect::from_two_pos(xf.p(r.min), xf.p(r.max)).expand(0.15 * xf.len(t.size));
            assert!(want.contains_rect(ink(&shapes)), "{justify:?} at {angle}: {:?} not in {want:?}", ink(&shapes));
        }
    }

    /// Selected free text, net labels and power names all get the same box, round their letters.
    #[test]
    fn every_selected_text_is_marked_with_a_box() {
        let xf = Xf { screen: Pos2::new(400.0, 400.0), centre: Pos2::ZERO, zoom: 1.0 };
        let label = sch::Label { at: pt(0, 0), text: "SPI_CLK".into(), angle: 0.0, size: 0, justify: Default::default(), font: TextFont::Stroke };
        let words = sch::Text { at: pt(0, 0), text: "Fit for test only".into(), size: 10, angle: 90.0, justify: Default::default(), font: TextFont::Stroke };
        let power = sch::PowerPort { net: "VCC".into(), show_net: true, angle: 90.0, ..Default::default() };
        for kind in [sch::Kind::NetLabel(label), sch::Kind::Text(words), sch::Kind::PowerPort(power)] {
            let sheet = sch::Sheet { items: vec![sch::Item { id: coppercraft_model::Id(1), origin: None, style: Default::default(), kind }.into()], ..Default::default() };
            let draw = |ids: &[u64]| crate::view::tests::scene(|p| crate::view::sheet_glow(p, &xf, &SheetCache::default(), &sheet, ids, Color32::from_rgba_unmultiplied(0, 0xB4, 0xFF, 130), 2.5));
            let marked = draw(&[1]);
            let boxes: Vec<_> = marked.iter().filter_map(|s| if let Shape::Rect(r) = s { Some(r) } else { None }).collect();
            assert_eq!(boxes.len(), 1, "{:?}", sheet.items[0].kind);
            // Its line is drawn outside it.
            let (mark, letters) = (boxes[0].rect.expand(boxes[0].stroke.width), ink(&marked));
            assert!(boxes[0].fill.a() > 0 && mark.contains_rect(letters), "{mark:?} is not round {letters:?}, {:?}", sheet.items[0].kind);
            assert!(draw(&[]).is_empty());
        }
    }

    /// The mark stands as far out on every side, so a label on a wire is not boxed well past the wire.
    #[test]
    fn a_net_labels_mark_is_close_and_even() {
        for zoom in [0.1, 0.4, 1.0, 4.0] {
            let xf = Xf { screen: Pos2::new(400.0, 400.0), centre: Pos2::ZERO, zoom };
            for angle in [0.0, 90.0, 180.0, 270.0] {
                let l = sch::Label { at: pt(0, 0), text: "PWR_K".into(), angle, size: 0, justify: Default::default(), font: TextFont::Stroke };
                let (r, mark) = (net_label_box(&l), net_label_mark(&l));
                let shapes = crate::view::tests::scene(|p| text_mark(p, &xf, mark, Color32::BLUE));
                let drawn = shapes.iter().find_map(|s| if let Shape::Rect(r) = s { Some(r.rect) } else { None }).unwrap();
                let letters = egui::Rect::from_two_pos(xf.p(r.min), xf.p(r.max));
                let out = [letters.min.x - drawn.min.x, letters.min.y - drawn.min.y, drawn.max.x - letters.max.x, drawn.max.y - letters.max.y];
                let even = out.iter().all(|d| (d - out[0]).abs() < 0.05);
                assert!(even && (0.9..=4.1).contains(&out[0]), "{angle} at zoom {zoom}: {out:?}");
            }
        }
    }

    /// Long free text is picked by any of its letters, not only near the point it is set by.
    #[test]
    fn free_text_is_picked_anywhere_along_it() {
        let t = sch::Text { at: pt(0, 0), text: "Fit for test only".into(), size: 10, angle: 0.0, justify: Default::default(), font: TextFont::Stroke };
        let r = label_box(&t.font, &t.place());
        let sheet = sch::Sheet { items: vec![sch::Item { id: coppercraft_model::Id(1), origin: None, style: Default::default(), kind: sch::Kind::Text(t) }.into()], ..Default::default() };
        let pick = |x| crate::view::pick_sheet(&sheet, pt(x, r.centre().y), 0);
        assert_eq!((pick(r.max.x - 100_000), pick(r.max.x + 500_000)), (Some(1), None));
    }
}
