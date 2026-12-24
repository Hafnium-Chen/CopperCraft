//! What a project's files held when it was read or last saved, so a save can tell that another
//! program, or git, has changed them since.

use super::own_files;
use std::path::{Path, PathBuf};

/// The files of one project and a hash of what each held.
#[derive(Debug, Clone, Default)]
pub struct Seen(Vec<(PathBuf, u64)>);

fn hash(path: &Path) -> Option<u64> {
    use std::hash::{DefaultHasher, Hasher};
    let mut h = DefaultHasher::new();
    h.write(&std::fs::read(path).ok()?);
    Some(h.finish())
}

impl Seen {
    /// The project at `path` as it is on disk now (nothing, when there is none yet).
    pub fn now(path: &Path) -> Seen {
        Seen(own_files(path).into_iter().filter_map(|f| hash(&f).map(|h| (f, h))).collect())
    }

    /// The files that hold something else now. One that is gone has nothing left to lose.
    pub fn changed(&self) -> Vec<PathBuf> {
        self.0.iter().filter(|(f, was)| hash(f).is_some_and(|h| h != *was)).map(|(f, _)| f.clone()).collect()
    }
}
