use crate::Place;
use coppercraft_geom::{Arc, Coord, Point, Polygon, pt, ring_area};
use coppercraft_model::outline::fill_ring;
use coppercraft_model::pcb::{Board, Kind, Layer, RegionKind};
use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay::{Overlay, ShapeType};
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::i_float::int::point::IntPoint;

/// What a track, arc, fill or region covers on the board, exactly.
pub enum Shape {
    /// A line of a width with round ends.
    Line(Point, Point, Coord),
    /// An arc of a width with round ends.
    Arc(Arc, Coord),
    Area(Polygon),
}

impl Shape {
    /// The shape of `kind` and the layer it is drawn on, before a bottom-side part's flip. None for
    /// a pad or a via, which differ by layer, and for text, dimensions and pours, which are many
    /// shapes.
    pub fn of(kind: &Kind, place: Place) -> Option<(Layer, Shape)> {
        Some(match kind {
            Kind::Track { layer, a, b, width } => (*layer, Shape::Line(place.p(*a), place.p(*b), *width)),
            Kind::Arc { layer, arc, width } => (*layer, Shape::Arc(place.arc(arc), *width)),
            Kind::Fill { layer, a, b, angle } => (*layer, Shape::Area(Polygon::new(place.ring(&fill_ring(*a, *b, *angle))))),
            Kind::Region { layer, polygon, .. } => (*layer, Shape::Area(place.polygon(polygon))),
            _ => return None,
        })
    }
}

/// A polygon's rings, outline first.
pub fn rings(g: Polygon) -> Vec<Vec<Point>> {
    std::iter::once(g.outline).chain(g.holes).collect()
}

/// The outlines of the board's cutout regions, its own and those in footprints. The board also
/// keeps cutouts drawn as edges, in [`Board::cutouts`].
pub fn cutouts(board: &Board) -> Vec<Vec<Point>> {
    let one = |kind: &Kind, place: Place| match kind {
        Kind::Region { polygon, kind: RegionKind::BoardCutout, .. } => Some(place.ring(&polygon.outline)),
        _ => None,
    };
    let placed = board.items.iter().filter_map(|i| one(&i.kind, Place::FREE));
    let in_parts = board.components.iter().flat_map(|c| c.footprint.items.iter().filter_map(move |i| one(&i.kind, Place::of(c))));
    placed.chain(in_parts).collect()
}

/// What is left of the area inside `outline` once each of `cuts` is taken out: one polygon per
/// piece. A cut may cross or touch the outline or another cut. With no cuts it is the outline as given.
pub fn less(outline: Vec<Point>, cuts: &[Vec<Point>]) -> Vec<Polygon> {
    if cuts.is_empty() {
        return vec![Polygon::new(outline)];
    }
    let mut o: Overlay<i64> = Overlay::new(outline.len() + cuts.iter().map(Vec::len).sum::<usize>());
    // All wound one way, so two cuts that overlap never cancel out.
    let ring = |r: &[Point]| {
        let points = r.iter().map(|p| IntPoint::new(p.x, p.y));
        if ring_area(r) < 0.0 { points.rev().collect() } else { points.collect::<Vec<_>>() }
    };
    o.add_contour(&ring(&outline), ShapeType::Subject);
    for c in cuts {
        o.add_contour(&ring(c), ShapeType::Clip);
    }
    polygons(o.overlay(OverlayRule::Difference, FillRule::NonZero))
}

/// The shapes an overlay gives, as polygons: its first ring is the outline, the others are holes.
pub(crate) fn polygons(shapes: Vec<Vec<Vec<IntPoint<i64>>>>) -> Vec<Polygon> {
    shapes.into_iter().filter_map(|shape| {
        let mut rings = shape.into_iter().map(|r| r.into_iter().map(|p| pt(p.x, p.y)).collect::<Vec<Point>>());
        Some(Polygon { outline: rings.next()?, holes: rings.collect() })
    }).collect()
}
