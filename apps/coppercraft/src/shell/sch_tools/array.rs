//! Paste Array on a sheet, as Altium's Smart Paste array: rows down a column and columns across,
//! the pitch fitted to what was copied (labels included) unless typed, and every copy's box
//! following the cursor before the click.

use crate::view;
use coppercraft_model::geom::{Coord, Point, Rect, pt};
use coppercraft_model::sch;
use egui::{Color32, Stroke, StrokeKind};
use serde_json::Value;

const MIL: Coord = 25_400;

/// Each copied item's box, relative to the clipboard's reference point. A part's box takes in its
/// designator and comment, so fitted copies never print over each other.
pub fn boxes(clip: &Value) -> Vec<Rect> {
    // The reference point is {x, y} from edit.copy, or [x, y] once a reference click set it.
    let n = |v: &Value| v.as_i64().unwrap_or(0);
    let at = match &clip["at"] {
        Value::Array(a) if a.len() == 2 => pt(n(&a[0]), n(&a[1])),
        v => pt(n(&v["x"]), n(&v["y"])),
    };
    let Ok(items) = serde_json::from_value::<Vec<sch::Item>>(clip["sheet_items"].clone()) else { return vec![] };
    let back = |r: Rect| Rect { min: r.min - at, max: r.max - at };
    items
        .iter()
        .map(|i| {
            let mut r = view::sheet_item_box(i);
            if let sch::Kind::Component(p) = &i.kind {
                let (d, v) = sch::component_labels(p);
                for l in std::iter::once(d).chain(v).filter(|l| !l.text.is_empty()) {
                    r = r.union(sch::label_rect(&l));
                }
            }
            back(r)
        })
        .collect()
}

/// The row step (down) and column step (right) in mil that clear the copy by one 100 mil grid.
pub fn fit(boxes: &[Rect]) -> ([i64; 2], i64) {
    let Some(r) = boxes.iter().copied().reduce(Rect::union) else { return ([0, -100], 100) };
    let up = |l: Coord| (l + 100 * MIL - 1) / (100 * MIL) * 100 + 100;
    ([0, -up(r.height())], up(r.width()))
}

/// Where each copy's reference point lands, down each column first.
pub fn spots(at: Point, count: u32, step: [i64; 2], cols: u32, col_step: i64) -> Vec<Point> {
    (0..cols.max(1)).flat_map(|c| (0..count.max(1)).map(move |r| at + pt((step[0] * r as i64 + col_step * c as i64) * MIL, step[1] * r as i64 * MIL))).collect()
}

/// The copies' boxes at the cursor, the first one bolder.
pub fn draw(p: &egui::Painter, xf: &view::Xf, boxes: &[Rect], spots: &[Point]) {
    let navy = Color32::from_rgb(0x00, 0x00, 0x80);
    for (k, &q) in spots.iter().enumerate() {
        let stroke = Stroke::new(if k == 0 { 1.5 } else { 1.0 }, navy.gamma_multiply(if k == 0 { 1.0 } else { 0.55 }));
        for b in boxes {
            p.rect_stroke(egui::Rect::from_two_pos(xf.p(q + b.min), xf.p(q + b.max)), 0.0, stroke, StrokeKind::Middle);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn copies_are_spaced_by_their_box_and_go_down_each_column_first() {
        let r = |w: Coord, h: Coord| Rect::new(pt(0, 0), pt(w * MIL, h * MIL));
        assert_eq!(fit(&[r(250, 300)]), ([0, -400], 400));
        assert_eq!(fit(&[r(50, 10), r(400, 10)]), ([0, -200], 500));
        assert_eq!(fit(&[]), ([0, -100], 100));
        let at = pt(1000 * MIL, 1000 * MIL);
        let s = spots(at, 2, [0, -400], 2, 500);
        assert_eq!(s, vec![at, at + pt(0, -400 * MIL), at + pt(500 * MIL, 0), at + pt(500 * MIL, -400 * MIL)]);
        assert!(boxes(&json!({"kind": "board"})).is_empty());
    }
}
