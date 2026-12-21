//! Shared plumbing: little endian field access that never panics, and the generic record list
//! with an opaque tail that makes every stream lossless.

/// A record that owns its exact bytes (framing included).
pub trait Record: Sized {
    /// Length in bytes of the record starting at `data[0]`, or `None` if it does not fit.
    fn frame(data: &[u8]) -> Option<usize>;
    fn from_raw(raw: Vec<u8>) -> Self;
    fn raw(&self) -> &[u8];
}

/// A decoded stream: records in order plus whatever bytes could not be framed. Encoding is the
/// concatenation of both, so `encode(decode(x)) == x` for any input.
#[derive(Debug, Clone, PartialEq)]
pub struct Records<T> {
    pub items: Vec<T>,
    /// Bytes after the last record that framed cleanly (normally empty).
    pub tail: Vec<u8>,
}

impl<T> Default for Records<T> {
    fn default() -> Self {
        Records { items: Vec::new(), tail: Vec::new() }
    }
}

impl<T: Record> Records<T> {
    pub fn decode(data: &[u8]) -> Self {
        let mut items = Vec::new();
        let mut pos = 0;
        while pos < data.len() {
            match T::frame(&data[pos..]) {
                Some(n) if n > 0 => {
                    items.push(T::from_raw(data[pos..pos + n].to_vec()));
                    pos += n;
                }
                _ => break,
            }
        }
        Records { items, tail: data[pos..].to_vec() }
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.items.iter().map(|r| r.raw().len()).sum::<usize>() + self.tail.len());
        for r in &self.items {
            out.extend_from_slice(r.raw());
        }
        out.extend_from_slice(&self.tail);
        out
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

pub(crate) fn rd_u16(b: &[u8], at: usize) -> u16 {
    b.get(at..at + 2).map_or(0, |s| u16::from_le_bytes([s[0], s[1]]))
}

pub(crate) fn rd_u32(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 4).map_or(0, |s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

pub(crate) fn rd_i32(b: &[u8], at: usize) -> i32 {
    rd_u32(b, at) as i32
}

pub(crate) fn rd_f64(b: &[u8], at: usize) -> f64 {
    b.get(at..at + 8).map_or(0.0, |s| f64::from_le_bytes(s.try_into().unwrap()))
}

pub(crate) fn wr(b: &mut [u8], at: usize, bytes: &[u8]) {
    if let Some(s) = b.get_mut(at..at + bytes.len()) {
        s.copy_from_slice(bytes);
    }
}

/// Net and component indices are `u16` with 0xFFFF meaning "none".
pub(crate) fn idx(v: u16) -> Option<u16> {
    (v != 0xFFFF).then_some(v)
}

pub(crate) fn unidx(v: Option<u16>) -> u16 {
    v.unwrap_or(0xFFFF)
}
