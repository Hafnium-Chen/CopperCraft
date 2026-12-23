//! A board's copper layers by position, top to bottom, and the names rule scopes know them by.

use crate::pcb::{Board, Layer, StackKind};

/// The copper layers, top to bottom, never none: a board with no stack has two.
pub fn layers(board: &Board) -> Vec<Layer> {
    let layers: Vec<Layer> = board.stack.layers.iter().filter(|l| matches!(l.kind, StackKind::Signal | StackKind::Plane)).filter_map(|l| l.layer).collect();
    if layers.is_empty() { vec![Layer::Copper(0), Layer::Copper(1)] } else { layers }
}

/// The position of `l`: where the stack lists it, else by its number (a stack that lists an
/// internal plane as `Plane` still has copper layer `i` in position `i`).
pub fn position(layers: &[Layer], l: Layer) -> Option<usize> {
    layers.iter().position(|x| *x == l).or(match l {
        Layer::Copper(i) if (i as usize) < layers.len() => Some(i as usize),
        _ => None,
    })
}

/// The name rule scopes know layer `l` by (`OnLayer('Top Layer')`), for an object on a
/// bottom-side part when `mirror`: none when `l` is not copper.
pub fn name(layers: &[Layer], l: Layer, mirror: bool) -> Option<String> {
    match l {
        Layer::MultiLayer => Some("MultiLayer".into()),
        Layer::Copper(_) => {
            let (p, last) = (position(layers, l)?, layers.len() - 1);
            Some(match if mirror { last - p } else { p } {
                0 => "Top Layer".into(),
                p if p == last => "Bottom Layer".into(),
                p => format!("Mid-Layer {p}"),
            })
        }
        Layer::Plane(i) => Some(format!("Internal Plane {i}")),
        _ => None,
    }
}
