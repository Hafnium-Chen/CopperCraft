//! Place > Dimension: Baseline, Datum, Ordinate and Center dimensions, and Place > Coordinate.
//! Like the other dimensions they are plain lines and text on a mechanical layer (Mechanical 1,
//! the fab drawing's, unless `layer` says otherwise), returned by id.

use super::board::{LayerArg, push};
use super::dimension::{Style, arrow, at, draw, emit, label, style, text_width};
use super::{Len, P};
use crate::{Command, Error, Session, params};
use cf_model::geom::{Coord, Point, mm, pt};
use cf_model::pcb;
use serde::Deserialize;
use serde_json::{Value, json};

pub fn all() -> Vec<&'static Command> {
    vec![&PCB_PLACE_BASELINE, &PCB_PLACE_DATUM, &PCB_PLACE_ORDINATE, &PCB_PLACE_CENTER, &PCB_PLACE_COORDINATE]
}

/// Measuring direction: along x (the default) or along y.
fn axis(d: Option<&str>) -> crate::Result<(f64, f64)> {
    match d.map(str::to_ascii_lowercase).as_deref() {
        None | Some("horizontal" | "x") => Ok((1.0, 0.0)),
        Some("vertical" | "y") => Ok((0.0, 1.0)),
        Some(x) => Err(Error::Refused(format!("direction `{x}` is not one (use horizontal or vertical)"))),
    }
}

fn unit(u: Option<&str>) -> crate::Result<String> {
    let u = u.unwrap_or("mm").to_ascii_lowercase();
    if ["mm", "mil", "in"].contains(&u.as_str()) { Ok(u) } else { Err(Error::Refused(format!("unit `{u}` is not one (use mm, mil or in)"))) }
}

fn dot(p: Point, d: (f64, f64)) -> f64 {
    p.x as f64 * d.0 + p.y as f64 * d.1
}

/// A label `tw` long running from `from` along `d`, centred across it, turned so it reads from
/// the bottom or the right: its lower left corner and angle.
fn along_text(from: Point, d: (f64, f64), tw: Coord, h: Coord) -> (Point, f64) {
    let ang = d.1.atan2(d.0).to_degrees();
    let flipped = !(-90.0 - 1e-6..=90.0 + 1e-6).contains(&ang);
    let (dir, start) = if flipped { ((-d.0, -d.1), at(from, d, tw as f64)) } else { (d, from) };
    let up = (-dir.1, dir.0);
    (at(start, up, -(h as f64) / 2.0), dir.1.atan2(dir.0).to_degrees())
}

/// Push lines and several labels as one dimension; returns the ids.
fn emit_all(s: &mut Session, board: usize, st: &Style, lines: Vec<(Point, Point)>, labels: Vec<((Point, f64), String)>) -> crate::Result<Vec<Value>> {
    let mut ids = vec![];
    for (x, y) in lines {
        ids.push(push(s, board, None, pcb::Kind::Track { layer: st.layer, a: x, b: y, width: st.width })?["id"].clone());
    }
    let stroke = (st.height / 8).max(mm(0.1).min(st.width));
    for ((p, angle), text) in labels {
        let t = pcb::Text { layer: st.layer, at: p, text, height: st.height, stroke, angle, mirror: false };
        ids.push(push(s, board, None, pcb::Kind::Text(t))?["id"].clone());
    }
    Ok(ids)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Many {
    #[serde(default)]
    board: usize,
    #[serde(alias = "datum", alias = "origin")]
    base: Option<P>,
    points: Vec<P>,
    direction: Option<String>,
    offset: Option<Len>,
    step: Option<Len>,
    layer: Option<LayerArg>,
    unit: Option<String>,
    precision: Option<usize>,
    text_height: Option<Len>,
    line_width: Option<Len>,
}

/// The base point and the others sorted by their distance from it along `u`; refuses points
/// level with the base.
fn measured(a: &Many, u: (f64, f64), base: Point, what: &str) -> crate::Result<Vec<(Point, f64)>> {
    if a.points.is_empty() {
        return Err(Error::Refused(format!("give `points` to measure from the {what}")));
    }
    let mut out = vec![];
    for (i, p) in a.points.iter().enumerate() {
        let s = dot(p.pt() - base, u);
        if s.abs() < mm(0.01) as f64 {
            return Err(Error::Refused(format!("point {i} is level with the {what} in that direction, so there is nothing to measure (drop it or pick the other direction)")));
        }
        out.push((p.pt(), s));
    }
    out.sort_by(|x, y| x.1.abs().total_cmp(&y.1.abs()));
    Ok(out)
}

cmd!(PCB_PLACE_BASELINE, "pcb.place.dimension.baseline_dimension", "Baseline Dimension", "Measure several `points` from one `base` point, each as its own linear dimension, stacked so they do not overlap: the nearest point's line `offset` from the base (default 3 mm; up for horizontal, left for vertical, negative for the other side), each further one `step` further out (default 2.5 text heights). `direction` is horizontal (the default) or vertical. Returns the `values` and the `ids` of every piece.", edits: true,
    example: json!({"board": 0, "base": [0, 0], "points": [["10mm", 0], ["25mm", 0], ["40mm", 0]], "offset": "-3mm"}),
    run: |s, v| {
        let a: Many = params("pcb.place.dimension.baseline_dimension", v)?;
        let st = style(s, a.board, a.layer.as_ref(), a.text_height, a.line_width)?;
        let (u, un) = (axis(a.direction.as_deref())?, unit(a.unit.as_deref())?);
        let base = a.base.as_ref().map_or(pt(0, 0), |p| p.pt());
        let pts = measured(&a, u, base, "base")?;
        let n = (-u.1, u.0);
        let offset = a.offset.map_or(mm(3.0), |o| o.0);
        // Each further line steps away from the base, on the offset's side.
        let step = a.step.map_or(st.height * 5 / 2, |o| o.0) * if offset < 0 { -1 } else { 1 };
        let (mut ids, mut values) = (vec![], vec![]);
        for (i, (p, along)) in pts.into_iter().enumerate() {
            let (from, to) = if along < 0.0 { (p, base) } else { (base, p) };
            let off = dot(base - from, n).round() as Coord + offset + step * i as Coord;
            let text = label(along.abs().round() as Coord, &un, a.precision.unwrap_or(2));
            let dr = draw(from, to, u, off, mm(1.0).min(st.height), text_width(&text, st.height));
            ids.extend(emit(s, a.board, &st, dr.lines, vec![], dr.label, &text)?);
            values.push(text);
        }
        Ok(json!({"values": values, "ids": ids}))
    });

cmd!(PCB_PLACE_DATUM, "pcb.place.dimension.datum_dimension", "Datum Dimension", "Measure several `points` from one `datum` point along a single dimension line: an extension line from each point, an arrowhead where it meets the line, and its distance from the datum written along the extension line (the datum reads 0). The line is `offset` from the datum (default 3 mm; up for horizontal, left for vertical, negative for the other side). `direction` is horizontal (the default) or vertical. Returns the `values` and the `ids` of every piece.", edits: true,
    example: json!({"board": 0, "datum": [0, 0], "points": [["5mm", "2mm"], ["12mm", "4mm"], ["30mm", 0]]}),
    run: |s, v| {
        let a: Many = params("pcb.place.dimension.datum_dimension", v)?;
        let st = style(s, a.board, a.layer.as_ref(), a.text_height, a.line_width)?;
        let (u, un) = (axis(a.direction.as_deref())?, unit(a.unit.as_deref())?);
        let datum = a.base.as_ref().map_or(pt(0, 0), |p| p.pt());
        let pts = measured(&a, u, datum, "datum")?;
        let n = (-u.1, u.0);
        let offset = a.offset.map_or(mm(3.0), |o| o.0) as f64;
        let side = if offset < 0.0 { -1.0 } else { 1.0 };
        let out = (n.0 * side, n.1 * side);
        let (gap, over, len) = (mm(0.5) as f64, mm(1.0) as f64, mm(1.0).min(st.height) as f64);
        // Where each point's extension line meets the dimension line.
        let foot = |p: Point| at(at(datum, n, offset), u, dot(p - datum, u));
        let (mut lines, mut labels, mut values) = (vec![], vec![], vec![]);
        let all: Vec<(Point, f64)> = std::iter::once((datum, 0.0)).chain(pts).collect();
        let (lo, hi) = all.iter().fold((0.0_f64, 0.0_f64), |(lo, hi), (_, s)| (lo.min(*s), hi.max(*s)));
        lines.push((at(foot(datum), u, lo), at(foot(datum), u, hi)));
        for (p, along) in all {
            let f = foot(p);
            // Extension lines and labels run from the point across the line, whichever side it is.
            let d = dot(f - p, out);
            let away = if d < 0.0 { (-out.0, -out.1) } else { out };
            if d.abs() > gap {
                lines.push((at(p, away, gap), at(f, away, over)));
            }
            if along != 0.0 {
                lines.extend(arrow(f, if along > 0.0 { (-u.0, -u.1) } else { u }, len));
            }
            let text = label(along.abs().round() as Coord, &un, a.precision.unwrap_or(2));
            let text = if along == 0.0 { "0".to_string() } else { text };
            labels.push((along_text(at(f, away, over + gap), away, text_width(&text, st.height), st.height), text.clone()));
            values.push(text);
        }
        let ids = emit_all(s, a.board, &st, lines, labels)?;
        Ok(json!({"values": values, "ids": ids}))
    });

cmd!(PCB_PLACE_ORDINATE, "pcb.place.dimension.ordinate_dimension", "Ordinate Dimension", "Give each of `points` its x (horizontal, the default) or y (vertical) distance from `origin` (default the board origin, 0,0): a straight leader from the point out to a common line `offset` beyond the origin (default 3 mm past the furthest point, on the side away from the board), with the value at its end. No dimension line or arrows, as machinists read drawings. Returns the `values` and the `ids` of every piece.", edits: true,
    example: json!({"board": 0, "origin": [0, 0], "points": [["5mm", "3mm"], ["20mm", "8mm"], ["30mm", "8mm"]], "direction": "horizontal"}),
    run: |s, v| {
        let a: Many = params("pcb.place.dimension.ordinate_dimension", v)?;
        let st = style(s, a.board, a.layer.as_ref(), a.text_height, a.line_width)?;
        let (u, un) = (axis(a.direction.as_deref())?, unit(a.unit.as_deref())?);
        let origin = a.base.as_ref().map_or(pt(0, 0), |p| p.pt());
        if a.points.is_empty() {
            return Err(Error::Refused("give `points` to mark".into()));
        }
        let n = (-u.1, u.0);
        // The leaders run across the measuring direction, out past every point.
        let across: Vec<f64> = a.points.iter().map(|p| dot(p.pt() - origin, n)).chain([0.0]).collect();
        let offset = match a.offset {
            Some(o) => o.0 as f64,
            None => across.iter().copied().fold(f64::MIN, f64::max) + mm(3.0) as f64,
        };
        let side = if offset < 0.0 { -1.0 } else { 1.0 };
        let out = (n.0 * side, n.1 * side);
        let gap = mm(0.5) as f64;
        let (mut lines, mut labels, mut values) = (vec![], vec![], vec![]);
        let mut all: Vec<Point> = vec![origin];
        all.extend(a.points.iter().map(|p| p.pt()).filter(|p| *p != origin));
        for p in all {
            let along = dot(p - origin, u).round() as Coord;
            let end = at(at(origin, n, offset), u, along as f64);
            let d = dot(end - p, out);
            if d > gap {
                lines.push((at(p, out, gap), end));
            }
            let text = if along == 0 { "0".to_string() } else { label(along, &un, a.precision.unwrap_or(2)) };
            labels.push((along_text(at(end, out, gap), out, text_width(&text, st.height), st.height), text.clone()));
            values.push(text);
        }
        let ids = emit_all(s, a.board, &st, lines, labels)?;
        Ok(json!({"values": values, "ids": ids}))
    });

cmd!(PCB_PLACE_CENTER, "pcb.place.dimension.center_dimension", "Center Dimension", "Mark the center of a hole, round edge or arc for the fab drawing: a cross at `center` with its arms reaching `size` past the edge, given by `radius` or by a `point` on it (default arms 1 mm; with no radius just the small cross). Returns the `ids` of its lines.", edits: true,
    example: json!({"board": 0, "center": ["10mm", "10mm"], "radius": "1.6mm"}),
    run: |s, v| {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct A { #[serde(default)] board: usize, center: P, radius: Option<Len>, point: Option<P>, size: Option<Len>, layer: Option<LayerArg>, line_width: Option<Len> }
        let a: A = params("pcb.place.dimension.center_dimension", v)?;
        let st = style(s, a.board, a.layer.as_ref(), None, a.line_width)?;
        let c = a.center.pt();
        let r = match (a.radius, &a.point) {
            (Some(r), _) => r.0,
            (None, Some(p)) => ((p.pt() - c).x as f64).hypot((p.pt() - c).y as f64).round() as Coord,
            (None, None) => 0,
        };
        let size = a.size.map_or(mm(1.0), |x| x.0);
        if size <= 0 || r < 0 {
            return Err(Error::Refused("size and radius must be more than 0".into()));
        }
        let arm = r + size;
        let lines = vec![(c + pt(-arm, 0), c + pt(arm, 0)), (c + pt(0, -arm), c + pt(0, arm))];
        let ids = emit_all(s, a.board, &st, lines, vec![])?;
        Ok(json!({"radius_mm": cf_model::geom::to_mm(r), "ids": ids}))
    });

cmd!(PCB_PLACE_COORDINATE, "pcb.place.coordinate", "Coordinate", "Mark a point with its x, y position from `origin` (default the board origin, 0,0): a small cross and the coordinates beside it, in `unit` (mm, mil or in). On Mechanical 1 unless `layer` says otherwise. Returns the `value` and the `ids` of its pieces.", edits: true,
    example: json!({"board": 0, "at": ["12mm", "5mm"]}),
    run: |s, v| {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct A { #[serde(default)] board: usize, at: P, origin: Option<P>, layer: Option<LayerArg>, unit: Option<String>, precision: Option<usize>, text_height: Option<Len>, line_width: Option<Len> }
        let a: A = params("pcb.place.coordinate", v)?;
        let st = style(s, a.board, a.layer.as_ref(), a.text_height, a.line_width)?;
        let un = unit(a.unit.as_deref())?;
        let p = a.at.pt();
        let d = p - a.origin.as_ref().map_or(pt(0, 0), |o| o.pt());
        let prec = a.precision.unwrap_or(2);
        // Both numbers in the unit, the unit once at the end.
        let num = |v: Coord| label(v, &un, prec).rsplit_once(' ').map(|(n, _)| n.to_string()).unwrap_or_default();
        let text = format!("{}, {} {un}", num(d.x), num(d.y));
        let k = st.height / 2;
        let lines = vec![(p + pt(-k, 0), p + pt(k, 0)), (p + pt(0, -k), p + pt(0, k))];
        let ids = emit_all(s, a.board, &st, lines, vec![((p + pt(k + st.height / 2, k / 2), 0.0), text.clone())])?;
        Ok(json!({"value": text, "ids": ids}))
    });

#[cfg(test)]
mod tests {
    use crate::Session;
    use cf_model::geom::{mm, pt};
    use cf_model::pcb::{Kind, Layer};
    use serde_json::json;

    fn board() -> Session {
        let mut s = Session::default();
        s.run("pcb.board.add", json!({"name": "B"})).unwrap();
        s
    }

    fn texts(s: &Session, ids: &serde_json::Value) -> Vec<String> {
        let ids: Vec<u64> = ids.as_array().unwrap().iter().map(|v| v.as_u64().unwrap()).collect();
        s.project.boards[0].items.iter().filter(|i| ids.contains(&i.id.0)).filter_map(|i| if let Kind::Text(t) = &i.kind { Some(t.text.clone()) } else { None }).collect()
    }

    #[test]
    fn baseline_measures_each_point_from_the_base_on_its_own_line() {
        let mut s = board();
        let r = s.run("pcb.place.dimension.baseline_dimension", json!({"board": 0, "base": [0, 0], "points": [["25mm", 0], ["10mm", 0]], "offset": "-3mm"})).unwrap();
        assert_eq!(r["values"], json!(["10.00 mm", "25.00 mm"]));
        // The two dimension lines sit at different heights, both below the base.
        let ys: Vec<i64> = s.project.boards[0].items.iter().filter_map(|i| match &i.kind {
            Kind::Track { a, b, .. } if a.y == b.y && (b.x - a.x).abs() >= mm(10.0) => Some(a.y),
            _ => None,
        }).collect();
        assert_eq!(ys.len(), 2, "{ys:?}");
        assert!(ys[0] != ys[1] && ys.iter().all(|y| *y < 0), "{ys:?}");
        let e = s.run("pcb.place.dimension.baseline_dimension", json!({"board": 0, "base": [0, 0], "points": [[0, "5mm"]]})).unwrap_err().to_string();
        assert!(e.contains("level with the base"), "{e}");
    }

    #[test]
    fn datum_and_ordinate_write_each_distance_and_zero_at_the_reference() {
        let mut s = board();
        let r = s.run("pcb.place.dimension.datum_dimension", json!({"board": 0, "datum": [0, 0], "points": [["12mm", "4mm"], ["5mm", "2mm"]]})).unwrap();
        assert_eq!(r["values"], json!(["0", "5.00 mm", "12.00 mm"]));
        assert_eq!(texts(&s, &r["ids"]), ["0", "5.00 mm", "12.00 mm"]);
        let r = s.run("pcb.place.dimension.ordinate_dimension", json!({"board": 0, "points": [[0, "10mm"], [0, "25mm"]], "direction": "vertical", "unit": "mil", "precision": 0})).unwrap();
        assert_eq!(r["values"], json!(["0", "394 mil", "984 mil"]));
        let items = &s.project.boards[0].items;
        assert!(items.iter().all(|i| match &i.kind { Kind::Track { layer, .. } => *layer == Layer::Mechanical(1), Kind::Text(t) => t.layer == Layer::Mechanical(1), _ => true }));
    }

    #[test]
    fn center_marks_a_cross_and_coordinate_writes_the_position() {
        let mut s = board();
        let r = s.run("pcb.place.dimension.center_dimension", json!({"board": 0, "center": ["10mm", "10mm"], "point": ["11.6mm", "10mm"]})).unwrap();
        assert_eq!(r["radius_mm"], json!(1.6));
        let c = pt(mm(10.0), mm(10.0));
        assert!(s.project.boards[0].items.iter().any(|i| matches!(&i.kind, Kind::Track { a, b, .. } if *a == c + pt(-mm(2.6), 0) && *b == c + pt(mm(2.6), 0))));
        let r = s.run("pcb.place.coordinate", json!({"board": 0, "at": ["12mm", "5.5mm"]})).unwrap();
        assert_eq!(r["value"], "12.00, 5.50 mm");
        assert_eq!(texts(&s, &r["ids"]), ["12.00, 5.50 mm"]);
        let e = s.run("pcb.place.coordinate", json!({"board": 0, "at": [0, 0], "layer": "top"})).unwrap_err().to_string();
        assert!(e.contains("mechanical"), "{e}");
    }
}
