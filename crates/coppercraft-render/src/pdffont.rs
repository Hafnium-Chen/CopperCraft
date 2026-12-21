//! The fonts a PDF embeds: a bundled face cut down to the characters the document uses, as a
//! composite (Type0, Identity-H) TrueType font. Text is written as glyph ids, with a ToUnicode
//! map, so any character the face has can be shown, and copied or searched as the text it is.

use std::collections::{BTreeMap, BTreeSet};

const REQUIRED: [&[u8; 4]; 10] = [b"cmap", b"head", b"hhea", b"hmtx", b"maxp", b"name", b"OS/2", b"post", b"glyf", b"loca"];
/// The whole-file OpenType checksum after setting `head.checkSumAdjustment`.
const SFNT_CHECKSUM: u32 = 0xB1B0AFBA;

fn u16_at(b: &[u8], at: usize) -> usize {
    usize::from(u16::from_be_bytes([b[at], b[at + 1]]))
}

fn u32_at(b: &[u8], at: usize) -> usize {
    u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]) as usize
}

fn checksum(b: &[u8]) -> u32 {
    b.chunks(4).fold(0u32, |s, c| {
        let mut w = [0u8; 4];
        w[..c.len()].copy_from_slice(c);
        s.wrapping_add(u32::from_be_bytes(w))
    })
}

/// A subset font file, with the width (1/1000 em) and the character of each glyph kept (glyph
/// ids are the original face's, so text is written with the ids `glyph` gives).
pub struct Embedded {
    pub file: Vec<u8>,
    pub widths: Vec<(u16, u32)>,
    /// The character each kept glyph stands for (the lowest, when several share a glyph).
    pub unicode: Vec<(u16, char)>,
    /// FontBBox, Ascent, Descent in 1/1000 em.
    pub bbox: [i32; 4],
    pub ascent: i32,
    pub descent: i32,
}

/// Glyph ids to keep: the characters' own, glyph 0, and the parts of any composite glyph.
fn closure(glyf: &[u8], loca: &[usize], mut ids: Vec<usize>) -> Vec<usize> {
    let mut i = 0;
    while i < ids.len() {
        let g = ids[i];
        i += 1;
        let (a, b) = (loca[g], loca[g + 1]);
        if b <= a + 10 || (i16::from_be_bytes([glyf[a], glyf[a + 1]])) >= 0 {
            continue;
        }
        let mut at = a + 10;
        loop {
            let flags = u16_at(glyf, at);
            let part = u16_at(glyf, at + 2);
            if !ids.contains(&part) {
                ids.push(part);
            }
            at += 4 + if flags & 1 != 0 { 4 } else { 2 };
            at += if flags & 0x8 != 0 { 2 } else if flags & 0x40 != 0 { 4 } else if flags & 0x80 != 0 { 8 } else { 0 };
            if flags & 0x20 == 0 {
                break;
            }
        }
    }
    ids.sort_unstable();
    ids.dedup();
    ids
}

/// The glyph of `c` in `font`, if it has one.
pub fn glyph(face: &ttf_parser::Face, c: char) -> Option<u16> {
    face.glyph_index(c).map(|g| g.0)
}

/// The width of `s` in 1/1000 em, a missing character taking the width of the face's glyph 0.
pub fn advance(font: &[u8], s: &str) -> f32 {
    let Ok(face) = ttf_parser::Face::parse(font, 0) else { return 0.0 };
    let upm = f32::from(face.units_per_em());
    let sum: f32 = s.chars().filter(|c| *c != '\n' && *c != '\r').map(|c| f32::from(face.glyph_hor_advance(face.glyph_index(c).unwrap_or_default()).unwrap_or(0))).sum();
    sum * 1000.0 / upm
}

/// Cut `font` down to `chars`. None when the file is not a TrueType font.
pub fn subset(font: &[u8], chars: &BTreeSet<char>) -> Option<Embedded> {
    let face = ttf_parser::Face::parse(font, 0).ok()?;
    let n_tables = u16_at(font, 4);
    let mut tables: BTreeMap<[u8; 4], &[u8]> = BTreeMap::new();
    for i in 0..n_tables {
        let r = 12 + 16 * i;
        let tag = [font[r], font[r + 1], font[r + 2], font[r + 3]];
        let (off, len) = (u32_at(font, r + 8), u32_at(font, r + 12));
        tables.insert(tag, font.get(off..off + len)?);
    }
    if !REQUIRED.iter().all(|&tag| tables.contains_key(tag)) {
        return None;
    }
    let head = *tables.get(b"head")?;
    let (glyf, loca_raw) = (*tables.get(b"glyf")?, *tables.get(b"loca")?);
    let long = u16_at(head, 50) == 1;
    let count = face.number_of_glyphs() as usize;
    let loca: Vec<usize> = (0..=count).map(|i| if long { u32_at(loca_raw, 4 * i) } else { 2 * u16_at(loca_raw, 2 * i) }).collect();
    let mut ids = vec![0usize];
    ids.extend(chars.iter().filter_map(|c| face.glyph_index(*c).map(|g| usize::from(g.0))));
    let keep = closure(glyf, &loca, ids);
    let (mut new_glyf, mut new_loca) = (vec![], Vec::with_capacity(4 * (count + 1)));
    for g in 0..count {
        new_loca.extend_from_slice(&(new_glyf.len() as u32).to_be_bytes());
        if keep.binary_search(&g).is_ok() {
            new_glyf.extend_from_slice(&glyf[loca[g]..loca[g + 1]]);
            while new_glyf.len() % 4 != 0 {
                new_glyf.push(0);
            }
        }
    }
    new_loca.extend_from_slice(&(new_glyf.len() as u32).to_be_bytes());
    let mut new_head = head.to_vec();
    new_head[8..12].copy_from_slice(&[0; 4]);
    new_head[50..52].copy_from_slice(&1u16.to_be_bytes());
    let mut out: Vec<([u8; 4], Vec<u8>)> = vec![];
    for (tag, data) in &tables {
        match tag {
            b"head" => out.push((*tag, new_head.clone())),
            b"glyf" => out.push((*tag, new_glyf.clone())),
            b"loca" => out.push((*tag, new_loca.clone())),
            b"cmap" | b"hhea" | b"hmtx" | b"maxp" | b"name" | b"OS/2" | b"post" | b"cvt " | b"fpgm" | b"prep" => out.push((*tag, data.to_vec())),
            _ => {}
        }
    }
    let n = out.len();
    let mut file = vec![0, 1, 0, 0];
    file.extend_from_slice(&(n as u16).to_be_bytes());
    let pow = (usize::BITS - 1 - n.leading_zeros()) as usize;
    file.extend_from_slice(&((16usize << pow) as u16).to_be_bytes());
    file.extend_from_slice(&(pow as u16).to_be_bytes());
    file.extend_from_slice(&((n * 16 - (16usize << pow)) as u16).to_be_bytes());
    let mut at = 12 + 16 * n;
    let mut body = vec![];
    let mut head_offset = None;
    for (tag, data) in &out {
        if tag == b"head" {
            head_offset = Some(at);
        }
        file.extend_from_slice(tag);
        file.extend_from_slice(&checksum(data).to_be_bytes());
        file.extend_from_slice(&(at as u32).to_be_bytes());
        file.extend_from_slice(&(data.len() as u32).to_be_bytes());
        body.extend_from_slice(data);
        while body.len() % 4 != 0 {
            body.push(0);
        }
        at = 12 + 16 * n + body.len();
    }
    file.extend_from_slice(&body);
    // The head directory record uses the zeroed adjustment; only the finished table gets
    // the value that makes the entire file add up to the required checksum.
    let adjustment = SFNT_CHECKSUM.wrapping_sub(checksum(&file));
    let field = head_offset? + 8;
    file[field..field + 4].copy_from_slice(&adjustment.to_be_bytes());
    let unit = |v: i32| (f64::from(v) * 1000.0 / f64::from(face.units_per_em())).round() as i32;
    let mut widths = vec![(0u16, unit(i32::from(face.glyph_hor_advance(ttf_parser::GlyphId(0)).unwrap_or(0))) as u32)];
    let mut unicode: Vec<(u16, char)> = vec![];
    for c in chars {
        if let Some(g) = face.glyph_index(*c) {
            if unicode.iter().all(|u| u.0 != g.0) {
                unicode.push((g.0, *c));
                widths.push((g.0, unit(i32::from(face.glyph_hor_advance(g).unwrap_or(0))) as u32));
            }
        }
    }
    widths.sort_unstable();
    unicode.sort_unstable();
    let b = face.global_bounding_box();
    Some(Embedded { file, widths, unicode, bbox: [unit(i32::from(b.x_min)), unit(i32::from(b.y_min)), unit(i32::from(b.x_max)), unit(i32::from(b.y_max))], ascent: unit(i32::from(face.ascender())), descent: unit(i32::from(face.descender())) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_subset_parses_and_keeps_only_the_glyphs_it_was_asked_for() {
        let font = coppercraft_gerber::ttf::face("Times New Roman", false, false).data;
        let chars: BTreeSet<char> = "A \u{b5}\u{3a9}".chars().collect();
        let e = subset(font, &chars).unwrap();
        assert!(e.file.len() < font.len() / 4, "{} of {}", e.file.len(), font.len());
        let face = ttf_parser::Face::parse(&e.file, 0).unwrap();
        let outline = |c: char| face.glyph_index(c).and_then(|g| face.outline_glyph(g, &mut Sink));
        assert!(outline('A').is_some() && outline('\u{b5}').is_some() && outline('\u{3a9}').is_some(), "kept glyphs keep their outlines");
        assert!(outline('B').is_none(), "other glyphs are empty");
        let gid = glyph(&face, 'A').unwrap();
        assert_eq!(e.widths.iter().find(|w| w.0 == gid).unwrap().1, 722);
        assert!(e.unicode.contains(&(gid, 'A')));
    }

    #[test]
    fn the_embedded_font_keeps_required_tables_and_valid_checksums() {
        let input = coppercraft_gerber::ttf::font_file("Liberation Sans", false);
        let e = subset(input, &"AΩ".chars().collect()).unwrap();
        let count = u16_at(&e.file, 4);
        let records = &e.file[12..12 + count * 16];
        for tag in REQUIRED {
            assert!(records.chunks_exact(16).any(|r| &r[..4] == tag), "missing {:?}", String::from_utf8_lossy(tag));
        }
        for r in records.chunks_exact(16) {
            let (offset, len) = (u32_at(r, 8), u32_at(r, 12));
            assert_eq!(offset % 4, 0);
            let table = &e.file[offset..offset + len];
            let mut sum = checksum(table);
            if &r[..4] == b"head" {
                sum = sum.wrapping_sub(u32_at(table, 8) as u32);
            }
            assert_eq!(sum, u32_at(r, 4) as u32, "{:?}", String::from_utf8_lossy(&r[..4]));
        }
        assert_eq!(checksum(&e.file), SFNT_CHECKSUM);
    }

    struct Sink;
    impl ttf_parser::OutlineBuilder for Sink {
        fn move_to(&mut self, _: f32, _: f32) {}
        fn line_to(&mut self, _: f32, _: f32) {}
        fn quad_to(&mut self, _: f32, _: f32, _: f32, _: f32) {}
        fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32) {}
        fn close(&mut self) {}
    }
}
