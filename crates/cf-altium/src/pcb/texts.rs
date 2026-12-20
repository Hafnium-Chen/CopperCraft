//! Texts6: two subrecords, the geometry block and the text string (length byte + text).
//!
//! Main subrecord: header (13), x, y, height (i32), stroke font (u16), rotation (f64 degrees),
//! mirrored (u8), stroke width (i32), then font name and a stale buffer, kept opaque.

use super::prim::{Primitive, f64_field, i32_field, prim_type};
use super::record::rd_u16;

prim_type!(Text, super::prim::kind::TEXT, 0);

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
    /// Index into WideStrings6 (the text's own UTF-16 copy), stored at offset 115 of the main
    /// subrecord. Equals the text's ordinal in the corpus files.
    pub fn wide_index(&self) -> Option<u32> {
        let m = self.main();
        (m.len() >= 119).then(|| super::record::rd_u32(m, 115))
    }
}
