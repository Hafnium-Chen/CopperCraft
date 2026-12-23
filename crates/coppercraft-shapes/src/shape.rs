use crate::Place;
use coppercraft_geom::{Arc, Coord, Point, Polygon};
use coppercraft_model::outline::fill_ring;
use coppercraft_model::pcb::{Board, Kind, Layer, RegionKind};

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
