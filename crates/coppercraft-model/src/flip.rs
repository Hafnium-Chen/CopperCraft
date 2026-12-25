//! Which layer a footprint's layer becomes when its part is on the other side of the board.

use crate::pcb::{Board, Layer};

/// The highest mechanical layer.
const MECHANICAL: usize = 32;

/// A board seen from its other side: its copper layers counted from there, and its component layer
/// pairs. A number of copper layers converts to one with the usual pair, the courtyards.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Flip {
    copper: usize,
    mechanical: [u8; MECHANICAL + 1],
}

impl Flip {
    /// With the mechanical layers that `pairs` say, or the courtyards when there are none. A layer
    /// in two pairs is in the first one.
    pub fn new(copper: usize, pairs: &[(u8, u8)]) -> Flip {
        let mut mechanical = std::array::from_fn(|n| n as u8);
        for &(a, b) in if pairs.is_empty() { &[(15, 16)] } else { pairs } {
            let (i, j) = (usize::from(a), usize::from(b));
            if i.max(j) <= MECHANICAL && mechanical[i] == a && mechanical[j] == b {
                (mechanical[i], mechanical[j]) = (b, a);
            }
        }
        Flip { copper, mechanical }
    }

    /// The layer paired with mechanical layer `l`. Any other layer is returned as is.
    pub fn paired(&self, l: Layer) -> Layer {
        match l {
            Layer::Mechanical(n) => Layer::Mechanical(self.mechanical.get(usize::from(n)).copied().unwrap_or(n)),
            l => l,
        }
    }

    pub(crate) fn copper(&self) -> usize {
        self.copper
    }
}

impl From<usize> for Flip {
    fn from(copper: usize) -> Flip {
        Flip::new(copper, &[])
    }
}

impl Board {
    /// This board seen from its other side: what flips a part placed on it.
    pub fn flip(&self) -> Flip {
        Flip::new(self.stack.copper_count(), &self.layer_pairs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Layer::Mechanical as M;

    #[test]
    fn mechanical_layers_flip_by_the_pairs_of_the_board() {
        let to = |b: &Board, n: u8| M(n).other_side(b.flip());
        let mut b = Board::default();
        // The courtyards, on a board that says nothing.
        assert_eq!([15, 16, 2, 13].map(|n| to(&b, n)), [M(16), M(15), M(2), M(13)]);
        // Only what the board says, the first of two that name one layer, and nothing out of range.
        b.layer_pairs = vec![(2, 3), (31, 32), (3, 4), (40, 5), (6, 6)];
        assert_eq!([2, 3, 31, 32, 4, 5, 6, 15, 40].map(|n| to(&b, n)), [M(3), M(2), M(32), M(31), M(4), M(5), M(6), M(15), M(40)]);
        // The other layers do not depend on them.
        assert_eq!(Layer::TopOverlay.other_side(b.flip()), Layer::BottomOverlay);
        assert_eq!(Layer::Copper(1).other_side(Flip::new(4, &b.layer_pairs)), Layer::Copper(2));
    }
}
