//! What a project's files held when it was read or last saved, so a save can tell that another
//! program, or git, has changed them since.

use super::own_files;
use std::io::Read;
use std::path::{Path, PathBuf};

/// The files of one project and a hash of what each held.
#[derive(Debug, Clone, Default)]
pub struct Seen(Vec<(PathBuf, u64)>);

/// How much of a file is read at once: a board can be 50 MB, and need not all be in memory again.
const PIECE: u64 = 1 << 18;

/// A hash of what the file holds. Every save reads the whole project with it, so it must be fast;
/// it is never written down, so it need not stay the same between versions.
pub(super) fn hash(path: &Path) -> Option<u64> {
    use std::hash::{BuildHasher, Hasher};
    let mut file = std::fs::File::open(path).ok()?;
    let mut h = foldhash::quality::FixedState::default().build_hasher();
    let mut piece = Vec::with_capacity(PIECE as usize);
    while file.by_ref().take(PIECE).read_to_end(&mut piece).ok()? > 0 {
        h.write(&piece);
        piece.clear();
    }
    Some(h.finish())
}

impl Seen {
    /// The project at `path` as it is on disk now (nothing, when there is none yet).
    pub fn now(path: &Path) -> Seen {
        Seen(own_files(path).into_iter().filter_map(|f| hash(&f).map(|h| (f, h))).collect())
    }

    /// Leave out `files`: they are not this session's to write.
    pub fn without(mut self, files: &[PathBuf]) -> Seen {
        self.0.retain(|(f, _)| !files.contains(f));
        self
    }

    /// The files that hold something else now. One that is gone has nothing left to lose.
    pub fn changed(&self) -> Vec<PathBuf> {
        self.0.iter().filter(|(f, was)| hash(f).is_some_and(|h| h != *was)).map(|(f, _)| f.clone()).collect()
    }
}
