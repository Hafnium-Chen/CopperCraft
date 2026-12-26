//! What a project's files held when it was read or last saved, so a save can tell that another
//! program, or git, has changed them since.

use super::own_files;
use std::io::Read;
use std::path::{Path, PathBuf};

/// The files of one project and a hash of what each held.
#[derive(Debug, Clone, Default)]
pub struct Seen {
    files: Vec<(PathBuf, u64)>,
    /// The `.ccprj` and what it held itself.
    project: Option<(PathBuf, String)>,
}

/// What the `.ccprj` at `path` holds itself: all but the lists of documents, models and pictures
/// and the next id, which change with those, and the project's own library, which a save lists.
fn own_content(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut out = String::new();
    for line in text.lines() {
        match serde_json::from_str::<serde_json::Value>(line) {
            Ok(serde_json::Value::Object(mut o)) => {
                let own_library = o.get("library").is_some_and(|l| l["name"] == "project" && l["url"] == "");
                if own_library || ["sheet", "board", "model", "image"].iter().any(|k| o.contains_key(*k)) {
                    continue;
                }
                o.remove("next_id");
                out.push_str(&serde_json::Value::Object(o).to_string());
            }
            _ => out.push_str(line),
        }
        out.push('\n');
    }
    Some(out)
}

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
        let files: Vec<_> = own_files(path).into_iter().filter_map(|f| hash(&f).map(|h| (f, h))).collect();
        let project = files.first().filter(|f| super::has_ext(&f.0, super::PROJECT_EXT)).and_then(|(f, _)| Some((f.clone(), own_content(f)?)));
        Seen { files, project }
    }

    /// Leave out `files`: they are not this session's to write.
    pub fn without(mut self, files: &[PathBuf]) -> Seen {
        self.files.retain(|(f, _)| !files.contains(f));
        self
    }

    /// The `.ccprj` lists what this session never read: it counts as changed.
    pub fn outdated(mut self) -> Seen {
        self.files.iter_mut().take(1).for_each(|(_, h)| *h = !*h);
        self
    }

    /// The files that hold something else now. One that is gone has nothing left to lose.
    pub fn changed(&self) -> Vec<PathBuf> {
        self.files.iter().filter(|(f, was)| hash(f).is_some_and(|h| h != *was)).map(|(f, _)| f.clone()).collect()
    }

    /// The `.ccprj`, when what it holds itself (parameters, variants, libraries...) is something
    /// else now, and not only the documents it lists.
    pub fn project_changed(&self) -> Option<&Path> {
        let (file, was) = self.project.as_ref()?;
        own_content(file).is_some_and(|now| now != *was).then_some(file)
    }
}
