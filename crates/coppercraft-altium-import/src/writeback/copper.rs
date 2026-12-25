//! Filled shapes as Altium keeps them, each one twice: Regions6 has points and
//! ShapeBasedRegions6 has vertices. Free copper, cutouts and keepouts, those of a part, and the
//! copper of a pour.

use super::{Owner, footprint_layer, set_net};
use crate::keepout;
use coppercraft_altium::pcb::{self as ap, PcbDoc, Primitive, PropRecord};
use coppercraft_model::Id;
use coppercraft_model::geom::{Point, Polygon};
use coppercraft_model::pcb::{Board, Edge, Kind, Layer, RegionKind};
use std::collections::BTreeSet;

/// What the writer has to know of a board's objects from before they were made new.
#[derive(Default)]
pub(super) struct Known {
    /// Keepouts on copper that Altium drew as a track, an arc or a fill, and are one again.
    pub keepouts: BTreeSet<Id>,
    /// Pours whose copper no longer suits the board.
    pub stale: BTreeSet<Id>,
}

impl Known {
    /// Of a board written over its original, where only what has no origin is new.
    pub fn of(board: &Board) -> Known {
        let new = board.items.iter().any(|i| i.origin.is_none() && matches!(i.kind, Kind::Pour(_)));
        Known { stale: if new { coppercraft_pour::stale(board).into_iter().collect() } else { BTreeSet::new() }, ..Known::default() }
    }

    /// Of a board written from scratch: everything becomes new.
    pub fn forget(board: &mut Board) -> Known {
        let mut keepouts = BTreeSet::new();
        let free = board.items.iter_mut().chain(&mut board.shelved).map(|i| &mut **i);
        for it in board.components.iter_mut().flat_map(|c| &mut c.footprint.items).chain(free) {
            let Some(from) = it.origin.take() else { continue };
            if let Kind::Region { layer, polygon, kind: RegionKind::KeepOut } = &it.kind
                && let Some(kind) = keepout::drawn(&from.stream, *layer, polygon)
            {
                it.kind = kind;
                keepouts.insert(it.id);
            }
        }
        board.components.iter_mut().for_each(|c| c.origin = None);
        Known { keepouts, ..Known::default() }
    }
}

/// Write a filled shape, pour cutout or keepout of a new component, or free on the board.
/// `false` when the file has no such layer or the shape is one a new region cannot say yet: a
/// board cutout with a hole in it, or a keepout that is on neither copper nor the keepout layer.
pub(super) fn add_region(doc: &mut PcbDoc, owner: Option<Owner>, layer: Layer, polygon: &Polygon, kind: RegionKind, net: Option<f64>, file: &str) -> bool {
    let pl = owner.map(|o| o.c.placement.xf()).unwrap_or_default();
    if kind == RegionKind::BoardCutout {
        let ring: Vec<Point> = polygon.outline.iter().map(|&p| pl.apply(p)).collect();
        let ok = ring.len() > 2 && polygon.holes.is_empty();
        if ok {
            let edges: Vec<Edge> = ring.iter().zip(ring.iter().cycle().skip(1)).map(|(&a, &b)| Edge::Line { a, b }).collect();
            super::new::cutout(&edges, owner.map(|o| o.index), doc);
        }
        return ok;
    }
    let code = match kind {
        RegionKind::Copper | RegionKind::Teardrop => "0",
        RegionKind::KeepOut if layer == Layer::KeepOut || layer.is_copper() => "0",
        RegionKind::Cutout => "1",
        _ => return false,
    };
    let Some(on) = footprint_layer(doc, file, pl, layer) else { return false };
    push(doc, &on, code, -1, polygon, |p| pl.apply(p), |region| {
        region.set_component(owner.map(|o| o.index));
        region.set_keepout(kind == RegionKind::KeepOut);
        if kind == RegionKind::KeepOut {
            let mut props = region.props();
            props.set("KEEPOUTRESTRICTIONS", "31");
            region.set_props(&props);
        }
        if let Some(v) = net {
            set_net(region, v);
        }
    });
    true
}

/// Write `fill` as the copper of the file's last polygon. The net is the polygon's.
pub(super) fn add_fill(doc: &mut PcbDoc, layer: Layer, fill: &[Polygon], file: &str) {
    let Some(on) = footprint_layer(doc, file, Default::default(), layer) else { return };
    let Some(polygon) = doc.polygons().len().checked_sub(1).and_then(|n| u16::try_from(n).ok()) else { return };
    for (k, piece) in (0..).zip(fill) {
        push(doc, &on, "0", k, piece, |p| p, |region| region.patch(5, &polygon.to_le_bytes()));
    }
}

/// One shape on layer `on` (its number and name) in both streams, finished by `finish`.
fn push(doc: &mut PcbDoc, on: &(u8, String), code: &str, piece: i32, polygon: &Polygon, at: impl Fn(Point) -> Point, finish: impl Fn(&mut ap::Region)) {
    let unit = |p: &Point| {
        let p = at(*p);
        (ap::nm_to_units(p.x), ap::nm_to_units(p.y))
    };
    let verts: Vec<ap::OutlineVertex> = polygon.outline.iter().map(unit).map(|(x, y)| ap::OutlineVertex { x, y, arc: None }).collect();
    let holes: Vec<Vec<(i32, i32)>> = polygon.holes.iter().map(|h| h.iter().map(unit).collect()).collect();
    let props = PropRecord::from_pairs(&[
        ("V7_LAYER", on.1.as_str()),
        ("NAME", " "),
        ("KIND", code),
        ("SUBPOLYINDEX", &piece.to_string()),
        ("UNIONINDEX", "0"),
        ("ARCRESOLUTION", "0.5mil"),
        // The same in both streams: with TRUE in the second, Altium reads two regions.
        ("ISSHAPEBASED", "FALSE"),
        ("CAVITYHEIGHT", "0mil"),
    ]);
    for shape in [false, true] {
        let mut region = ap::build::region_with_holes(on.0, &props, &verts, &holes, shape);
        finish(&mut region);
        if shape { doc.shape_regions_mut() } else { doc.regions_mut() }.push(region);
    }
}
