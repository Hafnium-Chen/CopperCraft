//! Place > Dimension > Linear Dimension: a measured distance drawn on a mechanical layer as
//! extension lines, a dimension line with arrowheads and its value, so the fab drawing and the
//! mechanical layers carry it. The pieces are plain lines and text: they plot like any other
//! mechanical artwork and select, move or delete as a group by the ids returned.

use super::board::{LayerArg, layer, push};
use super::{Len, P};
use crate::{Command, Error, params};
use cf_model::geom::{Coord, Point, mm, pt, to_mm};
use cf_model::pcb;
use serde::Deserialize;
use serde_json::{Value, json};

pub fn all() -> Vec<&'static Command> {
    vec![&PCB_PLACE_DIMENSION]
}

/// The straight pieces and the label of a linear dimension from `a` to `b` measured along `u`
/// (a unit vector), with the dimension line `offset` to the left of `u`.
pub struct Drawing {
    pub lines: Vec<(Point, Point)>,
    /// Lower left corner of the label and its angle in degrees.
    pub label: (Point, f64),
    pub length: Coord,
}

fn at(p: Point, d: (f64, f64), k: f64) -> Point {
    p + pt((d.0 * k).round() as Coord, (d.1 * k).round() as Coord)
}

/// Lay out a dimension; `text_width` is the label's width so it can be centred.
pub fn draw(a: Point, b: Point, u: (f64, f64), offset: Coord, arrow: Coord, text_width: Coord) -> Drawing {
    let n = (-u.1, u.0);
    let along = (b - a).x as f64 * u.0 + (b - a).y as f64 * u.1;
    let off = offset as f64;
    // The dimension line runs from p1 (level with a) to p2 (level with b) at `offset` from a.
    let p1 = at(a, n, off);
    let p2 = at(p1, u, along);
    let side = if off < 0.0 { -1.0 } else { 1.0 };
    let gap = mm(0.5) as f64;
    let over = mm(1.0) as f64;
    let mut lines = vec![];
    // Extension lines: from a little off each point to a little past the dimension line.
    for (from, to) in [(a, p1), (b, p2)] {
        let d = (to - from).x as f64 * n.0 + (to - from).y as f64 * n.1;
        if d.abs() > gap {
            lines.push((at(from, n, gap * d.signum()), at(to, n, over * side)));
        }
    }
    lines.push((p1, p2));
    // Arrowheads point outward to the extension lines; outside the line when it is too short.
    let dir = along.signum();
    let len = arrow as f64;
    let inward = if along.abs() > 2.5 * len { 1.0 } else { -1.0 };
    for (tip, s) in [(p1, dir * inward), (p2, -dir * inward)] {
        for t in [0.35, -0.35] {
            let back = (u.0 * s * len + n.0 * t * len, u.1 * s * len + n.1 * t * len);
            lines.push((tip, at(tip, back, 1.0)));
        }
    }
    // The label reads left to right (or bottom to top), centred on the line, on its outer side.
    let mut ang = u.1.atan2(u.0).to_degrees();
    let mut ru = u;
    if !(-90.0 + 1e-6..=90.0 + 1e-6).contains(&ang) {
        ang = if ang > 0.0 { ang - 180.0 } else { ang + 180.0 };
        ru = (-u.0, -u.1);
    }
    let up = (-ru.1, ru.0);
    let mid = at(p1, u, along / 2.0);
    let lift = mm(0.3) as f64;
    let mut corner = at(mid, ru, -(text_width as f64) / 2.0);
    // Below the line when the outer side is the label's down side.
    let outer = up.0 * n.0 * side + up.1 * n.1 * side;
    corner = if outer >= 0.0 { at(corner, up, lift) } else { at(corner, up, -lift - mm(1.0) as f64) };
    Drawing { lines, label: (corner, ang), length: along.abs().round() as Coord }
}

fn label(length: Coord, unit: &str, precision: usize) -> String {
    match unit {
        "mil" => format!("{:.*} mil", precision, length as f64 / 25_400.0),
        "in" => format!("{:.*} in", precision.max(3), length as f64 / 25_400_000.0),
        _ => format!("{:.*} mm", precision, to_mm(length)),
    }
}

cmd!(PCB_PLACE_DIMENSION, "pcb.place.dimension", "Linear Dimension", "Measure from `a` to `b` and draw it on a mechanical layer (Mechanical 1 unless `layer` says otherwise) for the fab drawing: extension lines, a dimension line with arrowheads and the value. `direction` is \"horizontal\", \"vertical\" or \"aligned\" (along a to b; the default is horizontal or vertical when a and b line up, else aligned). `offset` moves the dimension line off the first point: up for horizontal, left for vertical, left of a-to-b for aligned (negative for the other side; default 3 mm). `unit` is mm, mil or in. Returns the measured `value` and the `ids` of its pieces.", edits: true,
    example: json!({"board": 0, "a": [0, 0], "b": ["25mm", 0], "offset": "-3mm", "direction": "horizontal"}),
    run: |s, v| {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct A { #[serde(default)] board: usize, a: P, b: P, offset: Option<Len>, direction: Option<String>, layer: Option<LayerArg>, unit: Option<String>, precision: Option<usize>, text_height: Option<Len>, line_width: Option<Len>, text: Option<String> }
        let a: A = params("pcb.place.dimension", v)?;
        let bd = s.project.boards.get(a.board).ok_or_else(|| Error::Refused(format!("no board {}", a.board)))?;
        let l = layer(bd, a.layer.as_ref().unwrap_or(&LayerArg::S("mechanical1".into())))?;
        if matches!(l, pcb::Layer::Copper(_) | pcb::Layer::Plane(_) | pcb::Layer::MultiLayer) {
            return Err(Error::Refused("a dimension on copper would be etched: put it on a mechanical layer (\"mechanical1\") or an overlay".into()));
        }
        let (p, q) = (a.a.pt(), a.b.pt());
        let d = q - p;
        let u = match a.direction.as_deref().map(|x| x.to_ascii_lowercase()) {
            None if d.y == 0 => (1.0, 0.0),
            None if d.x == 0 => (0.0, 1.0),
            None => {
                let h = (d.x as f64).hypot(d.y as f64);
                (d.x as f64 / h, d.y as f64 / h)
            }
            Some(x) => match x.as_str() {
                "horizontal" | "x" => (1.0, 0.0),
                "vertical" | "y" => (0.0, 1.0),
                "aligned" => {
                    let h = (d.x as f64).hypot(d.y as f64);
                    if h < 1.0 {
                        return Err(Error::Refused("a and b are the same point: pick two different points".into()));
                    }
                    (d.x as f64 / h, d.y as f64 / h)
                }
                x => return Err(Error::Refused(format!("direction `{x}` is not one (use horizontal, vertical or aligned)"))),
            },
        };
        // Horizontal and vertical measure left to right and bottom to top, whatever the click order.
        let (p, q) = if d.x as f64 * u.0 + d.y as f64 * u.1 < 0.0 { (q, p) } else { (p, q) };
        let length = ((q - p).x as f64 * u.0 + (q - p).y as f64 * u.1).abs();
        if length < mm(0.01) as f64 {
            return Err(Error::Refused("the two points are level in that direction, so there is nothing to measure (pick another direction or point)".into()));
        }
        let unit = a.unit.as_deref().unwrap_or("mm").to_ascii_lowercase();
        if !["mm", "mil", "in"].contains(&unit.as_str()) {
            return Err(Error::Refused(format!("unit `{unit}` is not one (use mm, mil or in)")));
        }
        let height = a.text_height.map_or(mm(1.0), |h| h.0);
        let width = a.line_width.map_or(mm(0.1), |w| w.0);
        if height <= 0 || width <= 0 {
            return Err(Error::Refused("text_height and line_width must be more than 0".into()));
        }
        let text = a.text.clone().unwrap_or_else(|| label(length.round() as Coord, &unit, a.precision.unwrap_or(2)));
        let tw = cf_gerber::font::strokes(&text, height, false).iter().flat_map(|(p, q)| [p.x, q.x]).max().unwrap_or(0);
        let offset = a.offset.map_or(mm(3.0), |o| o.0);
        let dr = draw(p, q, u, offset, mm(1.0).min(height), tw);
        let mut ids = vec![];
        for (x, y) in dr.lines {
            let r = push(s, a.board, None, pcb::Kind::Track { layer: l, a: x, b: y, width })?;
            ids.push(r["id"].clone());
        }
        let stroke = (height / 8).max(mm(0.1).min(width));
        let r = push(s, a.board, None, pcb::Kind::Text(pcb::Text { layer: l, at: dr.label.0, text: text.clone(), height, stroke, angle: dr.label.1, mirror: false }))?;
        ids.push(r["id"].clone());
        Ok(json!({"value": text, "length_mm": to_mm(dr.length), "ids": Value::Array(ids)}))
    });

#[cfg(test)]
mod tests {
    use crate::Session;
    use cf_model::pcb::{Kind, Layer};
    use serde_json::json;

    #[test]
    fn a_linear_dimension_measures_and_lands_on_mechanical_1() {
        let mut s = Session::default();
        s.run("pcb.board.add", json!({"name": "B"})).unwrap();
        let r = s.run("pcb.place.dimension", json!({"board": 0, "a": [0, 0], "b": ["25.4mm", "3mm"], "direction": "horizontal", "offset": "-4mm"})).unwrap();
        assert_eq!(r["value"], "25.40 mm", "{r:#}");
        let ids: Vec<u64> = r["ids"].as_array().unwrap().iter().map(|i| i.as_u64().unwrap()).collect();
        let b = &s.project.boards[0];
        let parts: Vec<_> = b.items.iter().filter(|i| ids.contains(&i.id.0)).collect();
        // Two extension lines, the dimension line, four arrowhead strokes and the label.
        assert_eq!(parts.len(), 8);
        assert!(parts.iter().all(|i| match &i.kind {
            Kind::Track { layer, .. } => *layer == Layer::Mechanical(1),
            Kind::Text(t) => t.layer == Layer::Mechanical(1) && t.text == "25.40 mm" && t.angle == 0.0,
            _ => false,
        }));
        // The dimension line sits 4 mm below the lower point and spans the full 25.4 mm.
        let y = cf_model::geom::mm(-4.0);
        assert!(parts.iter().any(|i| matches!(&i.kind, Kind::Track { a, b, .. } if a.y == y && b.y == y && (b.x - a.x).abs() == cf_model::geom::mm(25.4))));
        // The label (anchored bottom left, as Gerber plots it) is centred on the line, below it.
        let t = parts.iter().find_map(|i| if let Kind::Text(t) = &i.kind { Some(t.clone()) } else { None }).unwrap();
        let w = cf_gerber::font::strokes(&t.text, t.height, false).iter().flat_map(|(p, q)| [p.x, q.x]).max().unwrap();
        assert!((t.at.x + w / 2 - cf_model::geom::mm(12.7)).abs() <= 1, "label not centred: {:?} width {w}", t.at);
        assert!(t.at.y + t.height < y, "label overlaps the line: {:?}", t.at);
        // Vertical in mil, clicked top first; aligned along a diagonal.
        let v = s.run("pcb.place.dimension", json!({"board": 0, "a": [0, "10mm"], "b": [0, 0], "unit": "mil", "precision": 0})).unwrap();
        assert_eq!(v["value"], "394 mil");
        let d = s.run("pcb.place.dimension", json!({"board": 0, "a": [0, 0], "b": ["3mm", "4mm"], "layer": "mechanical13"})).unwrap();
        assert_eq!(d["value"], "5.00 mm");
        let e = s.run("pcb.place.dimension", json!({"board": 0, "a": [0, 0], "b": ["3mm", 0], "layer": "top"})).unwrap_err().to_string();
        assert!(e.contains("mechanical"), "{e}");
        let e = s.run("pcb.place.dimension", json!({"board": 0, "a": [0, 0], "b": [0, "3mm"], "direction": "horizontal"})).unwrap_err().to_string();
        assert!(e.contains("nothing to measure"), "{e}");
    }
}
