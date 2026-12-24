//! Lossless Altium file codecs. Every record keeps its raw bytes: decoding gives typed views of
//! the fields we understand, and encoding re-emits untouched records byte for byte, so files we
//! only partly understand still round-trip.

pub mod compare;
pub mod ole;
pub mod patch;
pub mod pcb;
pub mod sch;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("{stream}: {msg} at byte {at}")]
    Format { stream: String, at: usize, msg: String },
}

pub type Result<T> = std::result::Result<T, Error>;

/// The Altium test corpus folder: `COPPERCRAFT_CORPUS`, or the folder coppercraft-corpus at home.
/// Customer files are never copied into this repo; tests that need them skip when it is absent.
pub fn corpus_dir() -> Option<std::path::PathBuf> {
    let dir = std::env::var_os("COPPERCRAFT_CORPUS").map(std::path::PathBuf::from).or_else(|| {
        std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join("coppercraft-corpus"))
    })?;
    dir.is_dir().then_some(dir)
}

/// Corpus files with one of `exts` (case-insensitive, without the dot), sorted.
pub fn corpus_files(exts: &[&str]) -> Vec<std::path::PathBuf> {
    let Some(dir) = corpus_dir() else { return vec![] };
    let mut out: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()).is_some_and(|e| exts.iter().any(|x| x.eq_ignore_ascii_case(e))))
        .collect();
    out.sort();
    out
}
