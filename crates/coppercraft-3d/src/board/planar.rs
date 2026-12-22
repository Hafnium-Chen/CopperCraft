//! Divide large, flat display layers into regions before clipping and tessellating.
//! Only the planar mask and legend are split, so tile edges never become side walls.

use coppercraft_geom::{Point, Rect};
use i_overlay::core::{fill_rule::FillRule, overlay::{Overlay, ShapeType}, overlay_rule::OverlayRule};

use crate::geo::{self, Contour, Ip, Shapes};

const GRID: i64 = 8;

fn bounds(contour: &Contour) -> Rect {
    contour.iter().map(|p| Point { x: p.x, y: p.y }).collect()
}

fn ring_bounds(shapes: &Shapes) -> Vec<Vec<Rect>> {
    shapes.iter().map(|shape| shape.iter().map(bounds).collect()).collect()
}

fn local_shapes(shapes: &Shapes, indexed: &[Vec<Rect>], area: &Rect) -> Shapes {
    shapes.iter().zip(indexed).filter_map(|(shape, rings)| {
        rings.first().filter(|outer| outer.intersects(area))?;
        Some(shape.iter().zip(rings).filter(|(_, ring)| ring.intersects(area)).map(|(c, _)| c.clone()).collect())
    }).collect()
}

fn clip_legend(contours: &[(&Contour, Rect)], area: &Rect, mask: &Shapes) -> Shapes {
    if mask.is_empty() {
        return vec![];
    }
    let local: Vec<_> = contours.iter().filter(|(_, ring)| ring.intersects(area)).map(|(c, _)| *c).collect();
    if local.is_empty() {
        return vec![];
    }
    let mut overlay = Overlay::<i64>::new(local.iter().map(|c| c.len()).sum::<usize>()
        + mask.iter().flatten().map(Vec::len).sum::<usize>());
    for contour in local {
        overlay.add_contour(contour, ShapeType::Subject);
    }
    for contour in mask.iter().flatten() {
        overlay.add_contour(contour, ShapeType::Clip);
    }
    overlay.overlay(OverlayRule::Intersect, FillRule::NonZero)
}

/// The legend and the mask surface in matching regions. Clip the legend against
/// the finished mask surface, which already excludes drills, cutouts and openings.
pub(super) fn surfaces(board: &Shapes, openings: &Shapes, legend: &[Contour]) -> (Shapes, Shapes) {
    let extent: Rect = board.iter().flatten().flatten().map(|p| Point { x: p.x, y: p.y }).collect();
    if extent.is_empty() {
        return (vec![], vec![]);
    }
    let board_bounds = ring_bounds(board);
    let opening_bounds = ring_bounds(openings);
    let legend_bounds: Vec<_> = legend.iter().map(|ring| (ring, bounds(ring))).collect();
    let x = |col: i64| (extent.min.x as i128
        + (extent.max.x as i128 - extent.min.x as i128) * col as i128 / GRID as i128) as i64;
    let y = |row: i64| (extent.min.y as i128
        + (extent.max.y as i128 - extent.min.y as i128) * row as i128 / GRID as i128) as i64;
    let build_rows = |rows: std::ops::Range<i64>| {
        let mut legend = Vec::new();
        let mut surface = Vec::new();
        for row in rows {
            for col in 0..GRID {
                let area = Rect { min: Point { x: x(col), y: y(row) }, max: Point { x: x(col + 1), y: y(row + 1) } };
                if area.min.x == area.max.x || area.min.y == area.max.y {
                    continue;
                }
                let tile = vec![vec![vec![geo::ip(area.min), Ip::new(area.max.x, area.min.y),
                    geo::ip(area.max), Ip::new(area.min.x, area.max.y)]]];
                let laminate = geo::and(&local_shapes(board, &board_bounds, &area), &tile);
                if laminate.is_empty() {
                    continue;
                }
                let mask = geo::minus(&laminate, &local_shapes(openings, &opening_bounds, &area));
                legend.extend(clip_legend(&legend_bounds, &area, &mask));
                surface.extend(mask);
            }
        }
        (legend, surface)
    };
    if std::thread::available_parallelism().map_or(1, |n| n.get()) < 8 {
        return build_rows(0..GRID);
    }
    std::thread::scope(|scope| {
        let first = scope.spawn(|| build_rows(0..GRID / 2));
        let (other_legend, other_surface) = build_rows(GRID / 2..GRID);
        let (mut legend, mut surface) = first.join().unwrap();
        legend.extend(other_legend);
        surface.extend(other_surface);
        (legend, surface)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use coppercraft_geom::pt;

    fn rectangle(x0: i64, y0: i64, x1: i64, y1: i64) -> Contour {
        [pt(x0, y0), pt(x1, y0), pt(x1, y1), pt(x0, y1)].into_iter().map(geo::ip).collect()
    }

    #[test]
    fn tile_edges_preserve_legend_and_mask_across_holes_and_openings() {
        let mut drilled = rectangle(28, 28, 61, 62);
        drilled.reverse();
        let board = vec![vec![rectangle(-80, -80, 80, 80), drilled]];
        let openings = vec![vec![rectangle(-31, -29, 17, 24)]];
        let mut legend_hole = rectangle(-65, -50, -55, -28);
        legend_hole.reverse();
        let legend = vec![rectangle(-91, -51, 91, 51), legend_hole, rectangle(-69, 47, 78, 56)];

        let expected_mask = geo::minus(&board, &openings);
        let expected_legend = geo::and(&geo::union(&legend), &expected_mask);
        let (legend, mask) = surfaces(&board, &openings, &legend);
        for (tiles, expected) in [(legend, expected_legend), (mask, expected_mask)] {
            let joined = geo::union(&tiles.into_iter().flatten().collect::<Vec<_>>());
            assert!(geo::op(&joined, &expected, OverlayRule::Xor).is_empty());
        }
    }
}
