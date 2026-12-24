//! The Altium files a project was imported from, remembered in its `.ccprj`.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

/// Where the originals are, and what they held at the import: export.altium patches them record by
/// record, so a file that has changed since must not be patched.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AltiumLink {
    /// The file that was imported. In the `.ccprj` it is relative to the project's folder, with `/`
    /// between folders, unless the two share no folder at all.
    pub path: PathBuf,
    /// The SHA-256 of that file and of each document it lists, by path from its folder.
    pub files: BTreeMap<String, String>,
}

/// How many imports [`AltiumLink::keep`] keeps the files of.
pub const KEPT: usize = 10;

/// What no longer is as it was at the import, by path from the imported file's folder.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Differs {
    pub changed: Vec<String>,
    pub missing: Vec<String>,
}

impl Differs {
    pub fn is_empty(&self) -> bool {
        self.changed.is_empty() && self.missing.is_empty()
    }
}

fn hash(file: &Path) -> Option<String> {
    std::fs::read(file).ok().map(|b| crate::file::sha256_hex(&b))
}

fn slashed(p: &Path) -> String {
    p.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/")
}

/// `p` in full, links followed as far as its folders exist.
fn real(p: &Path) -> PathBuf {
    let full = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    let mut rest: Vec<OsString> = vec![];
    let mut at = full.as_path();
    loop {
        if let Ok(found) = at.canonicalize() {
            let mut out = found;
            // Windows writes a full path as `\\?\C:\...`, which nobody types.
            if let Some(plain) = out.to_str().and_then(|s| s.strip_prefix(r"\\?\")).filter(|s| s.as_bytes().get(1) == Some(&b':')) {
                out = PathBuf::from(plain);
            }
            for r in rest.iter().rev() {
                if r == ".." { out.pop(); } else { out.push(r); }
            }
            return out;
        }
        let Some(last) = at.components().next_back() else { return full };
        rest.push(last.as_os_str().into());
        let Some(up) = at.parent() else { return full };
        at = up;
    }
}

impl AltiumLink {
    /// A link to `source` and the `documents` it lists, as they are on disk now.
    pub fn now(source: &Path, documents: &[PathBuf]) -> AltiumLink {
        let dir = source.parent().unwrap_or(Path::new(""));
        let files = std::iter::once(source).chain(documents.iter().map(PathBuf::as_path)).filter_map(|f| Some((slashed(f.strip_prefix(dir).unwrap_or(f)), hash(f)?))).collect();
        AltiumLink { path: real(source), files }
    }

    fn name(file: &Path) -> String {
        file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }

    /// The same files, now at `source`.
    pub fn moved_to(&self, source: &Path) -> AltiumLink {
        AltiumLink { path: real(source), files: self.files.clone() }
    }

    /// A name for these contents, wherever the files are.
    fn key(&self) -> String {
        let all: String = self.files.iter().map(|(f, h)| format!("{f}\n{h}\n")).collect();
        crate::file::sha256_hex(all.as_bytes())[..24].into()
    }

    /// Copy the originals into a folder of `store`, for telling later what changed in them. True
    /// once the copy is there and is what was imported. Only the last [`KEPT`] imports are kept.
    pub fn keep(&self, store: &Path) -> bool {
        let dir = store.join(self.key());
        if self.kept(store).is_some() {
            return true;
        }
        let Some(from) = self.path.parent() else { return false };
        // A document outside the project's folder has no place in the copy.
        let inside = |f: &String| Path::new(f).components().all(|c| matches!(c, Component::Normal(_)));
        if self.files.is_empty() || !self.files.keys().all(inside) {
            return false;
        }
        let copy = |f: &String| {
            let to = dir.join(f);
            std::fs::create_dir_all(to.parent().unwrap_or(&dir)).and_then(|()| std::fs::copy(from.join(f), to))
        };
        if self.files.keys().any(|f| copy(f).is_err()) || self.kept(store).is_none() {
            let _ = std::fs::remove_dir_all(&dir);
            return false;
        }
        let mut all: Vec<_> = std::fs::read_dir(store).into_iter().flatten().flatten().filter(|e| e.path().is_dir()).map(|e| (e.metadata().and_then(|m| m.modified()).ok(), e.path())).collect();
        all.sort();
        for (_, old) in all.iter().rev().skip(KEPT).filter(|(_, p)| *p != dir) {
            let _ = std::fs::remove_dir_all(old);
        }
        true
    }

    /// The copy [`AltiumLink::keep`] made in `store`, if it is there and whole.
    pub fn kept(&self, store: &Path) -> Option<PathBuf> {
        let file = store.join(self.key()).join(self.path.file_name()?);
        self.moved_to(&file).differs(&file).is_empty().then_some(file)
    }

    /// Whether `source` stands for the whole import, rather than one document of it.
    fn is_whole(&self, source: &Path) -> bool {
        let name = Self::name(source);
        name == Self::name(&self.path) || !self.files.contains_key(&name)
    }

    /// How the originals at `source` differ from what was imported: the imported file itself, here
    /// or moved with its documents, or one document of it, which is then looked at alone.
    pub fn differs(&self, source: &Path) -> Differs {
        let mut out = Differs::default();
        let mut look = |file: &Path, name: String, was: Option<&String>| match hash(file) {
            None => out.missing.push(name),
            Some(h) if Some(&h) != was => out.changed.push(name),
            Some(_) => {}
        };
        let (name, main) = (Self::name(source), Self::name(&self.path));
        if !self.is_whole(source) {
            look(source, name.clone(), self.files.get(&name));
            return out;
        }
        look(source, name, self.files.get(&main));
        let dir = source.parent().unwrap_or(Path::new(""));
        for (f, was) in self.files.iter().filter(|(f, _)| **f != main) {
            look(&dir.join(f), f.clone(), Some(was));
        }
        out
    }

    /// As the `.ccprj` in `dir` holds it.
    pub(crate) fn seen_from(&self, dir: &Path) -> AltiumLink {
        let (dir, path) = (real(dir), real(&self.path));
        let (a, b): (Vec<Component>, Vec<Component>) = (dir.components().collect(), path.components().collect());
        let same = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
        let shared = a[..same].iter().any(|c| matches!(c, Component::Normal(_)));
        let path = if shared {
            let up = std::iter::repeat_n("..".to_string(), a.len() - same);
            up.chain(b[same..].iter().map(|c| c.as_os_str().to_string_lossy().into_owned())).collect::<Vec<_>>().join("/").into()
        } else {
            path
        };
        AltiumLink { path, files: self.files.clone() }
    }

    /// The link a `.ccprj` in `dir` holds, with its path in full.
    pub(crate) fn read_in(self, dir: &Path) -> AltiumLink {
        AltiumLink { path: real(&dir.join(&self.path)), ..self }
    }
}
