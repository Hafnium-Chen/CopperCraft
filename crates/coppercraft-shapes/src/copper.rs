use crate::Place;
use coppercraft_geom::Point;
use coppercraft_model::Id;
use coppercraft_model::pcb::{Board, Layer, Pad, PadShape, StackKind, Via};
use std::collections::HashMap;

/// A board's copper layers, top to bottom. A layer's place in the list is its position.
#[derive(Debug, Clone)]
pub struct Copper(pub Vec<Layer>);

/// [`Copper::pos`] for a plain list of a board's copper layers.
pub fn layer_pos(layers: &[Layer], l: Layer) -> Option<usize> {
    layers.iter().position(|x| *x == l).or(match l {
        Layer::Copper(i) if (i as usize) < layers.len() => Some(i as usize),
        _ => None,
    })
}

/// What a pad has at one copper position.
pub struct PadOn {
    /// The position on the board, after a bottom-side part's flip.
    pub at: usize,
    /// The shape and size there: a pad can have others on its bottom side.
    pub shape: PadShape,
    pub size: Point,
    /// Whether the pad is on this layer at all. Its hole goes through the others too.
    pub here: bool,
}

impl Copper {
    pub fn of(board: &Board) -> Copper {
        let layers: Vec<Layer> = board.stack.layers.iter().filter(|l| matches!(l.kind, StackKind::Signal | StackKind::Plane)).filter_map(|l| l.layer).collect();
        Copper(if layers.is_empty() { vec![Layer::Copper(0), Layer::Copper(1)] } else { layers })
    }

    /// How many copper layers there are, never 0.
    pub fn count(&self) -> usize {
        self.0.len()
    }

    /// The position of `l`: where the stack lists it, else by its number (a stack that lists an
    /// internal plane as `Plane` still has copper layer `i` in position `i`).
    pub fn pos(&self, l: Layer) -> Option<usize> {
        layer_pos(&self.0, l)
    }

    /// The position an object at `pos` lands on: on a bottom-side part, counted from the bottom.
    pub fn flip(&self, pos: usize, mirror: bool) -> usize {
        if mirror { self.count() - 1 - pos } else { pos }
    }

    /// The name rule scopes know layer `l` by (`OnLayer('Top Layer')`), for an object on a
    /// bottom-side part when `mirror`: none when `l` is not copper.
    pub fn name(&self, l: Layer, mirror: bool) -> Option<String> {
        match l {
            Layer::MultiLayer => Some("MultiLayer".into()),
            Layer::Copper(_) => {
                let p = *self.targets(l, mirror).first()?;
                Some(if p == 0 {
                    "Top Layer".into()
                } else if p + 1 == self.count() {
                    "Bottom Layer".into()
                } else {
                    format!("Mid-Layer {p}")
                })
            }
            Layer::Plane(i) => Some(format!("Internal Plane {i}")),
            _ => None,
        }
    }

    /// The positions an object on layer `l` lands on: none when `l` is not copper.
    pub fn targets(&self, l: Layer, mirror: bool) -> Vec<usize> {
        match l {
            Layer::Copper(_) | Layer::Plane(_) => self.pos(l).map(|p| self.flip(p, mirror)).into_iter().collect(),
            Layer::MultiLayer => (0..self.count()).collect(),
            _ => vec![],
        }
    }

    /// 0 for the top position, 1 for the bottom one, none for an inner one.
    pub fn side(&self, pos: usize) -> Option<usize> {
        if pos == 0 {
            Some(0)
        } else if pos + 1 == self.count() {
            Some(1)
        } else {
            None
        }
    }

    /// The first and last positions a via joins; none when it uses a layer the stack does not have.
    pub fn via(&self, v: &Via) -> Option<(usize, usize)> {
        let (a, b) = (self.pos(v.from)?, self.pos(v.to)?);
        Some((a.min(b), a.max(b)))
    }

    /// The positions a via is drilled between when it does not go right through: a blind or
    /// buried via.
    pub fn blind(&self, v: &Via) -> Option<(u8, u8)> {
        let (a, b) = self.via(v)?;
        (a != 0 || b + 1 != self.count()).then_some((a as u8, b as u8))
    }

    /// A pad on every copper position, in the footprint's own layer order.
    pub fn pad(&self, pad: &Pad, place: Place) -> impl Iterator<Item = PadOn> + use<> {
        let (n, on) = (self.count(), self.targets(pad.layer, false));
        let (top, bottom, mirror) = ((pad.shape, pad.size), pad.bottom.unwrap_or((pad.shape, pad.size)), place.mirror());
        (0..n).map(move |p| {
            let (shape, size) = if p + 1 == n && n > 1 { bottom } else { top };
            PadOn { at: if mirror { n - 1 - p } else { p }, shape, size, here: on.contains(&p) }
        })
    }
}

/// The layers each via and pad has no shape on ([`Board::stripped`]), looked up by object.
pub struct Removed<'a>(HashMap<(Id, Option<&'a str>), &'a [Layer]>);

impl<'a> Removed<'a> {
    pub fn of(board: &'a Board) -> Removed<'a> {
        Removed(board.stripped.iter().map(|s| ((s.id, s.pad.as_deref()), &s.layers[..])).collect())
    }

    /// For a via, free or in a footprint, or a free pad.
    pub fn item(&self, id: Id) -> &'a [Layer] {
        self.0.get(&(id, None)).copied().unwrap_or_default()
    }

    /// For pad `name` of part `comp`, or free pad `id`.
    pub fn pad(&self, id: Id, comp: Option<Id>, name: &str) -> &'a [Layer] {
        comp.map_or_else(|| self.item(id), |c| self.0.get(&(c, Some(name))).copied().unwrap_or_default())
    }
}
