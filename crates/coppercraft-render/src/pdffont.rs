//! The fonts a PDF embeds: a bundled face cut down to the characters the document uses, as a
//! composite (Type0, Identity-H) TrueType font. Text is written as glyph ids, with a ToUnicode
//! map, so any character the face has can be shown, and copied or searched as the text it is.

use coppercraft_gerber::ttf::PdfSubsetSource;
use std::collections::BTreeSet;
/// The whole-file OpenType checksum after setting `head.checkSumAdjustment`.
const SFNT_CHECKSUM: u32 = 0xB1B0AFBA;

#[cfg(test)]
fn u16_at(b: &[u8], at: usize) -> usize {
    usize::from(u16::from_be_bytes([b[at], b[at + 1]]))
}

#[cfg(test)]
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

/// A subset font file with each retained glyph's original ID and advance in 1/1000 em.
pub struct Embedded {
    pub file: Vec<u8>,
    pub widths: Vec<(u16, u32)>,
    /// FontBBox, Ascent, Descent in 1/1000 em.
    pub bbox: [i32; 4],
}

/// Glyph ids to keep: the characters' own, glyph 0, and the parts of any composite glyph.
fn closure(source: &PdfSubsetSource<'_>, mut ids: Vec<usize>) -> Option<Vec<usize>> {
    let mut i = 0;
    while i < ids.len() {
        for part in source.glyph_components(ids[i])? {
            if !ids.contains(&part) {
                ids.push(part);
            }
        }
        i += 1;
    }
    ids.sort_unstable();
    ids.dedup();
    Some(ids)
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
    let source = PdfSubsetSource::parse(font)?;
    let (face, tables, loca) = (&source.face, &source.tables, &source.glyph_offsets);
    let (head, glyf) = (tables[b"head"], tables[b"glyf"]);
    let count = usize::from(face.number_of_glyphs());
    let mut ids = vec![0usize];
    ids.extend(chars.iter().filter_map(|c| face.glyph_index(*c).map(|g| usize::from(g.0))));
    let keep = closure(&source, ids)?;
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
    for (tag, data) in tables {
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
    widths.extend(chars.iter().filter_map(|character| {
        let glyph = face.glyph_index(*character)?;
        Some((glyph.0, unit(i32::from(face.glyph_hor_advance(glyph).unwrap_or(0))) as u32))
    }));
    widths.sort_unstable();
    widths.dedup();
    let b = face.global_bounding_box();
    Some(Embedded { file, widths, bbox: [unit(i32::from(b.x_min)), unit(i32::from(b.y_min)), unit(i32::from(b.x_max)), unit(i32::from(b.y_max))] })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_subset_parses_and_keeps_only_the_glyphs_it_was_asked_for() {
        let font = coppercraft_gerber::ttf::face("Liberation Serif", false, false).data;
        let chars: BTreeSet<char> = "A \u{b5}\u{3a9}".chars().collect();
        let e = subset(font, &chars).unwrap();
        assert!(e.file.len() < font.len() / 4, "{} of {}", e.file.len(), font.len());
        let face = ttf_parser::Face::parse(&e.file, 0).unwrap();
        let outline = |c: char| face.glyph_index(c).and_then(|g| face.outline_glyph(g, &mut Sink));
        assert!(outline('A').is_some() && outline('\u{b5}').is_some() && outline('\u{3a9}').is_some(), "kept glyphs keep their outlines");
        assert!(outline('B').is_none(), "other glyphs are empty");
        let gid = face.glyph_index('A').unwrap().0;
        assert_eq!(e.widths.iter().find(|w| w.0 == gid).unwrap().1, 722);
    }

    #[test]
    fn the_embedded_font_keeps_required_tables_and_valid_checksums() {
        let input = coppercraft_gerber::ttf::font_file("Liberation Sans", false);
        let e = subset(input, &"AΩ".chars().collect()).unwrap();
        let count = u16_at(&e.file, 4);
        let records = &e.file[12..12 + count * 16];
        for tag in coppercraft_gerber::ttf::PDF_SUBSET_TABLES {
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

    #[test]
    fn an_incomplete_system_font_cannot_reach_the_pdf() {
        use coppercraft_gerber::ttf::{first_embeddable, font_file};
        let bundled = font_file("Liberation Serif", false);
        let chars = ['A'].into_iter().collect();
        let post = (12..12 + 16 * u16_at(bundled, 4)).step_by(16)
            .find(|&at| &bundled[at..at + 4] == b"post").unwrap();
        let mut missing = bundled.to_vec();
        missing[post..post + 4].copy_from_slice(b"skip");
        let mut truncated = bundled.to_vec();
        truncated[post + 8..post + 12].copy_from_slice(&u32::MAX.to_be_bytes());
        for candidate in [missing, truncated] {
            assert!(ttf_parser::Face::parse(&candidate, 0).is_ok());
            assert!(subset(&candidate, &chars).is_none());
            assert_eq!(first_embeddable([candidate, bundled.to_vec()]).as_deref(), Some(bundled));
        }
    }

    #[test]
    fn invalid_glyph_locations_and_components_fall_back() {
        use coppercraft_gerber::ttf::{first_embeddable, font_file};
        let bundled = font_file("Liberation Serif", false);
        let source = PdfSubsetSource::parse(bundled).unwrap();
        let record = |tag: &[u8; 4]| (12..12 + 16 * u16_at(bundled, 4)).step_by(16)
            .find(|&at| &bundled[at..at + 4] == tag).unwrap();

        let mut short_loca = bundled.to_vec();
        let field = record(b"loca") + 12;
        short_loca[field..field + 4].copy_from_slice(&2u32.to_be_bytes());

        let mut invalid_component = bundled.to_vec();
        let composite = source.face.glyph_index('é').unwrap().0 as usize;
        assert!(!source.glyph_components(composite).unwrap().is_empty());
        let part_id = u32_at(bundled, record(b"glyf") + 8) + source.glyph_offsets[composite] + 12;
        invalid_component[part_id..part_id + 2].copy_from_slice(&u16::MAX.to_be_bytes());

        for candidate in [short_loca, invalid_component] {
            assert!(ttf_parser::Face::parse(&candidate, 0).is_ok());
            assert!(subset(&candidate, &['é'].into_iter().collect()).is_none());
            assert_eq!(first_embeddable([candidate, bundled.to_vec()]).as_deref(), Some(bundled));
        }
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
