//! A compact single-stroke font. Glyphs live on a 4 wide, 6 high grid (y up, baseline 0) and the
//! advance is 6 grid units. Each glyph is polylines separated by `|`, points as `x,y`.

use cf_geom::{Coord, Point, pt};

const ADVANCE: f64 = 6.0;
const HEIGHT: f64 = 6.0;

fn glyph(c: char) -> &'static str {
    match c {
        '0' | 'O' => "0,1 0,5 1,6 3,6 4,5 4,1 3,0 1,0 0,1",
        '1' => "1,5 2,6 2,0|1,0 3,0",
        '2' => "0,5 1,6 3,6 4,5 4,4 0,0 4,0",
        '3' => "0,5 1,6 3,6 4,5 4,4 3,3 1,3|3,3 4,2 4,1 3,0 1,0 0,1",
        '4' => "3,0 3,6 0,2 4,2",
        '5' => "4,6 0,6 0,3 3,3 4,2 4,1 3,0 1,0 0,1",
        '6' => "4,5 3,6 1,6 0,5 0,1 1,0 3,0 4,1 4,2 3,3 0,3",
        '7' => "0,6 4,6 1,0",
        '8' => "1,3 0,4 0,5 1,6 3,6 4,5 4,4 3,3 1,3 0,2 0,1 1,0 3,0 4,1 4,2 3,3",
        '9' => "0,1 1,0 3,0 4,1 4,5 3,6 1,6 0,5 0,4 1,3 4,3",
        'A' => "0,0 0,4 2,6 4,4 4,0|0,3 4,3",
        'B' => "0,0 0,6 3,6 4,5 4,4 3,3 0,3|3,3 4,2 4,1 3,0 0,0",
        'C' => "4,5 3,6 1,6 0,5 0,1 1,0 3,0 4,1",
        'D' => "0,0 0,6 2,6 4,4 4,2 2,0 0,0",
        'E' => "4,6 0,6 0,0 4,0|0,3 3,3",
        'F' => "4,6 0,6 0,0|0,3 3,3",
        'G' => "4,5 3,6 1,6 0,5 0,1 1,0 3,0 4,1 4,3 2,3",
        'H' => "0,0 0,6|4,0 4,6|0,3 4,3",
        'I' => "1,0 3,0|2,0 2,6|1,6 3,6",
        'J' => "0,1 1,0 3,0 4,1 4,6",
        'K' => "0,0 0,6|4,6 0,3 4,0",
        'L' => "0,6 0,0 4,0",
        'M' => "0,0 0,6 2,3 4,6 4,0",
        'N' => "0,0 0,6 4,0 4,6",
        'P' => "0,0 0,6 3,6 4,5 4,4 3,3 0,3",
        'Q' => "1,0 0,1 0,5 1,6 3,6 4,5 4,1 3,0 1,0|2,2 4,0",
        'R' => "0,0 0,6 3,6 4,5 4,4 3,3 0,3|2,3 4,0",
        'S' => "4,5 3,6 1,6 0,5 0,4 1,3 3,3 4,2 4,1 3,0 1,0 0,1",
        'T' => "0,6 4,6|2,6 2,0",
        'U' => "0,6 0,1 1,0 3,0 4,1 4,6",
        'V' => "0,6 2,0 4,6",
        'W' => "0,6 1,0 2,3 3,0 4,6",
        'X' => "0,0 4,6|0,6 4,0",
        'Y' => "0,6 2,3 4,6|2,3 2,0",
        'Z' => "0,6 4,6 0,0 4,0",
        '-' => "1,3 3,3",
        '+' => "1,3 3,3|2,2 2,4",
        '.' => "2,0 2,0",
        '_' => "0,0 4,0",
        '/' => "0,0 4,6",
        '(' => "3,6 2,5 2,1 3,0",
        ')' => "1,6 2,5 2,1 1,0",
        ':' => "2,1 2,1|2,4 2,4",
        ',' => "2,0 1,-1",
        '=' => "0,2 4,2|0,4 4,4",
        '!' => "2,6 2,2|2,0 2,0",
        '*' => "0,4 4,2|0,2 4,4|2,5 2,1",
        '<' => "4,5 0,3 4,1",
        '>' => "0,5 4,3 0,1",
        ' ' => "",
        _ => "0,5 1,6 3,6 4,5 4,4 2,3 2,2|2,0 2,0",
    }
}

/// Line segments for `text`, anchored bottom left at the origin, before rotation. Lowercase
/// letters use the capitals. With `mirror` the text runs to the left and its glyphs flip.
pub fn strokes(text: &str, height: Coord, mirror: bool) -> Vec<(Point, Point)> {
    let s = height as f64 / HEIGHT;
    let mut out = Vec::new();
    for (i, c) in text.chars().enumerate() {
        let ox = i as f64 * ADVANCE;
        for line in glyph(c.to_ascii_uppercase()).split('|').filter(|l| !l.is_empty()) {
            let pts: Vec<Point> = line
                .split(' ')
                .filter_map(|p| {
                    let (x, y) = p.split_once(',')?;
                    let x = (x.parse::<f64>().ok()? + ox) * s;
                    let y = y.parse::<f64>().ok()? * s;
                    Some(pt(if mirror { -x } else { x }.round() as Coord, y.round() as Coord))
                })
                .collect();
            if pts.len() == 1 {
                out.push((pts[0], pts[0]));
            }
            out.extend(pts.windows(2).map(|w| (w[0], w[1])));
        }
    }
    out
}

/// A footprint's text as it lands on the board under `pl`: a part on the bottom side mirrors its
/// text and turns it the other way. Plot the result with [`board_text`]. The layer is left as it
/// is (the caller flips it to the other side).
pub fn placed_text(t: &cf_model::pcb::Text, pl: &cf_geom::Placement) -> cf_model::pcb::Text {
    let angle = if pl.mirror { pl.rotation - t.angle } else { pl.rotation + t.angle };
    cf_model::pcb::Text { at: pl.apply(t.at), angle: angle.rem_euclid(360.0), mirror: t.mirror ^ pl.mirror, ..t.clone() }
}

/// Board text as the Gerber plots it, as stroke segments in board coordinates. `at` is where
/// the strokes start: the lower left corner, or the lower right for mirrored text (which runs
/// left, so it reads from the bottom). Text that would read upside down from the side it faces
/// turns 180 degrees about its own middle. The app view, screenshots and PDFs draw these same
/// segments, so they match the fab output.
pub fn board_text(t: &cf_model::pcb::Text) -> Vec<(Point, Point)> {
    let mut segs = strokes(&t.text, t.height, t.mirror);
    let dir = pt(if t.mirror { -1_000_000 } else { 1_000_000 }, 0).rotated(t.angle);
    let x = if t.mirror { -dir.x } else { dir.x };
    let a = (dir.y as f64).atan2(x as f64).to_degrees().rem_euclid(360.0).round();
    if a > 90.0 && a <= 270.0 {
        let r: cf_geom::Rect = segs.iter().flat_map(|(a, b)| [*a, *b]).collect();
        let c2 = r.min + r.max;
        segs = segs.into_iter().map(|(a, b)| (c2 - a, c2 - b)).collect();
    }
    segs.into_iter().map(|(a, b)| (t.at + a.rotated(t.angle), t.at + b.rotated(t.angle))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bottom_text_is_mirrored_and_plots_the_same_placed_or_free() {
        use cf_geom::Placement;
        use cf_model::pcb::{Layer, Text};
        let t = Text { layer: Layer::BottomOverlay, at: pt(10_000_000, 0), text: "AB".into(), height: 1_000_000, stroke: 100_000, angle: 0.0, mirror: true };
        let r: cf_geom::Rect = board_text(&t).iter().flat_map(|(a, b)| [*a, *b]).collect();
        // Mirrored text runs left from `at`, and its first glyph (A) is at the right.
        assert!(r.max.x <= 10_000_000 && r.min.x < 9_000_000, "{r:?}");
        // A footprint's top text on a bottom-side part comes out mirrored, at every angle,
        // in the same place as the same text placed free.
        for (rot, a) in [(0.0, 0.0), (90.0, 0.0), (30.0, 45.0), (180.0, 270.0)] {
            let pl = Placement { at: pt(5_000_000, 5_000_000), rotation: rot, mirror: true };
            let local = Text { layer: Layer::TopOverlay, at: pt(1_000_000, 0), angle: a, mirror: false, ..t.clone() };
            let free = placed_text(&local, &pl);
            assert!(free.mirror);
            let want: Vec<_> = strokes(&local.text, local.height, false).into_iter().map(|(p, q)| (pl.apply(local.at + p.rotated(a)), pl.apply(local.at + q.rotated(a)))).collect();
            let got = board_text(&free);
            let near = |p: Point, q: Point| (p.x - q.x).abs() <= 2 && (p.y - q.y).abs() <= 2;
            // Equal up to the 180 degree turn that keeps text upright: compare the box.
            let bx = |v: &[(Point, Point)]| v.iter().flat_map(|(a, b)| [*a, *b]).collect::<cf_geom::Rect>();
            let (w, g) = (bx(&want), bx(&got));
            assert!(near(w.min, g.min) && near(w.max, g.max), "rot {rot} angle {a}: {w:?} vs {g:?}");
        }
    }

    #[test]
    fn scales_to_height_and_advances() {
        let s = strokes("11", 6_000_000, false);
        assert!(s.iter().all(|(a, b)| a.y >= 0 && b.y <= 6_000_000));
        assert!(s.iter().any(|(a, _)| a.x >= 6_000_000));
        let m = strokes("A", 6_000_000, true);
        assert!(m.iter().all(|(a, _)| a.x <= 0));
        assert_eq!(strokes("a", 6_000_000, false), strokes("A", 6_000_000, false));
    }
}
