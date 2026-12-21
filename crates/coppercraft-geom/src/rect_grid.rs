use crate::{Coord, Point, Rect};
use std::collections::HashMap;

/// A uniform grid for finding candidate rectangles. A caller decides what counts as a hit.
/// Oversize rectangles are kept separately so a large item cannot create millions of buckets.
pub struct RectGrid {
    cell_size: Coord,
    entries: Vec<(usize, Rect)>,
    cells: HashMap<(Coord, Coord), Vec<usize>>,
    wide: Vec<usize>,
}

impl RectGrid {
    const MAX_CELLS: i128 = 64;

    pub fn new(cell_size: Coord) -> Self {
        assert!(cell_size > 0, "a rectangle grid needs a positive cell size");
        Self { cell_size, entries: Vec::new(), cells: HashMap::new(), wide: Vec::new() }
    }

    pub fn from_entries(cell_size: Coord, mut entries: Vec<(usize, Rect)>) -> Self {
        let mut grid = Self::new(cell_size);
        entries.retain(|&(_, bounds)| !bounds.is_empty());
        for (index, &(_, bounds)) in entries.iter().enumerate() {
            grid.index(index, bounds);
        }
        grid.entries = entries;
        grid
    }

    fn cell(&self, point: Point) -> (Coord, Coord) {
        (point.x.div_euclid(self.cell_size), point.y.div_euclid(self.cell_size))
    }

    fn too_many_cells(lo: (Coord, Coord), hi: (Coord, Coord)) -> bool {
        let columns = i128::from(hi.0) - i128::from(lo.0) + 1;
        let rows = i128::from(hi.1) - i128::from(lo.1) + 1;
        columns.saturating_mul(rows) > Self::MAX_CELLS
    }

    pub fn insert(&mut self, id: usize, bounds: Rect) {
        if bounds.is_empty() {
            return;
        }
        let index = self.entries.len();
        self.entries.push((id, bounds));
        self.index(index, bounds);
    }

    fn index(&mut self, index: usize, bounds: Rect) {
        let (lo, hi) = (self.cell(bounds.min), self.cell(bounds.max));
        if Self::too_many_cells(lo, hi) {
            self.wide.push(index);
            return;
        }
        for x in lo.0..=hi.0 {
            for y in lo.1..=hi.1 {
                self.cells.entry((x, y)).or_default().push(index);
            }
        }
    }

    /// Stop at the first matching candidate whose bounds touch or overlap the query. A rectangle
    /// spanning several query cells can be visited more than once.
    pub fn any_candidate(&self, query: Rect, mut hit: impl FnMut(usize, Rect) -> bool) -> bool {
        if query.is_empty() {
            return false;
        }
        let (lo, hi) = (self.cell(query.min), self.cell(query.max));
        let mut matches = |id, bounds: Rect| bounds.intersects(&query) && hit(id, bounds);
        if Self::too_many_cells(lo, hi) {
            return self.entries.iter().any(|&(id, bounds)| matches(id, bounds));
        }
        let mut matches_index = |index: &usize| {
            let (id, bounds) = self.entries[*index];
            matches(id, bounds)
        };
        self.wide.iter().any(&mut matches_index) || (lo.0..=hi.0).any(|x| {
            (lo.1..=hi.1).any(|y| self.cells.get(&(x, y)).is_some_and(|indices| indices.iter().any(&mut matches_index)))
        })
    }

    /// IDs of rectangles containing the point, visiting each inserted rectangle once.
    pub fn candidates_at(&self, point: Point) -> impl Iterator<Item = usize> + '_ {
        let cell = self.cell(point);
        self.wide.iter().chain(self.cells.get(&cell).into_iter().flatten()).filter_map(move |&index| {
            let (id, bounds) = self.entries[index];
            bounds.contains(point).then_some(id)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pt;

    #[test]
    fn wide_queries_and_rectangles_skip_distant_bounds_and_keep_edge_contacts() {
        let mut grid = RectGrid::new(1);
        let edge = pt(10, 10);
        grid.insert(1, Rect::new(pt(-1000, -1000), pt(-100, -100)));
        grid.insert(2, Rect::new(Point::ZERO, edge));
        grid.insert(3, Rect::new(edge, edge));

        for query in [Rect::new(edge, edge), Rect::new(edge, pt(100, 100))] {
            let mut visited = Vec::new();
            assert!(!grid.any_candidate(query, |id, _| {
                visited.push(id);
                false
            }));
            assert_eq!(visited, [2, 3]);
        }
        assert_eq!(grid.candidates_at(edge).collect::<Vec<_>>(), [2, 3]);
    }
}
