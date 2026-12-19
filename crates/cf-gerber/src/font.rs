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

#[cfg(test)]
mod tests {
    use super::*;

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
