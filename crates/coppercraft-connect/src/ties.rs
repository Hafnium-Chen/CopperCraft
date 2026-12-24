//! Which contact on a sheet ties two names together.

use coppercraft_model::geom::Point;
use std::collections::{HashMap, HashSet, VecDeque};

/// Two nodes of the netlist that touch at a point of a sheet.
#[derive(Clone, Copy)]
pub(super) struct Touch {
    pub sheet: usize,
    pub at: Point,
    pub a: usize,
    pub b: usize,
}

/// Every contact of the design, by node.
pub(super) struct Ties<'a> {
    of: HashMap<usize, Vec<Touch>>,
    wires: &'a HashSet<usize>,
}

impl<'a> Ties<'a> {
    pub fn new(touches: &[Touch], wires: &'a HashSet<usize>) -> Ties<'a> {
        let mut of: HashMap<usize, Vec<Touch>> = HashMap::new();
        for t in touches {
            of.entry(t.a).or_default().push(*t);
            of.entry(t.b).or_default().push(*t);
        }
        Ties { of, wires }
    }

    /// The contact to look at on the shortest drawn way from a node of `from` to one of `to`: the
    /// last where two wires meet, or else the last on a wire, or else the last; and whether a wire is
    /// part of it. `None` when the two only meet by name.
    pub fn between(&self, from: &[usize], to: &[usize]) -> Option<(Touch, bool)> {
        let mut came: HashMap<usize, Option<Touch>> = from.iter().map(|&n| (n, None)).collect();
        let mut queue: VecDeque<usize> = from.iter().copied().collect();
        let mut end = None;
        while let Some(n) = queue.pop_front() {
            if to.contains(&n) {
                end = Some(n);
                break;
            }
            for t in self.of.get(&n).into_iter().flatten() {
                let next = if t.a == n { t.b } else { t.a };
                came.entry(next).or_insert_with(|| {
                    queue.push_back(next);
                    Some(*t)
                });
            }
        }
        let mut n = end?;
        let mut way = vec![];
        while let Some(Some(t)) = came.get(&n) {
            way.push(*t);
            n = if t.a == n { t.b } else { t.a };
        }
        let wires = |t: &Touch| [t.a, t.b].iter().filter(|x| self.wires.contains(x)).count();
        (0..=2).rev().find_map(|n| way.iter().find(|t| wires(t) == n).map(|t| (*t, n > 0)))
    }
}
