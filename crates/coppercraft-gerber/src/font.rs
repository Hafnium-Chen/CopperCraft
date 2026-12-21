//! A compact single-stroke font. Glyphs live on a 4 wide, 6 high grid (y up, baseline 0) and the
//! advance is 6 grid units. Round letters are drawn as smooth arcs so they stay clean at 1 mm. Each glyph is polylines separated by `|`, points as `x,y`.

use coppercraft_geom::{Coord, Point, pt};

const ADVANCE: f64 = 6.0;
const HEIGHT: f64 = 6.0;

fn glyph(c: char) -> &'static str {
    match c {
        '0' | 'O' => "2,6 1.23,5.77 0.59,5.12 0.15,4.15 0,3 0.15,1.85 0.59,0.88 1.23,0.23 2,0 2.77,0.23 3.41,0.88 3.85,1.85 4,3 3.85,4.15 3.41,5.12 2.77,5.77 2,6",
        '1' => "0.50,4.70 2,6 2,0",
        '2' => "0.07,4.74 0.41,5.33 0.98,5.76 1.71,5.98 2.48,5.95 3.18,5.67 3.70,5.19 3.97,4.58 3.95,3.92 3.64,3.32 0,0 4,0",
        '3' => "0.25,5.25 0.86,5.75 1.68,5.99 2.55,5.91 3.28,5.53 3.72,4.93 3.77,4.24 3.42,3.60 2.75,3.16 1.90,3 2.84,2.84 3.58,2.40 3.97,1.76 3.91,1.07 3.43,0.47 2.62,0.09 1.66,0.01 0.75,0.25 0.08,0.75",
        '5' => "3.70,6 0.40,6 0.20,3.30 1.01,3.81 1.95,4 2.89,3.77 3.61,3.16 3.97,2.31 3.90,1.40 3.41,0.61 2.60,0.11 1.64,0.01 0.74,0.33 0.08,1",
        '6' => "2,3.80 1.13,3.61 0.44,3.08 0.05,2.32 0.05,1.48 0.44,0.72 1.13,0.19 2,0 2.87,0.19 3.56,0.72 3.95,1.48 3.95,2.32 3.56,3.08 2.87,3.61 2,3.80|0,1.90 0.05,3.60 0.60,5.10 1.50,5.85 2.60,6 3.40,5.70",
        '8' => "2,3 2.85,3.20 3.47,3.75 3.70,4.50 3.47,5.25 2.85,5.80 2,6 1.15,5.80 0.53,5.25 0.30,4.50 0.53,3.75 1.15,3.20 2,3|2,3 1,2.80 0.27,2.25 0,1.50 0.27,0.75 1,0.20 2,0 3,0.20 3.73,0.75 4,1.50 3.73,2.25 3,2.80 2,3",
        '9' => "2,2.20 2.87,2.39 3.56,2.92 3.95,3.68 3.95,4.52 3.56,5.28 2.87,5.81 2,6 1.13,5.81 0.44,5.28 0.05,4.52 0.05,3.68 0.44,2.92 1.13,2.39 2,2.20|4,4.10 3.95,2.40 3.40,0.90 2.50,0.15 1.40,0 0.60,0.30",
        'A' => "0,0 2,6 4,0|0.70,2 3.30,2",
        'B' => "0,0 0,6 2.40,6 2.97,5.89 3.46,5.56 3.79,5.07 3.90,4.50 3.79,3.93 3.46,3.44 2.97,3.11 2.40,3 2.40,3 0,3|2.40,3 2.40,3 3.01,2.89 3.53,2.56 3.88,2.07 4,1.50 3.88,0.93 3.53,0.44 3.01,0.11 2.40,0 0,0",
        'C' => "3.49,5.01 2.85,5.72 2.07,6 1.28,5.80 0.61,5.16 0.16,4.17 0,3 0.16,1.83 0.61,0.84 1.28,0.20 2.07,0 2.85,0.28 3.49,0.99",
        'D' => "0,0 0,6 1.60,6 2.52,5.77 3.30,5.12 3.82,4.15 4,3 3.82,1.85 3.30,0.88 2.52,0.23 1.60,0 1.60,0 0,0",
        'G' => "3.49,5.01 2.85,5.71 2.09,6 1.31,5.82 0.64,5.20 0.18,4.24 0,3.09 0.13,1.92 0.55,0.93 1.20,0.25 1.97,0 2.74,0.22 3.40,0.86 3.84,1.84 4,3 4,2.60 2.20,2.60",
        'J' => "4,6 4,1.80 3.87,1.17 3.50,0.61 2.94,0.21 2.26,0.02 1.55,0.05 0.89,0.30 0.37,0.75 0.07,1.33",
        'P' => "0,0 0,6 2.50,6 3.07,5.88 3.56,5.53 3.89,5.01 4,4.40 3.89,3.79 3.56,3.27 3.07,2.92 2.50,2.80 2.50,2.80 0,2.80",
        'Q' => "2,6 1.23,5.77 0.59,5.12 0.15,4.15 0,3 0.15,1.85 0.59,0.88 1.23,0.23 2,0 2.77,0.23 3.41,0.88 3.85,1.85 4,3 3.85,4.15 3.41,5.12 2.77,5.77 2,6|2.40,1.80 4,0.20",
        'R' => "0,0 0,6 2.50,6 3.07,5.88 3.56,5.53 3.89,5.01 4,4.40 3.89,3.79 3.56,3.27 3.07,2.92 2.50,2.80 2.50,2.80 0,2.80|2,2.80 4,0",
        'S' => "3.64,5.36 2.86,5.85 1.87,6 0.91,5.76 0.23,5.19 0,4.45 0.29,3.72 1.02,3.19 2,3 2.98,2.81 3.71,2.28 4,1.55 3.77,0.81 3.09,0.24 2.13,0 1.14,0.15 0.36,0.64",
        'U' => "0,6 0,2 0.15,1.23 0.59,0.59 1.23,0.15 2,0 2.77,0.15 3.41,0.59 3.85,1.23 4,2 4,6",
        '4' => "3,0 3,6 0,2 4,2",
        '7' => "0,6 4,6 1,0",
        'E' => "4,6 0,6 0,0 4,0|0,3 3,3",
        'F' => "4,6 0,6 0,0|0,3 3,3",
        'H' => "0,0 0,6|4,0 4,6|0,3 4,3",
        'I' => "1,0 3,0|2,0 2,6|1,6 3,6",
        'K' => "0,0 0,6|4,6 0,3 4,0",
        'L' => "0,6 0,0 4,0",
        'M' => "0,0 0,6 2,3 4,6 4,0",
        'N' => "0,0 0,6 4,0 4,6",
        'T' => "0,6 4,6|2,6 2,0",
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
pub fn placed_text(t: &coppercraft_model::pcb::Text, pl: &coppercraft_geom::Placement) -> coppercraft_model::pcb::Text {
    let angle = if pl.mirror { pl.rotation - t.angle } else { pl.rotation + t.angle };
    coppercraft_model::pcb::Text { at: pl.apply(t.at), angle: angle.rem_euclid(360.0), mirror: t.mirror ^ pl.mirror, ..t.clone() }
}

/// Board text as the Gerber plots it, as stroke segments in board coordinates. `at` is where
/// the strokes start: the lower left corner, or the lower right for mirrored text (which runs
/// left, so it reads from the bottom). Text that would read upside down from the side it faces
/// turns 180 degrees about its own middle. The app view, screenshots and PDFs draw these same
/// segments, so they match the fab output. TrueType text gives the edges of its filled
/// outlines ([`board_outline`]), so boxes and hit tests built from these segments fit it too.
pub fn board_text(t: &coppercraft_model::pcb::Text) -> Vec<(Point, Point)> {
    if !t.font.is_stroke() {
        return board_outline(t)
            .iter()
            .flat_map(|p| std::iter::once(&p.outline).chain(&p.holes))
            .flat_map(|r| (0..r.len()).map(move |i| (r[i], r[(i + 1) % r.len()])))
            .collect();
    }
    let segs = strokes(&t.text, t.height, t.mirror);
    let flip = upright(t, segs.iter().flat_map(|(a, b)| [*a, *b]));
    let at = |p: Point| t.at + flip.map_or(p, |c2| c2 - p).rotated(t.angle);
    segs.into_iter().map(|(a, b)| (at(a), at(b))).collect()
}

/// A TrueType text's filled outlines in board coordinates, placed as [`board_text`] places
/// strokes (same anchor, mirror and upright turn). Stroke text has none.
pub fn board_outline(t: &coppercraft_model::pcb::Text) -> Vec<coppercraft_geom::Polygon> {
    let coppercraft_model::pcb::TextFont::TrueType { family, bold, italic } = &t.font else {
        return Vec::new();
    };
    let polys = crate::ttf::outlines(&t.text, family, *bold, *italic, t.height, t.mirror);
    let flip = upright(t, polys.iter().flat_map(|p| p.outline.iter().copied()));
    let at = |p: &Point| t.at + flip.map_or(*p, |c2| c2 - *p).rotated(t.angle);
    polys
        .iter()
        .map(|p| coppercraft_geom::Polygon { outline: p.outline.iter().map(at).collect(), holes: p.holes.iter().map(|h| h.iter().map(at).collect()).collect() })
        .collect()
}

/// When the text would read upside down from the side it faces: twice its middle (local
/// coordinates of `pts`), to turn it 180 degrees about.
fn upright(t: &coppercraft_model::pcb::Text, pts: impl Iterator<Item = Point>) -> Option<Point> {
    let dir = pt(if t.mirror { -1_000_000 } else { 1_000_000 }, 0).rotated(t.angle);
    let x = if t.mirror { -dir.x } else { dir.x };
    let a = (dir.y as f64).atan2(x as f64).to_degrees().rem_euclid(360.0).round();
    (a > 90.0 && a <= 270.0).then(|| {
        let r: coppercraft_geom::Rect = pts.collect();
        r.min + r.max
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bottom_text_is_mirrored_and_plots_the_same_placed_or_free() {
        use coppercraft_geom::Placement;
        use coppercraft_model::pcb::{Layer, Text};
        let t = Text { layer: Layer::BottomOverlay, at: pt(10_000_000, 0), text: "AB".into(), height: 1_000_000, stroke: 100_000, angle: 0.0, mirror: true, font: Default::default() };
        let r: coppercraft_geom::Rect = board_text(&t).iter().flat_map(|(a, b)| [*a, *b]).collect();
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
            let bx = |v: &[(Point, Point)]| v.iter().flat_map(|(a, b)| [*a, *b]).collect::<coppercraft_geom::Rect>();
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

    #[test]
    fn every_glyph_fits_its_cell() {
        // One glyph at 6 mm: 4 mm wide, 6 mm high (comma and quote may drop below the baseline).
        for c in "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ-+._/():=!*<>".chars() {
            let s = strokes(&c.to_string(), 6_000_000, false);
            assert!(!s.is_empty(), "{c} has no strokes");
            for (a, b) in s {
                for p in [a, b] {
                    assert!((0..=4_000_000).contains(&p.x) && (0..=6_000_000).contains(&p.y), "{c}: {p:?}");
                }
            }
        }
    }
}
