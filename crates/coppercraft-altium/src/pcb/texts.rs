//! Texts6: two subrecords, the geometry block and the text string (length byte + text).
//!
//! Main subrecord: header (13), x, y, height (i32), stroke font (u16), rotation (f64 degrees),
//! mirrored (u8), stroke width (i32), then font name and a stale buffer, kept opaque.

use super::prim::{Primitive, f64_field, i32_field, prim_type};
use super::record::rd_u16;

prim_type!(Text, super::prim::kind::TEXT, 0, Some(226));

impl Text {
    i32_field!(x, set_x, 13);
    i32_field!(y, set_y, 17);
    i32_field!(height, set_height, 21);
    f64_field!(rotation, set_rotation, 27);
    i32_field!(stroke_width, set_stroke_width, 36);

    pub fn stroke_font(&self) -> u16 {
        rd_u16(self.main(), 25)
    }

    pub fn mirrored(&self) -> bool {
        self.main().get(35).copied().unwrap_or(0) != 0
    }

    pub fn set_mirrored(&mut self, mirrored: bool) {
        self.patch(35, &[u8::from(mirrored)]);
    }

    /// The narrow text string of subrecord 1.
    pub fn text(&self) -> String {
        let s = self.0.sub(1);
        let n = s.first().copied().unwrap_or(0) as usize;
        s.get(1..1 + n).map(|b| b.iter().map(|&c| c as char).collect()).unwrap_or_default()
    }

    pub fn set_text(&mut self, text: &str) {
        let b = &text.as_bytes()[..text.len().min(255)];
        let mut v = vec![b.len() as u8];
        v.extend_from_slice(b);
        self.0.replace_sub(1, &v);
    }
}

impl Text {
    /// The TrueType font the text uses, as (font name, bold, italic), or none for stroke and
    /// barcode text. After the stroke width come the comment and designator flags, a spare
    /// byte, the font type (0 stroke, 1 TrueType, 2 barcode) at 43, bold at 44, italic at 45
    /// and the font name at 46, 64 bytes of NUL-padded UTF-16 (the inverted flag, margin and
    /// WideStrings6 index follow at 110, 111 and 115).
    pub fn true_type(&self) -> Option<(String, bool, bool)> {
        let m = self.main();
        if m.get(43).copied() != Some(1) || m.len() < 110 {
            return None;
        }
        let units: Vec<u16> = m[46..110].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|u| *u != 0).collect();
        let name = String::from_utf16(&units).ok()?;
        Some((name, m[44] != 0, m[45] != 0))
    }

    /// Makes the text TrueType in `font` (name, bold, italic), or stroke with `None` (the stroke
    /// font and the stored font name are kept). False if the record is too short to hold a font.
    pub fn set_true_type(&mut self, font: Option<(&str, bool, bool)>) -> bool {
        if self.main().len() < 110 {
            return false;
        }
        match font {
            Some((name, bold, italic)) => {
                self.patch(43, &[1, u8::from(bold), u8::from(italic)]);
                self.patch(46, &super::build::utf16_64(name));
            }
            None => self.patch(43, &[0, 0, 0]),
        }
        true
    }

    /// Index into WideStrings6 (the text's own UTF-16 copy), stored at offset 115 of the main
    /// subrecord. Equals the text's ordinal in the corpus files.
    pub fn wide_index(&self) -> Option<u32> {
        let m = self.main();
        (m.len() >= 119).then(|| super::record::rd_u32(m, 115))
    }
}

#[cfg(test)]
mod tests {
    use super::super::prim::Primitive;

    #[test]
    fn true_type_reads_the_font_type_styles_and_name() {
        let mut t = super::super::build::text("R1", 0, None);
        assert_eq!(t.true_type(), None, "stroke text");
        t.patch(43, &[1, 1, 0]);
        assert_eq!(t.true_type(), Some(("Arial".into(), true, false)));
        t.patch(43, &[2]);
        assert_eq!(t.true_type(), None, "barcode text");
        assert!(t.set_true_type(Some(("JetBrains Mono", false, true))));
        assert_eq!(t.true_type(), Some(("JetBrains Mono".into(), false, true)));
        assert!(t.set_true_type(None));
        assert_eq!(t.true_type(), None, "back to stroke");
    }
}
