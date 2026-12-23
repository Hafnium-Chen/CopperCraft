use coppercraft_geom::{Arc, Placement, Point, Polygon};
use coppercraft_model::pcb::{Component, Text};

/// Where an object's own coordinates land on the board: a footprint's under its part's placement,
/// a free object's as they are.
#[derive(Clone, Copy)]
pub struct Place(pub Option<Placement>);

impl Place {
    /// For objects placed straight on the board.
    pub const FREE: Place = Place(None);

    pub fn of(comp: &Component) -> Place {
        Place(Some(comp.placement.xf()))
    }

    pub fn p(&self, p: Point) -> Point {
        self.0.map_or(p, |pl| pl.apply(p))
    }

    /// On a bottom-side part, whose objects land on the opposite layers.
    pub fn mirror(&self) -> bool {
        self.0.is_some_and(|p| p.mirror)
    }

    pub fn angle(&self, a: f64) -> f64 {
        self.0.map_or(a, |p| p.angle(a))
    }

    pub fn arc(&self, a: &Arc) -> Arc {
        match self.0 {
            None => *a,
            Some(pl) => Arc { centre: pl.apply(a.centre), radius: a.radius, start: pl.angle(a.start), sweep: if pl.mirror { -a.sweep } else { a.sweep } },
        }
    }

    pub fn ring(&self, r: &[Point]) -> Vec<Point> {
        r.iter().map(|p| self.p(*p)).collect()
    }

    pub fn polygon(&self, g: &Polygon) -> Polygon {
        Polygon { outline: self.ring(&g.outline), holes: g.holes.iter().map(|h| self.ring(h)).collect() }
    }

    /// The text as it lands, still on its own layer (see [`crate::font::placed_text`]).
    pub fn text(&self, t: &Text) -> Text {
        self.0.map_or_else(|| t.clone(), |pl| crate::font::placed_text(t, &pl))
    }
}
