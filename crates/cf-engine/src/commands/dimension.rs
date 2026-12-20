//! Place > Dimension: linear, angular, radial and leader dimensions drawn on a mechanical layer
//! as extension lines, dimension lines or arcs with arrowheads and their value, so the fab
//! drawing and the mechanical layers carry them. The pieces are plain lines and text: they plot like any other
//! mechanical artwork and select, move or delete as a group by the ids returned.

use super::board::{LayerArg, layer, push};
use super::{Len, P};
use crate::{Command, Error, params};
use cf_model::geom::{Arc, Coord, Point, mm, pt, to_mm};
use cf_model::pcb;
use serde::Deserialize;
use serde_json::{Value, json};

pub fn all() -> Vec<&'static Command> {
    vec![&PCB_PLACE_DIMENSION, &PCB_PLACE_ANGULAR, &PCB_PLACE_RADIAL, &PCB_PLACE_LEADER]
}

/// The straight pieces and the label of a linear dimension from `a` to `b` measured along `u`
/// (a unit vector), with the dimension line `offset` to the left of `u`.
pub struct Drawing {
    pub lines: Vec<(Point, Point)>,
    /// Lower left corner of the label and its angle in degrees.
    pub label: (Point, f64),
    pub length: Coord,
}

pub(super) fn at(p: Point, d: (f64, f64), k: f64) -> Point {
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

pub(super) fn label(length: Coord, unit: &str, precision: usize) -> String {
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
        let st = style(s, a.board, a.layer.as_ref(), a.text_height, a.line_width)?;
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
        let text = a.text.clone().unwrap_or_else(|| label(length.round() as Coord, &unit, a.precision.unwrap_or(2)));
        let offset = a.offset.map_or(mm(3.0), |o| o.0);
        let dr = draw(p, q, u, offset, mm(1.0).min(st.height), text_width(&text, st.height));
        let ids = emit(s, a.board, &st, dr.lines, vec![], dr.label, &text)?;
        Ok(json!({"value": text, "length_mm": to_mm(dr.length), "ids": Value::Array(ids)}))
    });

/// Layer, text height and line width shared by every dimension kind.
pub(super) struct Style {
    pub(super) layer: pcb::Layer,
    pub(super) height: Coord,
    pub(super) width: Coord,
}

pub(super) fn style(s: &crate::Session, board: usize, layer_arg: Option<&LayerArg>, text_height: Option<Len>, line_width: Option<Len>) -> crate::Result<Style> {
    let bd = s.project.boards.get(board).ok_or_else(|| Error::Refused(format!("no board {board}")))?;
    let l = layer(bd, layer_arg.unwrap_or(&LayerArg::S("mechanical1".into())))?;
    if matches!(l, pcb::Layer::Copper(_) | pcb::Layer::Plane(_) | pcb::Layer::MultiLayer) {
        return Err(Error::Refused("a dimension on copper would be etched: put it on a mechanical layer (\"mechanical1\") or an overlay".into()));
    }
    let (height, width) = (text_height.map_or(mm(1.0), |h| h.0), line_width.map_or(mm(0.1), |w| w.0));
    if height <= 0 || width <= 0 {
        return Err(Error::Refused("text_height and line_width must be more than 0".into()));
    }
    Ok(Style { layer: l, height, width })
}

pub(super) fn text_width(text: &str, height: Coord) -> Coord {
    cf_gerber::font::strokes(text, height, false).iter().flat_map(|(p, q)| [p.x, q.x]).max().unwrap_or(0)
}

/// Push the lines, arcs and label of one dimension; returns their ids.
pub(super) fn emit(s: &mut crate::Session, board: usize, st: &Style, lines: Vec<(Point, Point)>, arcs: Vec<Arc>, label: (Point, f64), text: &str) -> crate::Result<Vec<Value>> {
    let mut ids = vec![];
    for (x, y) in lines {
        ids.push(push(s, board, None, pcb::Kind::Track { layer: st.layer, a: x, b: y, width: st.width })?["id"].clone());
    }
    for arc in arcs {
        ids.push(push(s, board, None, pcb::Kind::Arc { layer: st.layer, arc, width: st.width })?["id"].clone());
    }
    let stroke = (st.height / 8).max(mm(0.1).min(st.width));
    let t = pcb::Text { layer: st.layer, at: label.0, text: text.into(), height: st.height, stroke, angle: label.1, mirror: false };
    ids.push(push(s, board, None, pcb::Kind::Text(t))?["id"].clone());
    Ok(ids)
}

fn unit_vec(a: Point, b: Point) -> Option<(f64, f64)> {
    let (dx, dy) = ((b - a).x as f64, (b - a).y as f64);
    let h = dx.hypot(dy);
    (h >= 1000.0).then(|| (dx / h, dy / h))
}

/// Two strokes of an arrowhead with its point at `tip`, opening back along `back` (a unit vector).
pub(super) fn arrow(tip: Point, back: (f64, f64), len: f64) -> [(Point, Point); 2] {
    let n = (-back.1, back.0);
    [0.35, -0.35].map(|t| (tip, at(tip, (back.0 + n.0 * t, back.1 + n.1 * t), len)))
}

/// A label on a horizontal shelf that starts at `from` and runs right (or left when `left`):
/// the shelf line and the lower-left corner of the text sitting on it.
fn shelf(from: Point, left: bool, tw: Coord) -> ((Point, Point), Point) {
    let len = tw + mm(1.0);
    let end = from + pt(if left { -len } else { len }, 0);
    let x0 = from.x.min(end.x) + mm(0.5);
    ((from, end), pt(x0, from.y + mm(0.3)))
}

fn readable(deg: f64) -> f64 {
    let a = deg.rem_euclid(360.0);
    if a > 90.0 + 1e-6 && a <= 270.0 + 1e-6 { a - 180.0 } else if a > 270.0 { a - 360.0 } else { a }
}

cmd!(PCB_PLACE_ANGULAR, "pcb.place.dimension.angular_dimension", "Angular Dimension", "Measure the angle at `center` from the leg through `a` counter-clockwise to the leg through `b`, drawn as an arc of `radius` (default: the nearer of a and b) with arrowheads, extension lines where the legs stop short of it, and the value in degrees. On Mechanical 1 unless `layer` says otherwise. Returns the `value` and the `ids` of its pieces.", edits: true,
    example: json!({"board": 0, "center": [0, 0], "a": ["10mm", 0], "b": ["5mm", "5mm"], "radius": "8mm"}),
    run: |s, v| {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct A { #[serde(default)] board: usize, center: P, a: P, b: P, radius: Option<Len>, layer: Option<LayerArg>, precision: Option<usize>, text_height: Option<Len>, line_width: Option<Len>, text: Option<String> }
        let a: A = params("pcb.place.dimension.angular_dimension", v)?;
        let st = style(s, a.board, a.layer.as_ref(), a.text_height, a.line_width)?;
        let c = a.center.pt();
        let (Some(ua), Some(ub)) = (unit_vec(c, a.a.pt()), unit_vec(c, a.b.pt())) else {
            return Err(Error::Refused("a and b must each be away from the center: click the corner, then a point on each leg".into()));
        };
        let (sa, sb) = (ua.1.atan2(ua.0).to_degrees(), ub.1.atan2(ub.0).to_degrees());
        let sweep = (sb - sa).rem_euclid(360.0);
        if sweep < 0.01 {
            return Err(Error::Refused("the two legs point the same way, so there is no angle to measure (pick a point on the other leg)".into()));
        }
        let dist = |p: Point| ((p - c).x as f64).hypot((p - c).y as f64);
        let r = a.radius.map_or(dist(a.a.pt()).min(dist(a.b.pt())), |r| r.0 as f64);
        if r < mm(0.5) as f64 {
            return Err(Error::Refused("the radius is too small to draw: give a radius of at least 0.5 mm".into()));
        }
        let text = a.text.clone().unwrap_or_else(|| format!("{:.*} deg", a.precision.unwrap_or(1), sweep));
        let len = mm(1.0).min(st.height) as f64;
        let (gap, over) = (mm(0.5) as f64, mm(1.0) as f64);
        let mut lines = vec![];
        // Extension lines along each leg that ends short of the arc.
        for (p, u) in [(a.a.pt(), ua), (a.b.pt(), ub)] {
            if dist(p) + gap < r {
                lines.push((at(c, u, dist(p) + gap), at(c, u, r + over)));
            }
        }
        // Arrowheads at both ends of the arc, pointing outward along it (inside when it is short).
        let arc_len = r * sweep.to_radians();
        let inward = if arc_len > 2.5 * len { 1.0 } else { -1.0 };
        let tan = |u: (f64, f64)| (-u.1, u.0);
        let (ta, tb) = (tan(ua), tan(ub));
        lines.extend(arrow(at(c, ua, r), (ta.0 * inward, ta.1 * inward), len));
        lines.extend(arrow(at(c, ub, r), (-tb.0 * inward, -tb.1 * inward), len));
        let arc = Arc { centre: c, radius: r.round() as Coord, start: sa, sweep };
        // The label sits outside the arc at its middle, along the tangent, reading upright.
        let mid = (sa + sweep / 2.0).to_radians();
        let um = (mid.cos(), mid.sin());
        let ang = readable(mid.to_degrees() + 90.0);
        let tu = (ang.to_radians().cos(), ang.to_radians().sin());
        let up = (-tu.1, tu.0);
        let outward = up.0 * um.0 + up.1 * um.1 >= 0.0;
        let lift = mm(0.4) as f64;
        let base = at(c, um, r + lift + if outward { 0.0 } else { st.height as f64 });
        let corner = at(base, tu, -(text_width(&text, st.height) as f64) / 2.0);
        let ids = emit(s, a.board, &st, lines, vec![arc], (corner, ang), &text)?;
        Ok(json!({"value": text, "degrees": sweep, "ids": Value::Array(ids)}))
    });

cmd!(PCB_PLACE_RADIAL, "pcb.place.dimension.radial_dimension", "Radial Dimension", "Measure the radius of a round edge, hole or arc with its `center` and a `point` on it: a line from the center with an arrowhead at the edge, then a leader to `at` (default 3 mm further out) with the value on a short shelf. `diameter: true` draws across the whole circle and gives the diameter. On Mechanical 1 unless `layer` says otherwise. Returns the `value` and the `ids` of its pieces.", edits: true,
    example: json!({"board": 0, "center": [0, 0], "point": ["2mm", "2mm"], "at": ["5mm", "4mm"]}),
    run: |s, v| {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct A { #[serde(default)] board: usize, center: P, point: P, at: Option<P>, #[serde(default)] diameter: bool, layer: Option<LayerArg>, unit: Option<String>, precision: Option<usize>, text_height: Option<Len>, line_width: Option<Len>, text: Option<String> }
        let a: A = params("pcb.place.dimension.radial_dimension", v)?;
        let st = style(s, a.board, a.layer.as_ref(), a.text_height, a.line_width)?;
        let (c, p) = (a.center.pt(), a.point.pt());
        let Some(u) = unit_vec(c, p) else {
            return Err(Error::Refused("the point is on the center: click the center, then a point on the edge".into()));
        };
        let r = ((p - c).x as f64).hypot((p - c).y as f64);
        let unit = a.unit.as_deref().unwrap_or("mm").to_ascii_lowercase();
        if !["mm", "mil", "in"].contains(&unit.as_str()) {
            return Err(Error::Refused(format!("unit `{unit}` is not one (use mm, mil or in)")));
        }
        let value = label(if a.diameter { 2.0 * r } else { r }.round() as Coord, &unit, a.precision.unwrap_or(2));
        let text = a.text.clone().unwrap_or_else(|| format!("{}{value}", if a.diameter { "DIA " } else { "R" }));
        let len = mm(1.0).min(st.height) as f64;
        let back = (-u.0, -u.1);
        let start = if a.diameter { at(c, back, r) } else { c };
        let mut lines = vec![(start, p)];
        lines.extend(arrow(p, back, len));
        if a.diameter {
            lines.extend(arrow(start, u, len));
        }
        // The leader goes on from the edge to `at`, then a shelf carries the label.
        let end = a.at.map_or(at(p, u, mm(3.0) as f64), |q| q.pt());
        if end != p {
            lines.push((p, end));
        }
        let ((s0, s1), corner) = shelf(end, (end - c).x < 0, text_width(&text, st.height));
        lines.push((s0, s1));
        let ids = emit(s, a.board, &st, lines, vec![], (corner, 0.0), &text)?;
        Ok(json!({"value": text, "radius_mm": to_mm(r.round() as Coord), "ids": Value::Array(ids)}))
    });

cmd!(PCB_PLACE_LEADER, "pcb.place.dimension.leader_dimension", "Leader Dimension", "A note with an arrow: `points` runs from the arrow tip (the thing being pointed at) through any bends to where the `text` goes, which sits on a short shelf. On Mechanical 1 unless `layer` says otherwise. Returns the `ids` of its pieces.", edits: true,
    example: json!({"board": 0, "points": [[0, 0], ["4mm", "3mm"]], "text": "NO COPPER HERE"}),
    run: |s, v| {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct A { #[serde(default)] board: usize, points: Vec<P>, text: String, layer: Option<LayerArg>, text_height: Option<Len>, line_width: Option<Len> }
        let a: A = params("pcb.place.dimension.leader_dimension", v)?;
        let st = style(s, a.board, a.layer.as_ref(), a.text_height, a.line_width)?;
        let pts: Vec<Point> = a.points.iter().map(|p| p.pt()).collect();
        if pts.len() < 2 || pts.windows(2).any(|w| w[0] == w[1]) {
            return Err(Error::Refused("a leader needs at least two different points: the arrow tip, then where the text goes".into()));
        }
        if a.text.trim().is_empty() {
            return Err(Error::Refused("the leader has no text: give `text`, the note it points with".into()));
        }
        let mut lines: Vec<(Point, Point)> = pts.windows(2).map(|w| (w[0], w[1])).collect();
        lines.extend(arrow(pts[0], unit_vec(pts[0], pts[1]).unwrap_or((1.0, 0.0)), mm(1.0).min(st.height) as f64));
        let (last, prev) = (pts[pts.len() - 1], pts[pts.len() - 2]);
        let ((s0, s1), corner) = shelf(last, last.x < prev.x, text_width(&a.text, st.height));
        lines.push((s0, s1));
        let ids = emit(s, a.board, &st, lines, vec![], (corner, 0.0), &a.text)?;
        Ok(json!({"ids": Value::Array(ids)}))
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

    fn parts(s: &Session, r: &serde_json::Value) -> Vec<Kind> {
        let ids: Vec<u64> = r["ids"].as_array().unwrap().iter().map(|i| i.as_u64().unwrap()).collect();
        s.project.boards[0].items.iter().filter(|i| ids.contains(&i.id.0)).map(|i| i.kind.clone()).collect()
    }

    #[test]
    fn angular_radial_and_leader_dimensions() {
        use cf_model::geom::mm;
        let mut s = Session::default();
        s.run("pcb.board.add", json!({"name": "B"})).unwrap();
        // 45 degrees counter-clockwise from the x axis, drawn at 8 mm.
        let r = s.run("pcb.place.dimension.angular_dimension", json!({"board": 0, "center": [0, 0], "a": ["10mm", 0], "b": ["7mm", "7mm"], "radius": "8mm"})).unwrap();
        assert_eq!(r["value"], "45.0 deg", "{r:#}");
        let k = parts(&s, &r);
        let arc = k.iter().find_map(|k| if let Kind::Arc { arc, layer, .. } = k { Some((arc.clone(), *layer)) } else { None }).unwrap();
        assert_eq!((arc.0.radius, arc.0.start.round(), arc.0.sweep.round(), arc.1), (mm(8.0), 0.0, 45.0, Layer::Mechanical(1)));
        // Both legs reach the arc, so only the 4 arrowhead strokes, the arc and the label.
        assert_eq!(k.len(), 6);
        // The label is outside the arc.
        let t = k.iter().find_map(|k| if let Kind::Text(t) = k { Some(t.clone()) } else { None }).unwrap();
        assert!((t.at.x as f64).hypot(t.at.y as f64) > mm(8.0) as f64);
        // Clockwise order reads the reflex angle; legs that stop short get extension lines.
        let r = s.run("pcb.place.dimension.angular_dimension", json!({"board": 0, "center": [0, 0], "a": [0, "2mm"], "b": ["2mm", 0], "radius": "6mm"})).unwrap();
        assert_eq!(r["value"], "270.0 deg");
        assert_eq!(parts(&s, &r).len(), 8);
        let e = s.run("pcb.place.dimension.angular_dimension", json!({"board": 0, "center": [0, 0], "a": ["1mm", 0], "b": ["3mm", 0]})).unwrap_err().to_string();
        assert!(e.contains("same way"), "{e}");

        // Radius 2.5 mm; diameter in mil.
        let r = s.run("pcb.place.dimension.radial_dimension", json!({"board": 0, "center": ["20mm", 0], "point": ["22.5mm", 0]})).unwrap();
        assert_eq!(r["value"], "R2.50 mm");
        let k = parts(&s, &r);
        assert!(k.iter().any(|k| matches!(k, Kind::Track { a, b, .. } if *a == cf_model::geom::pt(mm(20.0), 0) && *b == cf_model::geom::pt(mm(22.5), 0))));
        let r = s.run("pcb.place.dimension.radial_dimension", json!({"board": 0, "center": [0, 0], "point": [0, "1.27mm"], "diameter": true, "unit": "mil", "precision": 0})).unwrap();
        assert_eq!(r["value"], "DIA 100 mil");

        // A leader bending left puts its text to the left of the last point.
        let r = s.run("pcb.place.dimension.leader_dimension", json!({"board": 0, "points": [[0, 0], ["-3mm", "3mm"], ["-4mm", "3mm"]], "text": "KEEP CLEAR", "layer": "top_overlay"})).unwrap();
        let k = parts(&s, &r);
        assert_eq!(k.len(), 2 + 2 + 1 + 1);
        let t = k.iter().find_map(|k| if let Kind::Text(t) = k { Some(t.clone()) } else { None }).unwrap();
        assert!(t.layer == Layer::TopOverlay && t.at.x < mm(-4.0) && t.at.y > mm(3.0), "{:?}", t.at);
        let e = s.run("pcb.place.dimension.leader_dimension", json!({"board": 0, "points": [[0, 0]], "text": "X"})).unwrap_err().to_string();
        assert!(e.contains("two"), "{e}");
    }
}
