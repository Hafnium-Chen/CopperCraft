//! WideStrings6: UTF-16 text for Texts6 records whose narrow string cannot hold the text.
//! Records are `u32 index`, `u32 byte length`, UTF-16LE text with a trailing NUL. An empty text is
//! a length of 2 with nothing after it: Altium stops reading the texts at one that has its NUL.

use super::record::{Record, rd_u32};

#[derive(Debug, Clone, PartialEq)]
pub struct WideString(Vec<u8>);

impl Record for WideString {
    fn frame(data: &[u8]) -> Option<usize> {
        if data.len() < 8 {
            return None;
        }
        let n = rd_u32(data, 4) as usize;
        // After an empty text the next record follows immediately. Files we wrote before have the
        // two NUL bytes: treat length 2 as present only if it reads 0 0.
        if n == 2 && data.get(8..10) != Some(&[0, 0][..]) {
            return Some(8);
        }
        (8 + n <= data.len()).then_some(8 + n)
    }

    fn from_raw(raw: Vec<u8>) -> Self {
        WideString(raw)
    }

    fn raw(&self) -> &[u8] {
        &self.0
    }
}

impl WideString {
    pub fn index(&self) -> u32 {
        rd_u32(&self.0, 0)
    }

    pub fn text(&self) -> String {
        if self.0.len() <= 8 {
            return String::new();
        }
        let units: Vec<u16> = self.0[8..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&u| u != 0).collect();
        String::from_utf16_lossy(&units)
    }

    pub fn set_text(&mut self, text: &str) {
        let mut body: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        body.extend_from_slice(&[0, 0]);
        self.0.truncate(4);
        self.0.extend_from_slice(&(body.len() as u32).to_le_bytes());
        if !text.is_empty() {
            self.0.extend_from_slice(&body);
        }
    }
}
