//! Pictures on a sheet, which KiCad keeps in its file as text.

use super::schematic::Sx;
use crate::import::{child_text, p2};
use crate::sexpr::Node;
use coppercraft_model::geom::{mm, pt};
use coppercraft_model::sch::{Image, Kind};

/// The dots per inch of a picture that does not say.
const USUAL_PPI: f64 = 300.0;

/// The bytes that `text` (base64) stands for; None when it is something else.
fn bytes(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut held, mut bits) = (0u32, 0);
    for c in text.bytes().filter(|c| !c.is_ascii_whitespace() && *c != b'=') {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        held = held << 6 | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((held >> bits) as u8);
            held &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// The width and height of a PNG in millimetres.
fn size(png: &[u8]) -> Option<(f64, f64)> {
    let number = |at: usize| Some(f64::from(u32::from_be_bytes(png.get(at..at + 4)?.try_into().ok()?)));
    if !png.starts_with(b"\x89PNG\r\n\x1a\n") {
        return None;
    }
    let (w, h) = (number(16)?, number(20)?);
    let mut at = 8;
    let mut per_metre = None;
    while let Some(len) = number(at) {
        let kind = png.get(at + 4..at + 8)?;
        if kind == b"pHYs" && png.get(at + 16) == Some(&1) {
            per_metre = number(at + 8).filter(|v| *v > 0.0);
        }
        if kind == b"IDAT" {
            break;
        }
        at += len as usize + 12;
    }
    let ppi = per_metre.map_or(USUAL_PPI, |v| (v * 0.0254).round().max(1.0));
    Some((w * 25.4 / ppi, h * 25.4 / ppi))
}

impl Sx<'_> {
    pub fn picture(&mut self, n: &Node) {
        let data: String = match n.find("data") {
            Some(Node::List(v)) => v.iter().skip(1).filter_map(Node::text).collect(),
            _ => String::new(),
        };
        let Some((png, (w, h))) = bytes(&data).and_then(|b| size(&b).map(|s| (b, s))) else {
            return self.notes.note("a picture that is not a PNG is left out", "");
        };
        let scale = child_text(n, "scale").and_then(|s| s.parse::<f64>().ok()).unwrap_or(1.0);
        let (at, half) = (self.point(p2(n, "at")), pt(mm(w * scale / 2.0), mm(h * scale / 2.0)));
        let hash = self.project.add_image(png);
        self.push(n, Kind::Image(Image { a: at - half, b: at + half, hash, keep_aspect: false, border: false }), Default::default());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_becomes_the_bytes_of_a_picture() {
        assert_eq!(bytes("TWFu\nTWE=").unwrap(), b"ManMa");
        assert!(bytes("not base64!").is_none());
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\x01\x2c\0\0\x02\x58\x08\x02\0\0\0crc!".to_vec();
        assert_eq!(size(&png), Some((25.4, 50.8)));
        png.extend(b"\0\0\0\x09pHYs\0\0\x17\x12\0\0\x17\x12\x01crc!");
        assert_eq!(size(&png).map(|s| s.0.round()), Some(51.0), "150 dots per inch");
        assert!(size(b"\xff\xd8\xff").is_none());
    }
}
