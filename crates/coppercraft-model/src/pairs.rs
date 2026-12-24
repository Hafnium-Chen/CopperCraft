//! A board's differential pairs: the ones it defines and the nets named like one.

use crate::pcb::{Board, NetId};
use serde::Serialize;

/// A differential pair by its two nets.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Pair {
    pub name: String,
    pub pos: NetId,
    pub neg: NetId,
}

const SUFFIXES: [(&str, &str); 3] = [("+", "-"), ("_P", "_N"), ("P", "N")];

/// The pairs defined in the Differential Pairs Editor (`board.pairs`).
pub fn defined_pairs(board: &Board) -> Vec<Pair> {
    board.pairs.iter().filter_map(|d| Some(Pair { name: d.name.clone(), pos: board.net(&d.positive)?, neg: board.net(&d.negative)? })).collect()
}

/// The pairs rule scopes mean (`InAnyDifferentialPair`): the defined ones, as in Altium, or on a
/// board that defines none the nets named like one. A supply sensed at `VIN+` and `VIN-` is no pair.
pub fn scoped_pairs(board: &Board) -> Vec<Pair> {
    if board.pairs.is_empty() { diff_pairs(board) } else { defined_pairs(board) }
}

/// The [`defined_pairs`], then every other pair of
/// nets named like a differential pair: `D+`/`D-`, `USB_P`/`USB_N`, `DP`/`DN`.
pub fn diff_pairs(board: &Board) -> Vec<Pair> {
    let mut out = defined_pairs(board);
    for (i, n) in board.nets.iter().enumerate() {
        if out.iter().any(|q| q.pos.0 as usize == i || q.neg.0 as usize == i) {
            continue;
        }
        for (p, m) in SUFFIXES {
            let Some(stem) = n.name.strip_suffix(p).filter(|s| !s.is_empty()) else { continue };
            if let Some(neg) = board.net(&format!("{stem}{m}")) {
                let name = stem.trim_end_matches('_');
                out.push(Pair { name: if name.is_empty() { stem } else { name }.to_string(), pos: NetId(i as u32), neg });
                break;
            }
        }
    }
    out
}
