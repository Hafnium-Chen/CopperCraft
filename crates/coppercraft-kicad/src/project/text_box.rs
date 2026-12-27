//! Text boxes and tables on the board and in parts.

use super::board::Cx;
use super::graphic::Frame;
use super::layers::names;
use super::text::{hidden, inset, resolved, style, yes};
use crate::import::{child_text, num, p2, stroke_of, xy_list};
use crate::sexpr::{Node, node};
use coppercraft_model::geom::{Coord, Point, mm, pt};
use coppercraft_model::pcb::{Item, Kind, Text, TextBox};
use coppercraft_model::stroke_font;

/// The distance between lines of text, in text heights.
const LINE_PITCH: f64 = 1.61;

type Xy = (f64, f64);

/// A text box: its corners in the part's own coordinates, for tracks, and on the board, for its text.
struct BoxShape {
    local: [Point; 4],
    board: [Point; 4],
    width: Coord,
    height: Coord,
    /// Board degrees, from the box's left to its right.
    angle: f64,
}

/// The four corners in KiCad's coordinates: start and end as top left to bottom left, or the
/// points of a turned box as they are.
fn file_corners(n: &Node) -> Option<([Xy; 4], bool)> {
    let pts = xy_list(n);
    if pts.len() >= 4 {
        return Some(([pts[0], pts[1], pts[2], pts[3]], true));
    }
    if n.find("start").is_some() && n.find("end").is_some() {
        let (s, e) = (p2(n, "start"), p2(n, "end"));
        let (x0, x1, y0, y1) = (s.0.min(e.0), s.0.max(e.0), s.1.min(e.1), s.1.max(e.1));
        return Some(([(x0, y0), (x1, y0), (x1, y1), (x0, y1)], false));
    }
    None
}

/// Corners of a cycle put in the box's order: left top, right top, right bottom, left bottom. The
/// angle picks the box's way along and which way it faces when it may be turned.
fn order(points: [(Point, Point); 4], angle: Option<f64>) -> [(Point, Point); 4] {
    let (p0, p1, p2) = (points[0].1, points[1].1, points[2].1);
    let (e1, e2) = ((p1.x - p0.x, p1.y - p0.y), (p2.x - p1.x, p2.y - p1.y));
    let (mut ux, mut uy) = match angle {
        Some(a) => {
            let (s, c) = a.to_radians().sin_cos();
            let d1 = e1.0 as f64 * c + e1.1 as f64 * s;
            let d2 = e2.0 as f64 * c + e2.1 as f64 * s;
            let (x, y, d) = if d1.abs() >= d2.abs() { (e1.0, e1.1, d1) } else { (e2.0, e2.1, d2) };
            if d < 0.0 { (-x as f64, -y as f64) } else { (x as f64, y as f64) }
        }
        None => (e1.0 as f64, e1.1 as f64),
    };
    let len = (ux * ux + uy * uy).sqrt();
    if len == 0.0 {
        return points;
    }
    (ux, uy) = (ux / len, uy / len);
    let (vx, vy) = (-uy, ux);
    let pos: Vec<(f64, f64)> = points.iter().map(|(_, p)| (p.x as f64 * ux + p.y as f64 * uy, p.x as f64 * vx + p.y as f64 * vy)).collect();
    let mut by_along: Vec<usize> = (0..4).collect();
    by_along.sort_by(|a, b| pos[*a].0.total_cmp(&pos[*b].0));
    let (l0, l1) = (by_along[0], by_along[1]);
    let (tl, bl) = if pos[l0].1 >= pos[l1].1 { (l0, l1) } else { (l1, l0) };
    let (r0, r1) = (by_along[2], by_along[3]);
    let (tr, br) = if pos[r0].1 >= pos[r1].1 { (r0, r1) } else { (r1, r0) };
    [tl, tr, br, bl].map(|i| points[i])
}

/// The box of `n` in the part's coordinates and on the board.
fn box_shape(n: &Node, frame: &Frame) -> Option<BoxShape> {
    let (raw, turned) = file_corners(n)?;
    let pairs = raw.map(|p| {
        let local = frame.local(p);
        (local, frame.place.apply(local))
    });
    let pairs = if turned { order(pairs, n.find("angle").map(|a| num(a, 0))) } else { pairs };
    let board = pairs.map(|p| p.1);
    let local = pairs.map(|p| p.0);
    let [tl, tr, _, bl] = board;
    let width = ((tr.x - tl.x) as f64).hypot((tr.y - tl.y) as f64).round() as Coord;
    let height = ((bl.x - tl.x) as f64).hypot((bl.y - tl.y) as f64).round() as Coord;
    let angle = ((tr.y - tl.y) as f64).atan2((tr.x - tl.x) as f64).to_degrees().rem_euclid(360.0);
    Some(BoxShape { local, board, width, height, angle })
}

fn box_margins(n: &Node) -> [Coord; 4] {
    let margins = n.find("margins");
    [0, 1, 2, 3].map(|i| margins.map_or(0, |m| mm(num(m, i).max(0.0))))
}

fn line_width(n: &Node) -> Coord {
    let width = mm(stroke_of(n).max(0.0));
    if width == 0 { mm(0.1) } else { width }
}

fn text_stroke(n: &Node, height: Coord) -> Coord {
    let font = n.find("effects").and_then(|e| e.find("font"));
    let bold = font.is_some_and(|f| yes(f, "bold"));
    font.and_then(|f| child_text(f, "thickness")).and_then(|t| t.parse::<f64>().ok()).filter(|t| *t > 0.0)
        .map_or(mm(height as f64 / 1e6 * if bold { 0.2 } else { 0.15 }), mm)
}

impl Cx<'_> {
    /// A text box `n` with its border, as text and tracks.
    pub fn text_box(&mut self, n: &Node, frame: &Frame, uuid: &str, who: &str) -> Vec<Item> {
        if hidden(n) {
            return vec![];
        }
        let Some(name) = names(n).first().map(ToString::to_string) else { return vec![] };
        let Some(layer) = (if name == "Edge.Cuts" { None } else { self.layer(&name) }) else {
            let what = if name == "Edge.Cuts" { "a text box on Edge.Cuts is left out: a fab would cut along it".to_string() } else { format!("text boxes on the KiCad layer {name}, which has no layer here, are left out") };
            self.notes.note(&what, who);
            return vec![];
        };
        let Some(shape) = box_shape(n, frame) else { return vec![] };
        let text = resolved(n.arg(0).unwrap_or(""), &[&self.part_vars, &self.vars], &mut self.notes, who);
        let s = style(n);
        let stroke = text_stroke(n, s.height);
        let justify = n.find("effects").and_then(|e| e.find("justify"));
        let mirrored = justify.is_some_and(|j| yes(j, "mirror"));
        let [left, top, right, bottom] = box_margins(n);
        let no_wrap = yes(n, "no_wrap") || n.find("wrap").is_some_and(|w| w.arg(0) == Some("no"));
        let inner_width = (shape.width - left - right).max(1);
        let lines: Vec<String> = if no_wrap {
            text.split('\n').map(str::to_string).collect()
        } else {
            coppercraft_model::sch::wrap_by(&text, inner_width, |l| stroke_font::width(l, s.height))
        };
        let mut out = vec![];
        if !text.trim().is_empty() {
            let [tl, tr, _, bl] = shape.board;
            let (ux, uy) = ((tr.x - tl.x) as f64 / shape.width.max(1) as f64, (tr.y - tl.y) as f64 / shape.width.max(1) as f64);
            let (dx, dy) = ((bl.x - tl.x) as f64 / shape.height.max(1) as f64, (bl.y - tl.y) as f64 / shape.height.max(1) as f64);
            let (upx, upy) = (-dx, -dy);
            let hx = match s.across {
                -1 => left,
                0 => left + (shape.width - left - right).max(0) / 2,
                _ => (shape.width - right).max(0),
            };
            let vy = match s.up {
                -1 => top,
                0 => top + (shape.height - top - bottom).max(0) / 2,
                _ => (shape.height - bottom).max(0),
            };
            let ax = tl.x as f64 + ux * hx as f64 + dx * vy as f64;
            let ay = tl.y as f64 + uy * hx as f64 + dy * vy as f64;
            let pitch = (s.height as f64 * LINE_PITCH).round() as i64;
            let below = pitch * (lines.len() as i64 - 1).max(0);
            let Point { x: indent, y: raised } = inset(s.height, stroke, s.up);
            let base = match s.up {
                1 => below,
                0 => (below - s.height) / 2,
                _ => -s.height,
            } + raised;
            let boxed = left == 0 && top == 0 && right == 0 && bottom == 0 && !no_wrap && !mirrored && lines.len() == 1 && shape.width > 0 && shape.height > 0;
            let text_box = if boxed { Some(TextBox { width: shape.width, height: shape.height, justify: ((s.across + 1) * 3 + s.up + 2) as u8 }) } else { None };
            let turn = frame.place.xf().rotation;
            let local_angle = if frame.place.mirror { turn - shape.angle } else { shape.angle - turn };
            let mirror = mirrored != frame.place.mirror;
            for (i, line) in lines.iter().enumerate().filter(|(_, l)| !l.trim().is_empty()) {
                let width = stroke_font::width(line, s.height);
                let along = (-width * (s.across + 1) / 2 - s.across * indent) * if mirrored { -1 } else { 1 };
                let vert = base - pitch * i as i64;
                let x = ax + ux * along as f64 + upx * vert as f64;
                let y = ay + uy * along as f64 + upy * vert as f64;
                let at = frame.place.unapply(pt(x.round() as i64, y.round() as i64));
                let t = Text {
                    layer: frame.layer(layer),
                    at,
                    text: line.clone(),
                    height: s.height,
                    stroke,
                    angle: local_angle.rem_euclid(360.0),
                    mirror,
                    font: s.font.clone(),
                    text_box,
                };
                out.push(self.item(uuid, Kind::Text(t), None));
            }
        }
        if yes(n, "border") {
            let width = line_width(n);
            let layer = frame.layer(layer);
            for i in 0..4 {
                let (a, b) = (shape.local[i], shape.local[(i + 1) % 4]);
                if a != b {
                    out.push(self.item(uuid, Kind::Track { layer, a, b, width }, None));
                }
            }
        }
        out
    }

    /// A table `n`: each cell as a text box, then its frame and ruled lines as tracks.
    pub fn table(&mut self, n: &Node, frame: &Frame, uuid: &str, who: &str) -> Vec<Item> {
        let table_layer = names(n).first().map(ToString::to_string);
        let mut out = vec![];
        struct Cell {
            x0: f64,
            x1: f64,
            y0: f64,
            y1: f64,
            cols: usize,
            rows: usize,
            drawn: bool,
        }
        let mut cells = vec![];
        for c in n.find("cells").into_iter().flat_map(|cs| cs.find_all("table_cell")) {
            let span = c.find("span");
            let cols = span.map_or(1, |s| num(s, 0).round() as i64).max(0) as usize;
            let rows = span.map_or(1, |s| num(s, 1).round() as i64).max(0) as usize;
            let drawn = cols > 0 && rows > 0;
            if drawn {
                let cell = with_layer(c, table_layer.as_deref());
                let cuuid = child_text(c, "uuid").filter(|u| !u.is_empty()).unwrap_or(uuid);
                out.extend(self.text_box(&cell, frame, cuuid, who));
            }
            if c.find("start").is_some() && c.find("end").is_some() {
                let (s, e) = (p2(c, "start"), p2(c, "end"));
                cells.push(Cell { x0: s.0.min(e.0), x1: s.0.max(e.0), y0: s.1.min(e.1), y1: s.1.max(e.1), cols: cols.max(1), rows: rows.max(1), drawn });
            }
        }
        if cells.is_empty() {
            return out;
        }
        let Some(name) = table_layer else { return out };
        let Some(raw_layer) = (if name == "Edge.Cuts" { None } else { self.layer(&name) }) else {
            self.notes.note(&format!("a table on the KiCad layer {name}, which has no layer here, is left out"), who);
            return out;
        };
        let layer = frame.layer(raw_layer);
        let border = n.find("border");
        let external = border.is_some_and(|b| yes(b, "external"));
        let header = border.is_some_and(|b| yes(b, "header"));
        let separators = n.find("separators");
        let rows_sep = separators.is_some_and(|s| yes(s, "rows"));
        let cols_sep = separators.is_some_and(|s| yes(s, "cols"));
        let border_width = line_width(border.filter(|b| b.find("stroke").is_some()).unwrap_or(n));
        let sep_width = line_width(separators.filter(|s| s.find("stroke").is_some()).unwrap_or(border.unwrap_or(n)));
        let minx = cells.iter().map(|c| c.x0).fold(f64::INFINITY, f64::min);
        let maxx = cells.iter().map(|c| c.x1).fold(f64::NEG_INFINITY, f64::max);
        let miny = cells.iter().map(|c| c.y0).fold(f64::INFINITY, f64::min);
        let maxy = cells.iter().map(|c| c.y1).fold(f64::NEG_INFINITY, f64::max);
        let xs: Vec<f64> = cells.iter().flat_map(|c| [c.x0, c.x1]).collect();
        let ys: Vec<f64> = cells.iter().flat_map(|c| [c.y0, c.y1]).collect();
        let xb = boundaries(minx, maxx, &numbers(n, "column_widths"), &xs);
        let yb = boundaries(miny, maxy, &numbers(n, "row_heights"), &ys);
        if xb.len() < 2 || yb.len() < 2 {
            return out;
        }
        struct Cover {
            c0: usize,
            c1: usize,
            r0: usize,
            r1: usize,
        }
        let covers: Vec<Cover> = cells.iter().filter(|c| c.drawn).filter_map(|c| {
            let c0 = index(&xb, c.x0)?;
            let r0 = index(&yb, c.y0)?;
            let c1 = index(&xb, c.x1).unwrap_or(c0 + 1).max(c0 + c.cols).min(xb.len() - 1);
            let r1 = index(&yb, c.y1).unwrap_or(r0 + 1).max(r0 + c.rows).min(yb.len() - 1);
            Some(Cover { c0, c1, r0, r1 })
        }).collect();
        let mut track = |a: Xy, b: Xy, width: Coord| {
            let (a, b) = (frame.local(a), frame.local(b));
            self.item(uuid, Kind::Track { layer, a, b, width }, None)
        };
        if external {
            let (x0, x1, y0, y1) = (xb[0], xb[xb.len() - 1], yb[0], yb[yb.len() - 1]);
            for (a, b) in [((x0, y0), (x0, y1)), ((x1, y0), (x1, y1)), ((x0, y0), (x1, y0)), ((x0, y1), (x1, y1))] {
                if frame.local(a) != frame.local(b) {
                    out.push(track(a, b, border_width));
                }
            }
        }
        for b in 1..yb.len() - 1 {
            if !(b == 1 && header) && !rows_sep {
                continue;
            }
            let width = if b == 1 && header { border_width } else { sep_width };
            let mut run: Option<usize> = None;
            for c in 0..xb.len() - 1 {
                let covered = covers.iter().any(|v| v.r0 < b && b < v.r1 && v.c0 <= c && c < v.c1);
                if !covered {
                    run.get_or_insert(c);
                } else if let Some(start) = run.take() {
                    out.push(track((xb[start], yb[b]), (xb[c], yb[b]), width));
                }
            }
            if let Some(start) = run {
                out.push(track((xb[start], yb[b]), (xb[xb.len() - 1], yb[b]), width));
            }
        }
        if cols_sep {
            for b in 1..xb.len() - 1 {
                let mut run: Option<usize> = None;
                for r in 0..yb.len() - 1 {
                    let covered = covers.iter().any(|v| v.c0 < b && b < v.c1 && v.r0 <= r && r < v.r1);
                    if !covered {
                        run.get_or_insert(r);
                    } else if let Some(start) = run.take() {
                        out.push(track((xb[b], yb[start]), (xb[b], yb[r]), sep_width));
                    }
                }
                if let Some(start) = run {
                    out.push(track((xb[b], yb[start]), (xb[b], yb[yb.len() - 1]), sep_width));
                }
            }
        }
        out
    }
}

fn with_layer(n: &Node, layer: Option<&str>) -> Node {
    if n.find("layer").is_some() {
        return n.clone();
    }
    let Some(layer) = layer else { return n.clone() };
    let Node::List(mut v) = n.clone() else { return n.clone() };
    v.push(node("layer").str(layer));
    Node::List(v)
}

fn numbers(n: &Node, name: &str) -> Vec<f64> {
    match n.find(name) {
        Some(Node::List(v)) => v.iter().skip(1).filter_map(Node::text).filter_map(|t| t.parse().ok()).collect(),
        _ => vec![],
    }
}

fn boundaries(lo: f64, hi: f64, sizes: &[f64], given: &[f64]) -> Vec<f64> {
    let sum: f64 = sizes.iter().sum();
    if !sizes.is_empty() && sizes.iter().all(|s| *s > 0.0) && (sum - (hi - lo)).abs() <= 0.001 {
        let mut out = vec![lo];
        let mut x = lo;
        for size in sizes {
            x += size;
            out.push(x);
        }
        out[out.len() - 1] = hi;
        return out;
    }
    let mut out = given.to_vec();
    out.push(lo);
    out.push(hi);
    out.sort_by(f64::total_cmp);
    out.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
    out
}

fn index(bounds: &[f64], v: f64) -> Option<usize> {
    bounds.iter().position(|b| (b - v).abs() <= 1e-3)
}
