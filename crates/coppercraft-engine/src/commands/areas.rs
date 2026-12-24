//! Areas drawn by their corners: solid regions on any layer, polygon pour cutouts, board cutouts
//! and keepout tracks.

use super::P;
use super::board::{LayerArg, layer, push, self_intersection};
use crate::{Command, Error, Result, params};
use coppercraft_model::geom::{Point, Polygon};
use coppercraft_model::pcb;
use serde::Deserialize;
use serde_json::json;

pub fn all() -> Vec<&'static Command> {
    vec![&PCB_PLACE_REGION, &PCB_PLACE_KEEPOUT_TRACK]
}

/// The closed ring through `points`, refused when it has no area or its sides cross.
pub(crate) fn ring(points: &[P], what: &str) -> Result<Vec<Point>> {
    let mut ring: Vec<Point> = points.iter().map(|p| p.pt()).collect();
    ring.dedup();
    if ring.len() > 1 && ring.first() == ring.last() {
        ring.pop();
    }
    if ring.len() < 3 || coppercraft_model::geom::ring_area(&ring).abs() < 1.0 {
        return Err(Error::Refused(format!("a {what} needs an area: give three or more `points` that are not in a line")));
    }
    if self_intersection(&ring).is_some() {
        return Err(Error::Refused(format!("the {what}'s sides cross: reorder the points")));
    }
    Ok(ring)
}

/// Whether `p` is inside (or on) the board outline. A board without an outline holds everything.
pub(crate) fn on_board(b: &pcb::Board, p: Point) -> bool {
    let mut o: Vec<Point> = vec![];
    for e in &b.outline {
        match e {
            pcb::Edge::Line { a, .. } => o.push(*a),
            pcb::Edge::Arc { arc } => {
                let pts = arc.flatten(2000);
                o.extend(&pts[..pts.len().saturating_sub(1)]);
            }
        }
    }
    o.len() < 3 || inside(&o, p)
}

/// Even-odd point in polygon; points on an edge count as inside.
pub(crate) fn inside(ring: &[Point], p: Point) -> bool {
    let mut odd = false;
    for i in 0..ring.len() {
        let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
        if coppercraft_model::geom::distance_to_segment(p, a, b) < 1.0 {
            return true;
        }
        if (a.y > p.y) != (b.y > p.y) {
            let x = a.x as f64 + (p.y - a.y) as f64 * (b.x - a.x) as f64 / (b.y - a.y) as f64;
            if (p.x as f64) < x {
                odd = !odd;
            }
        }
    }
    odd
}

cmd!(PCB_PLACE_REGION, "pcb.place.region", "Solid Region", "Place a filled polygon through `points`. `kind` is \"copper\" (a solid region on any layer, with an optional `net` on copper), \"pour_cutout\" (an area pours on that copper layer leave empty), \"board_cutout\" (a hole cut through the board, inside the outline: it goes in the Gerber outline and DRC keeps copper the edge clearance from it) or \"keepout\" (no copper on that layer, or on every layer with \"all\"). Run pcb.pour.repour after a cutout.", edits: true,
    example: json!({"board": 0, "kind": "copper", "layer": "top", "net": "GND", "points": [["5mm", "5mm"], ["12mm", "5mm"], ["12mm", "9mm"]]}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { #[serde(default)] board: usize, points: Vec<P>, kind: Option<String>, layer: Option<LayerArg>, net: Option<String> }
        let a: A = params("pcb.place.region", v)?;
        let b = s.project.boards.get(a.board).map(|x| &**x).ok_or_else(|| Error::Refused(format!("no board {}", a.board)))?;
        let kind = match a.kind.as_deref().unwrap_or("copper").to_ascii_lowercase().replace([' ', '-'], "_").as_str() {
            "copper" | "solid" | "region" => pcb::RegionKind::Copper,
            "pour_cutout" | "polygon_cutout" | "cutout" => pcb::RegionKind::Cutout,
            "board_cutout" => pcb::RegionKind::BoardCutout,
            "keepout" | "keep_out" => pcb::RegionKind::KeepOut,
            k => return Err(Error::Refused(format!("`{k}` is not a region kind (use copper, pour_cutout, board_cutout or keepout)"))),
        };
        let what = match kind {
            pcb::RegionKind::Copper => "region",
            pcb::RegionKind::Cutout => "pour cutout",
            pcb::RegionKind::BoardCutout => "board cutout",
            pcb::RegionKind::KeepOut => "keepout",
            pcb::RegionKind::Teardrop => "teardrop",
        };
        let ring = ring(&a.points, what)?;
        let default = match kind {
            pcb::RegionKind::KeepOut => LayerArg::S("all".into()),
            pcb::RegionKind::BoardCutout => LayerArg::S("multilayer".into()),
            _ => LayerArg::N(0),
        };
        let l = layer(b, a.layer.as_ref().unwrap_or(&default))?;
        match kind {
            pcb::RegionKind::Copper if a.net.is_some() && !l.is_copper() => return Err(Error::Refused("only copper carries a net: leave `net` out, or put the region on a copper layer".into())),
            pcb::RegionKind::Cutout if !l.is_copper() => return Err(Error::Refused("a pour cutout goes on the copper layer of the pour it cuts (top, bottom or a number)".into())),
            pcb::RegionKind::KeepOut if !matches!(l, pcb::Layer::Copper(_) | pcb::Layer::KeepOut) => return Err(Error::Refused("a keepout goes on a copper layer or \"all\"".into())),
            pcb::RegionKind::BoardCutout => {
                if let Some(p) = ring.iter().find(|p| !on_board(b, **p)) {
                    return Err(Error::Refused(format!("the board cutout's corner ({:.2}mm, {:.2}mm) is outside the board outline: cut inside the board, or change the outline (pcb.outline.polygon)", p.x as f64 / 1e6, p.y as f64 / 1e6)));
                }
            }
            _ => {}
        }
        let net = if kind == pcb::RegionKind::Copper { a.net } else { None };
        let l = if kind == pcb::RegionKind::BoardCutout { pcb::Layer::MultiLayer } else { l };
        push(s, a.board, net, pcb::Kind::Region { layer: l, polygon: Polygon::new(ring), kind })
    });

cmd!(PCB_PLACE_KEEPOUT_TRACK, "pcb.place.keepout_track", "Keepout Track", "Draw a keepout line through `points`, `width` wide (default 0.25mm), on one copper layer or every layer (`layer`: \"all\", the default). No copper may cross it: use it to fence off an area or keep routing away from an edge. Each segment becomes a keepout region.", edits: true,
    example: json!({"board": 0, "points": [["2mm", "2mm"], ["20mm", "2mm"]], "width": "0.5mm", "layer": "all"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { #[serde(default)] board: usize, points: Vec<P>, width: Option<super::Len>, layer: Option<LayerArg> }
        let a: A = params("pcb.place.keepout_track", v)?;
        let b = s.project.boards.get(a.board).map(|x| &**x).ok_or_else(|| Error::Refused(format!("no board {}", a.board)))?;
        let l = layer(b, a.layer.as_ref().unwrap_or(&LayerArg::S("all".into())))?;
        if !matches!(l, pcb::Layer::Copper(_) | pcb::Layer::KeepOut) {
            return Err(Error::Refused("a keepout goes on a copper layer or \"all\"".into()));
        }
        let w = a.width.map_or(250_000, |w| w.0);
        if w <= 0 {
            return Err(Error::Refused("a keepout track needs a width above zero".into()));
        }
        let pts: Vec<Point> = a.points.iter().map(|p| p.pt()).collect();
        let segs: Vec<(Point, Point)> = pts.windows(2).map(|q| (q[0], q[1])).filter(|(p, q)| p != q).collect();
        if segs.is_empty() {
            return Err(Error::Refused("a keepout track needs two different `points`".into()));
        }
        let mut ids = vec![];
        for (p, q) in segs {
            // The track's outline: a rectangle around the segment, its ends out by half the width.
            let (dx, dy) = ((q.x - p.x) as f64, (q.y - p.y) as f64);
            let len = dx.hypot(dy);
            let (ux, uy) = (dx / len * w as f64 / 2.0, dy / len * w as f64 / 2.0);
            let at = |p: Point, sx: f64, sy: f64| Point { x: (p.x as f64 + sx).round() as i64, y: (p.y as f64 + sy).round() as i64 };
            let ring = vec![at(p, -ux - uy, -uy + ux), at(q, ux - uy, uy + ux), at(q, ux + uy, uy - ux), at(p, -ux + uy, -uy - ux)];
            let r = push(s, a.board, None, pcb::Kind::Region { layer: l, polygon: Polygon::new(ring), kind: pcb::RegionKind::KeepOut })?;
            ids.push(r["id"].clone());
        }
        Ok(json!({"ids": ids}))
    });

#[cfg(test)]
mod tests {
    use crate::Session;
    use coppercraft_model::{Project, pcb};
    use serde_json::json;

    fn board() -> Session {
        let mut s = crate::session_with(Project::new("t"));
        s.run("pcb.board.add", json!({"name": "Main"})).unwrap();
        s.run("pcb.outline.rect", json!({"a": [0, 0], "b": ["30mm", "20mm"]})).unwrap();
        s
    }

    fn kinds(s: &Session) -> Vec<(pcb::Layer, pcb::RegionKind)> {
        s.project.boards[0].items.iter().filter_map(|i| match &i.kind { pcb::Kind::Region { layer, kind, .. } => Some((*layer, *kind)), _ => None }).collect()
    }

    #[test]
    fn regions_go_on_any_layer_and_cutouts_cut() {
        let mut s = board();
        let tri = json!([["5mm", "5mm"], ["12mm", "5mm"], ["12mm", "9mm"]]);
        s.run("pcb.place.region", json!({"points": tri, "layer": "mechanical1"})).unwrap();
        s.run("pcb.place.region", json!({"points": tri, "kind": "pour_cutout", "layer": "bottom"})).unwrap();
        s.run("pcb.place.region", json!({"points": tri, "kind": "board_cutout"})).unwrap();
        s.run("pcb.place.region", json!({"points": tri, "kind": "keepout"})).unwrap();
        assert_eq!(kinds(&s), vec![
            (pcb::Layer::Mechanical(1), pcb::RegionKind::Copper),
            (pcb::Layer::Copper(1), pcb::RegionKind::Cutout),
            (pcb::Layer::MultiLayer, pcb::RegionKind::BoardCutout),
            (pcb::Layer::KeepOut, pcb::RegionKind::KeepOut),
        ]);
        // Refusals say what to do.
        let e = s.run("pcb.place.region", json!({"points": tri, "layer": "top_silk", "net": "GND"})).unwrap_err().to_string();
        assert!(e.contains("only copper carries a net"), "{e}");
        let e = s.run("pcb.place.region", json!({"points": [["25mm", "15mm"], ["40mm", "15mm"], ["40mm", "18mm"]], "kind": "board_cutout"})).unwrap_err().to_string();
        assert!(e.contains("outside the board outline"), "{e}");
        let e = s.run("pcb.place.region", json!({"points": [[0, 0], ["1mm", 0], ["2mm", 0]]})).unwrap_err().to_string();
        assert!(e.contains("needs an area"), "{e}");
        // A fill goes on a paste layer too.
        s.run("pcb.place.fill", json!({"a": ["1mm", "1mm"], "b": ["3mm", "3mm"], "layer": "top_paste"})).unwrap();
        assert!(s.project.boards[0].items.iter().any(|i| matches!(i.kind, pcb::Kind::Fill { layer: pcb::Layer::TopPaste, .. })));
    }

    #[test]
    fn a_board_cutout_reaches_gerbers_and_drc() {
        let mut s = board();
        let sq = json!([["10mm", "6mm"], ["16mm", "6mm"], ["16mm", "12mm"], ["10mm", "12mm"]]);
        s.run("pcb.place.region", json!({"points": sq, "kind": "board_cutout"})).unwrap();
        let b = &s.project.boards[0];
        let edge = coppercraft_gerber::render(b, &coppercraft_gerber::Options::default()).into_iter().find(|f| f.0.ends_with("Edge_Cuts.gbr")).unwrap().1;
        // Four outline sides plus four cutout sides.
        assert_eq!(edge.matches("D01").count(), 8, "{edge}");
        // A track through the cutout is a DRC violation.
        s.run("pcb.place.line", json!({"board": 0, "layer": 0, "points": [["13mm", "2mm"], ["13mm", "18mm"]], "width": "0.25mm"})).unwrap();
        let drc = s.run("pcb.drc", json!({})).unwrap();
        assert!(drc["errors"].as_u64().unwrap() > 0, "{drc}");
    }

    #[test]
    fn a_keepout_track_keeps_copper_out() {
        let mut s = board();
        let r = s.run("pcb.place.keepout_track", json!({"points": [["2mm", "10mm"], ["28mm", "10mm"]], "width": "0.5mm"})).unwrap();
        assert_eq!(r["ids"].as_array().unwrap().len(), 1);
        assert_eq!(kinds(&s), vec![(pcb::Layer::KeepOut, pcb::RegionKind::KeepOut)]);
        // A track across it is a keepout violation.
        s.run("pcb.place.line", json!({"board": 0, "layer": 0, "points": [["15mm", "5mm"], ["15mm", "15mm"]], "width": "0.25mm"})).unwrap();
        let drc = s.run("pcb.drc", json!({})).unwrap();
        assert!(drc["violations"].as_array().unwrap().iter().any(|v| v["kind"] == "keep_out"), "{drc}");
    }
}
