//! PcbDoc into a [`Board`]. Altium stores every primitive in board space, including those of
//! components; footprint primitives are moved into the footprint's own frame here.

use crate::{id, origin};
use cf_altium::pcb::{self as ap, Layer as AL, PcbDoc, Primitive, PropRecord};
use cf_model::geom::{Arc, Coord, Placement, Point, Polygon, pt};
use cf_model::pcb::*;
use cf_model::{Param, Project};

fn nm(v: i32) -> Coord {
    ap::units_to_nm(v)
}

fn p(x: i32, y: i32) -> Point {
    pt(nm(x), nm(y))
}

fn len(s: Option<String>) -> Option<Coord> {
    ap::units::parse_length(&s?).map(nm)
}

/// Altium's angle strings (` 1.80000000000000E+0002`) and plain numbers.
fn num(s: Option<String>) -> f64 {
    s.and_then(|v| v.trim().parse().ok()).unwrap_or(0.0)
}

fn norm(a: f64) -> f64 {
    let a = a.rem_euclid(360.0);
    if (a - 360.0).abs() < 1e-9 { 0.0 } else { a }
}

struct Ctx<'a> {
    file: &'a str,
    /// Altium layer ids of the copper stack, top to bottom.
    copper: Vec<u8>,
}

impl Ctx<'_> {
    fn n(&self) -> u8 {
        self.copper.len().max(2) as u8
    }

    fn layer(&self, l: AL) -> Layer {
        let pos = |id: u8| self.copper.iter().position(|&c| c == id).map(|p| p as u8);
        match l {
            AL::Top => Layer::Copper(0),
            AL::Bottom => Layer::Copper(self.n() - 1),
            AL::Mid(k) => Layer::Copper(pos(k + 1).unwrap_or(k).min(self.n() - 1)),
            AL::Plane(k) => Layer::Plane(k.saturating_sub(1)),
            AL::TopOverlay => Layer::TopOverlay,
            AL::BottomOverlay => Layer::BottomOverlay,
            AL::TopPaste => Layer::TopPaste,
            AL::BottomPaste => Layer::BottomPaste,
            AL::TopSolder => Layer::TopSolder,
            AL::BottomSolder => Layer::BottomSolder,
            AL::DrillGuide => Layer::DrillGuide,
            AL::KeepOut => Layer::KeepOut,
            AL::Mechanical(k) => Layer::Mechanical(k),
            AL::DrillDrawing => Layer::DrillDrawing,
            AL::MultiLayer => Layer::MultiLayer,
            AL::Unknown(_) => Layer::Mechanical(0),
        }
    }

    /// The layer seen from the other side of the board (for bottom-side footprints).
    fn flip(&self, l: Layer) -> Layer {
        let last = self.n() - 1;
        match l {
            Layer::Copper(k) => Layer::Copper(last - k.min(last)),
            Layer::TopOverlay => Layer::BottomOverlay,
            Layer::BottomOverlay => Layer::TopOverlay,
            Layer::TopPaste => Layer::BottomPaste,
            Layer::BottomPaste => Layer::TopPaste,
            Layer::TopSolder => Layer::BottomSolder,
            Layer::BottomSolder => Layer::TopSolder,
            l => l,
        }
    }
}

/// Maps board-space geometry into a footprint's frame (the inverse of its placement).
struct Frame {
    pl: Placement,
}

impl Frame {
    fn p(&self, q: Point) -> Point {
        self.pl.unapply(q)
    }
    fn angle(&self, a: f64) -> f64 {
        let d = a - self.pl.rotation;
        norm(if self.pl.mirror { 180.0 - d } else { d })
    }
    fn arc(&self, a: Arc) -> Arc {
        Arc { centre: self.p(a.centre), radius: a.radius, start: self.angle(a.start), sweep: if self.pl.mirror { -a.sweep } else { a.sweep } }
    }
}

fn net(n: Option<u16>) -> Option<NetId> {
    n.map(|n| NetId(u32::from(n)))
}

fn shape(code: u8, raw: &[u8]) -> PadShape {
    // Altium 18+ keeps round-rect pads as round in the main record with an alternative shape
    // and corner radius (percent) in the size-and-shape block.
    if raw.len() >= 596 && raw[532] == 9 {
        return PadShape::RoundRect(raw[564]);
    }
    match code {
        2 => PadShape::Rect,
        3 => PadShape::Octagon,
        9 => PadShape::RoundRect(50),
        _ => PadShape::Round,
    }
}

fn pad(cx: &Ctx, a: &ap::Pad) -> Pad {
    let main = a.prim().sub(4);
    let raw = a.prim().sub(5);
    let ss = a.size_and_shape();
    let top = (shape(a.top_shape(), raw), p(a.top_size_x(), a.top_size_y()));
    let bot = (shape(a.bottom_shape(), &[]), p(a.bottom_size_x(), a.bottom_size_y()));
    let layer = cx.layer(a.layer());
    let i32_at = |o: usize| main.get(o..o + 4).map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    // Expansion modes (offsets 101, 102): 2 is a manual value (paste at 86, mask at 90).
    let manual = |mode: usize, at: usize| (main.get(mode) == Some(&2)).then(|| i32_at(at).map(nm)).flatten();
    let hole = (a.hole() > 0).then(|| Hole {
        diameter: nm(a.hole()),
        slot: ss.as_ref().filter(|s| s.hole_shape() == 2 && s.slot_size() > a.hole()).map(|s| nm(s.slot_size())),
        plated: a.plated(),
    });
    Pad {
        name: a.name(),
        at: p(a.x(), a.y()),
        angle: norm(a.rotation()),
        layer,
        shape: top.0,
        size: top.1,
        bottom: (layer == Layer::MultiLayer && bot != (shape(a.top_shape(), &[]), top.1)).then_some(bot),
        expansion: Expansion { mask: manual(102, 90), paste: manual(101, 86) },
        hole,
        net: net(a.net()),
    }
}

/// Outline vertices of a property record (`VXn`, `VYn`, `KINDn` with arc `CXn`, `CYn`, `Rn`,
/// `SAn`, `EAn`): straight or arc edges from each vertex to the next.
fn outline_edges(r: &PropRecord) -> Vec<Edge> {
    let n = r.pairs().iter().filter(|(k, _)| k.strip_prefix("VX").is_some_and(|d| !d.is_empty() && d.bytes().all(|c| c.is_ascii_digit()))).count();
    let at = |i: usize| -> Option<Point> { Some(pt(len(r.get(&format!("VX{i}")))?, len(r.get(&format!("VY{i}")))?)) };
    let mut out = vec![];
    for i in 0..n {
        let (Some(a), Some(b)) = (at(i), at((i + 1) % n)) else { continue };
        if r.get_i64(&format!("KIND{i}")) == Some(1) {
            let c = pt(len(r.get(&format!("CX{i}"))).unwrap_or(0), len(r.get(&format!("CY{i}"))).unwrap_or(0));
            let rad = len(r.get(&format!("R{i}"))).unwrap_or(0);
            let arc = Arc::from_angles(c, rad, num(r.get(&format!("SA{i}"))), num(r.get(&format!("EA{i}"))));
            // Run the arc from this vertex to the next.
            let arc = if arc.start_point().distance(a) <= arc.end_point().distance(a) { arc } else { Arc { start: arc.end_angle(), sweep: -arc.sweep, ..arc } };
            if rad > 0 {
                out.push(Edge::Arc { arc });
                continue;
            }
        }
        if a != b {
            out.push(Edge::Line { a, b });
        }
    }
    out
}

/// An edge chain as points, arcs flattened to 1 um.
fn edge_points(edges: &[Edge]) -> Vec<Point> {
    let mut out: Vec<Point> = vec![];
    for e in edges {
        let pts = match e {
            Edge::Line { a, b } => vec![*a, *b],
            Edge::Arc { arc } => arc.flatten(1_000),
        };
        for q in pts {
            if out.last() != Some(&q) {
                out.push(q);
            }
        }
    }
    if out.len() > 1 && out.first() == out.last() {
        out.pop();
    }
    out
}

fn ring(v: &[ap::Vertex]) -> Vec<Point> {
    let mut out: Vec<Point> = v.iter().map(|q| pt(ap::units::units_f_to_nm(q.x).round() as Coord, ap::units::units_f_to_nm(q.y).round() as Coord)).collect();
    out.dedup();
    if out.len() > 1 && out.first() == out.last() {
        out.pop();
    }
    out
}

fn region_polygon(r: &ap::Region) -> Polygon {
    Polygon { outline: ring(&r.outline(false)), holes: r.holes(false).unwrap_or_default().iter().map(|h| ring(h)).filter(|h| h.len() > 2).collect() }
}

fn stack(d: &PcbDoc, cx: &Ctx) -> LayerStack {
    let b = d.board();
    let key = |k: String| b.and_then(|b| b.get(&k));
    let side = |layer, name: &str, kind, thick: Coord| StackLayer { layer: Some(layer), name: name.into(), kind, thickness: thick, material: String::new(), dielectric_constant: None };
    let mut layers = vec![
        side(Layer::TopOverlay, "Top Overlay", StackKind::Overlay, 0),
        side(Layer::TopPaste, "Top Paste", StackKind::Paste, 0),
        side(Layer::TopSolder, "Top Solder", StackKind::SolderMask, 10_000),
    ];
    for (i, l) in d.copper_layers().iter().enumerate() {
        let al = AL::from_id(l.id);
        let plane = matches!(al, AL::Plane(_));
        let layer = cx.layer(al);
        layers.push(StackLayer {
            layer: Some(layer),
            name: l.name.clone(),
            kind: if plane { StackKind::Plane } else { StackKind::Signal },
            thickness: len(key(format!("LAYER{}COPTHICK", l.id))).unwrap_or(35_000),
            material: "Copper".into(),
            dielectric_constant: None,
        });
        if i + 1 < cx.copper.len() {
            layers.push(StackLayer {
                layer: None,
                name: format!("Dielectric {}", i + 1),
                kind: StackKind::Dielectric,
                thickness: len(key(format!("LAYER{}DIELHEIGHT", l.id))).unwrap_or(200_000),
                material: key(format!("LAYER{}DIELMATERIAL", l.id)).unwrap_or_default(),
                dielectric_constant: key(format!("LAYER{}DIELCONST", l.id)).and_then(|v| v.trim().parse().ok()),
            });
        }
    }
    layers.push(side(Layer::BottomSolder, "Bottom Solder", StackKind::SolderMask, 10_000));
    layers.push(side(Layer::BottomPaste, "Bottom Paste", StackKind::Paste, 0));
    layers.push(side(Layer::BottomOverlay, "Bottom Overlay", StackKind::Overlay, 0));
    LayerStack { layers }
}

/// Where a primitive goes: free on the board, or into component `c`'s footprint.
fn owner(comp: Option<u16>, count: usize) -> Option<usize> {
    comp.map(usize::from).filter(|&c| c < count)
}

pub fn board(project: &mut Project, d: &PcbDoc, file: &str, warnings: &mut Vec<String>) -> Board {
    let copper: Vec<u8> = d.copper_layers().iter().map(|l| l.id).collect();
    let cx = Ctx { file, copper };
    let mut b = Board { id: id(project), name: file.trim_end_matches(".PcbDoc").trim_end_matches(".pcbdoc").into(), file: file.into(), stack: stack(d, &cx), ..Default::default() };

    b.outline = d.board().map(outline_edges).unwrap_or_default();
    if b.outline.is_empty() {
        warnings.push(format!("{file}: the board has no outline"));
    }
    b.nets = d.nets().iter().map(|n| Net { name: n.get("NAME").unwrap_or_default() }).collect();
    for c in d.classes() {
        if c.get_i64("KIND") == Some(0) {
            let nets = c.pairs().into_iter().filter(|(k, _)| k.strip_prefix('M').is_some_and(|r| !r.is_empty() && r.bytes().all(|c| c.is_ascii_digit()))).map(|(_, v)| v).collect();
            b.classes.push(NetClass { name: c.get("NAME").unwrap_or_default(), nets });
        }
    }
    b.rules = d.rules().iter().map(|r| Rule::from_props(&r.pairs())).collect();
    // Altium checks only the kinds it has rules for. A disabled rule keeps our DRC from filling in
    // a default for the rest, so the imported board passes what it passed in Altium.
    for kind in [RuleKind::MinimumAnnularRing, RuleKind::BoardOutlineClearance, RuleKind::HoleSize, RuleKind::Width, RuleKind::Clearance, RuleKind::ShortCircuit, RuleKind::UnRoutedNet] {
        if !b.rules.iter().any(|r| r.kind() == kind) {
            let mut r = Rule::new(kind.clone(), &format!("{kind}_NotInAltium"), b.rules.len() as i64 + 1);
            r.set_enabled(false);
            r.set("COMMENT", "Not checked in the Altium design. Enable it to check this board for it.");
            b.rules.push(r);
        }
    }

    // Components and their frames.
    let comps = d.components();
    let mut frames = vec![];
    for (i, c) in comps.iter().enumerate() {
        let pl = Placement { at: pt(len(c.get("X")).unwrap_or(0), len(c.get("Y")).unwrap_or(0)), rotation: norm(num(c.get("ROTATION"))), mirror: c.get("LAYER").is_some_and(|l| l.eq_ignore_ascii_case("BOTTOM")) };
        frames.push(Frame { pl });
        let mut params = vec![];
        if let Some(v) = c.get("SOURCEDESCRIPTION").filter(|v| !v.is_empty()) {
            params.push(Param { name: "Description".into(), value: v });
        }
        b.components.push(Component {
            id: id(project),
            origin: origin(file, "Components6", i),
            designator: d.designator(i).unwrap_or_else(|| format!("U?{i}")),
            placement: pl,
            footprint: Footprint { name: c.get("PATTERN").unwrap_or_default(), description: c.get("FOOTPRINTDESCRIPTION").unwrap_or_default(), items: vec![], bodies: vec![] },
            params,
            unique_id: c.get("SOURCEUNIQUEID").or_else(|| c.get("UNIQUEID")).unwrap_or_default(),
            locked: c.get_bool("LOCKED").unwrap_or(false),
        });
    }
    let n = comps.len();
    let put = |b: &mut Board, project: &mut Project, comp: Option<usize>, stream: &str, i: usize, netid: Option<NetId>, kind: Kind| {
        let item = Item { id: id(project), origin: origin(cx.file, stream, i), net: netid, kind };
        match comp {
            Some(c) => b.components[c].footprint.items.push(item),
            None => b.items.push(item),
        }
    };
    // Into the owning footprint's frame, with its layers seen from the top.
    let side = |comp: Option<usize>, l: Layer| match comp {
        Some(c) if frames[c].pl.mirror => cx.flip(l),
        _ => l,
    };

    for (i, t) in d.tracks().iter().enumerate() {
        let comp = owner(t.component(), n);
        let (a, bb) = (p(t.x1(), t.y1()), p(t.x2(), t.y2()));
        let (a, bb) = match comp {
            Some(c) => (frames[c].p(a), frames[c].p(bb)),
            None => (a, bb),
        };
        let layer = side(comp, cx.layer(t.layer()));
        put(&mut b, project, comp, "Tracks6", i, net(t.net()), Kind::Track { layer, a, b: bb, width: nm(t.width()) });
    }
    for (i, t) in d.arcs().iter().enumerate() {
        let comp = owner(t.component(), n);
        let arc = Arc::from_angles(p(t.cx(), t.cy()), nm(t.radius()), t.start_angle(), t.end_angle());
        let arc = comp.map_or(arc, |c| frames[c].arc(arc));
        let layer = side(comp, cx.layer(t.layer()));
        put(&mut b, project, comp, "Arcs6", i, net(t.net()), Kind::Arc { layer, arc, width: nm(t.width()) });
    }
    for (i, v) in d.vias().iter().enumerate() {
        let comp = owner(v.component(), n);
        let at = p(v.x(), v.y());
        let at = comp.map_or(at, |c| frames[c].p(at));
        let via = Via { at, diameter: nm(v.diameter()), hole: nm(v.hole()), from: cx.layer(v.from_layer()), to: cx.layer(v.to_layer()) };
        put(&mut b, project, comp, "Vias6", i, net(v.net()), Kind::Via(via));
    }
    for (i, a) in d.pads().iter().enumerate() {
        let comp = owner(a.component(), n);
        let mut pd = pad(&cx, a);
        if let Some(c) = comp {
            pd.at = frames[c].p(pd.at);
            pd.angle = frames[c].angle(pd.angle);
            pd.layer = side(comp, pd.layer);
        }
        let netid = pd.net;
        put(&mut b, project, comp, "Pads6", i, netid, Kind::Pad(pd));
    }
    for (i, f) in d.fills().iter().enumerate() {
        let comp = owner(f.component(), n);
        let (a, bb) = (p(f.x1(), f.y1()), p(f.x2(), f.y2()));
        let (mut a, mut bb, mut angle) = (a, bb, norm(f.rotation()));
        if let Some(c) = comp {
            let fr = &frames[c];
            let centre = fr.p(pt((a.x + bb.x) / 2, (a.y + bb.y) / 2));
            let half = pt((bb.x - a.x).abs() / 2, (bb.y - a.y).abs() / 2);
            (a, bb) = (centre - half, centre + half);
            let d = angle - fr.pl.rotation;
            angle = norm(if fr.pl.mirror { -d } else { d });
        }
        let layer = side(comp, cx.layer(f.layer()));
        put(&mut b, project, comp, "Fills6", i, net(f.net()), Kind::Fill { layer, a, b: bb, angle });
    }
    // Texts: designator and comment strings are flagged at bytes 41 and 40 of the main block.
    for (i, t) in d.texts().iter().enumerate() {
        let comp = owner(t.component(), n);
        let main = t.prim().sub(0);
        let (is_comment, is_designator) = (main.get(40) == Some(&1), main.get(41) == Some(&1));
        let mut text = d.text_string(t);
        if let Some(c) = comp {
            let rec = &comps[c];
            if is_designator {
                if rec.get_bool("NAMEON") == Some(false) {
                    continue;
                }
                text = b.components[c].designator.clone();
            }
            if is_comment {
                b.components[c].params.insert(0, Param { name: "Comment".into(), value: text.clone() });
                if rec.get_bool("COMMENTON") != Some(true) {
                    continue;
                }
            }
        }
        let mut tx = Text { layer: cx.layer(t.layer()), at: p(t.x(), t.y()), text, height: nm(t.height()), stroke: nm(t.stroke_width()), angle: norm(t.rotation()), mirror: t.mirrored() };
        if let Some(c) = comp {
            let fr = &frames[c];
            tx.at = fr.p(tx.at);
            tx.angle = norm(tx.angle - fr.pl.rotation);
            tx.mirror ^= fr.pl.mirror;
            tx.layer = side(comp, tx.layer);
        }
        put(&mut b, project, comp, "Texts6", i, None, Kind::Text(tx));
    }

    // Regions: polygon fills go to their pours; board cutouts to the board; the rest are items.
    let polys = d.polygons();
    let mut fills: Vec<Vec<Polygon>> = vec![vec![]; polys.len()];
    for (i, r) in d.regions().iter().enumerate() {
        let poly = region_polygon(r);
        if poly.outline.len() < 3 {
            continue;
        }
        if let Some(pi) = r.polygon().map(usize::from).filter(|&k| k < polys.len()) {
            fills[pi].push(poly);
            continue;
        }
        let props = r.props();
        let layer = cx.layer(r.v7_layer().unwrap_or(r.layer()));
        let kind = match r.kind().unwrap_or(0) {
            _ if props.get_bool("ISBOARDCUTOUT") == Some(true) => RegionKind::BoardCutout,
            0 if layer == Layer::KeepOut || props.get_bool("ISKEEPOUT") == Some(true) => RegionKind::KeepOut,
            0 => RegionKind::Copper,
            1 => RegionKind::Cutout,
            5 => RegionKind::BoardCutout,
            _ => RegionKind::KeepOut,
        };
        if kind == RegionKind::BoardCutout {
            let o = &poly.outline;
            b.cutouts.push((0..o.len()).map(|k| Edge::Line { a: o[k], b: o[(k + 1) % o.len()] }).collect());
            continue;
        }
        let comp = owner(r.component(), n);
        let poly = match comp {
            Some(c) => Polygon { outline: poly.outline.iter().map(|q| frames[c].p(*q)).collect(), holes: poly.holes.iter().map(|h| h.iter().map(|q| frames[c].p(*q)).collect()).collect() },
            None => poly,
        };
        let layer = side(comp, layer);
        put(&mut b, project, comp, "Regions6", i, net(r.net()), Kind::Region { layer, polygon: poly, kind });
    }
    for (i, (pr, fill)) in polys.iter().zip(fills).enumerate() {
        let layer = pr.get("LAYER").and_then(|l| AL::from_v7_name(&l)).map(|l| cx.layer(l));
        let Some(layer) = layer.filter(|l| l.is_copper()) else {
            warnings.push(format!("{file}: polygon {i} is not on a copper layer and was skipped"));
            continue;
        };
        let netid = pr.get_i64("NET").and_then(|v| u32::try_from(v).ok()).filter(|&v| (v as usize) < b.nets.len()).map(NetId);
        let outline = edge_points(&outline_edges(pr));
        let pour = Pour {
            name: pr.get("NAME").unwrap_or_else(|| format!("Polygon {i}")),
            layer,
            outline,
            net: netid,
            order: pr.get_i64("POURINDEX").and_then(|v| u32::try_from(v).ok()).unwrap_or(i as u32),
            remove_islands: pr.get_bool("REMOVEDEAD").unwrap_or(true),
            settings: Default::default(),
            fill: if pr.get_bool("SHELVED") == Some(true) { vec![] } else { fill },
        };
        put(&mut b, project, None, "Polygons6", i, netid, Kind::Pour(pour));
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_round_trips_through_placement() {
        for mirror in [false, true] {
            let fr = Frame { pl: Placement { at: pt(1000, 2000), rotation: 90.0, mirror } };
            let q = pt(1500, 2700);
            let back = fr.pl.apply(fr.p(q));
            assert!((back.x - q.x).abs() <= 1 && (back.y - q.y).abs() <= 1);
            let a = fr.angle(30.0);
            assert!((fr.pl.angle(a) - 30.0).abs() < 1e-9);
        }
    }

    #[test]
    fn outline_arcs_run_vertex_to_vertex() {
        // A 10 mil square with its last edge an arc bulging outwards, given end to start.
        let r = PropRecord::from_pairs(&[
            ("VX0", "0mil"), ("VY0", "0mil"), ("KIND0", "0"),
            ("VX1", "10mil"), ("VY1", "0mil"), ("KIND1", "0"),
            ("VX2", "10mil"), ("VY2", "10mil"), ("KIND2", "1"), ("CX2", "5mil"), ("CY2", "10mil"), ("R2", "5mil"), ("SA2", "0"), ("EA2", "180"),
            ("VX3", "0mil"), ("VY3", "10mil"), ("KIND3", "0"),
        ]);
        let e = outline_edges(&r);
        assert_eq!(e.len(), 4);
        let Edge::Arc { arc } = &e[2] else { panic!("arc expected") };
        assert!(arc.start_point().distance(pt(254_000, 254_000)) < 2.0);
        assert!(arc.end_point().distance(pt(0, 254_000)) < 2.0);
    }
}
