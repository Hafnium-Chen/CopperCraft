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

/// The hash of a file's contents. Git can write a text file (a .PrjPcb) with other line endings,
/// which changes nothing in the design: a text is hashed with those Altium writes.
fn hash(file: &Path) -> Option<String> {
    let bytes = std::fs::read(file).ok()?;
    if bytes.contains(&0) || !bytes.contains(&b'\n') {
        return Some(crate::file::sha256_hex(&bytes));
    }
    let mut text = Vec::with_capacity(bytes.len());
    for line in bytes.split_inclusive(|b| *b == b'\n') {
        match line.strip_suffix(b"\n") {
            Some(l) => text.extend_from_slice(&[l.strip_suffix(b"\r").unwrap_or(l), b"\r\n"].concat()),
            None => text.extend_from_slice(line),
        }
    }
    Some(crate::file::sha256_hex(&text))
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
    /// once the copy is there and is what was imported; the error says why it could not be written.
    /// Only the last [`KEPT`] used are kept.
    pub fn keep(&self, store: &Path) -> std::io::Result<bool> {
        let dir = store.join(self.key());
        if self.kept(store).is_some() {
            self.used(store);
            return Ok(true);
        }
        let Some(from) = self.path.parent() else { return Ok(false) };
        // A document outside the project's folder has no place in the copy.
        let inside = |f: &String| Path::new(f).components().all(|c| matches!(c, Component::Normal(_)));
        if self.files.is_empty() || !self.files.keys().all(inside) {
            return Ok(false);
        }
        let copy = |f: &String| {
            let to = dir.join(f);
            std::fs::create_dir_all(to.parent().unwrap_or(&dir)).and_then(|()| std::fs::copy(from.join(f), to))
        };
        let copied = self.files.keys().try_for_each(|f| copy(f).map(drop));
        if copied.is_err() || self.kept(store).is_none() {
            let _ = std::fs::remove_dir_all(&dir);
            return copied.map(|()| false);
        }
        self.used(store);
        let mut all: Vec<_> = std::fs::read_dir(store).into_iter().flatten().flatten().filter(|e| e.path().is_dir()).map(|e| (e.metadata().and_then(|m| m.modified()).ok(), e.path())).collect();
        all.sort();
        for (_, old) in all.iter().rev().skip(KEPT).filter(|(_, p)| *p != dir) {
            let _ = std::fs::remove_dir_all(old);
        }
        Ok(true)
    }

    /// Make the copy in `store`, if there is one, the last used, so that others are removed first.
    pub fn used(&self, store: &Path) {
        // A folder's time is that of the last file made or removed in it, on every system.
        let mark = store.join(self.key()).join(".used");
        let _ = std::fs::write(&mark, "");
        let _ = std::fs::remove_file(&mark);
    }

    /// The copy [`AltiumLink::keep`] made in `store`, if it is there and whole.
    pub fn kept(&self, store: &Path) -> Option<PathBuf> {
        let file = store.join(self.key()).join(self.path.file_name()?);
        self.moved_to(&file).differs(&file).is_empty().then_some(file)
    }

    /// The document of the import that `source` is, when it is one rather than the imported file:
    /// the one of its name, and of its folders where two have that name.
    fn document(&self, source: &Path) -> Option<&String> {
        let (name, main) = (Self::name(source), Self::name(&self.path));
        let alike = |f: &str| Path::new(f).components().rev().zip(source.components().rev()).take_while(|(a, b)| a == b).count();
        self.files.keys().filter(|f| name != main && Self::name(Path::new(f)) == name).max_by_key(|f| alike(f))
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
        if let Some(document) = self.document(source) {
            look(source, document.clone(), self.files.get(document));
            return out;
        }
        let (name, main) = (Self::name(source), Self::name(&self.path));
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The copy is what was imported, also after the originals changed, and one that is not whole
    /// or no longer what was imported is not given out.
    #[test]
    fn the_copy_of_the_originals_is_what_was_imported() {
        let root = std::env::temp_dir().join(format!("cc-altium-kept-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (from, store) = (root.join("altium"), root.join("store"));
        std::fs::create_dir_all(from.join("sub")).unwrap();
        let (main, doc) = (from.join("P.PrjPcb"), from.join("sub/A.SchDoc"));
        std::fs::write(&main, "[Design]\r\n").unwrap();
        std::fs::write(&doc, b"one\0").unwrap();
        let link = AltiumLink::now(&main, std::slice::from_ref(&doc));
        assert_eq!(link.kept(&store), None);
        assert!(link.keep(&store).unwrap());
        std::fs::write(&doc, b"two\0").unwrap();
        let kept = link.kept(&store).unwrap();
        assert_eq!(std::fs::read(kept.with_file_name("sub").join("A.SchDoc")).unwrap(), b"one\0");
        assert!(link.keep(&store).unwrap());

        std::fs::write(kept.with_file_name("sub").join("A.SchDoc"), b"bad\0").unwrap();
        assert_eq!(link.kept(&store), None);
        // The originals are not what was imported either, so there is nothing to copy.
        assert!(!link.keep(&store).unwrap());

        // Only the last imports are kept, and never fewer than the newest one.
        for i in 0..KEPT + 3 {
            std::fs::write(&doc, format!("{i}\0")).unwrap();
            assert!(AltiumLink::now(&main, std::slice::from_ref(&doc)).keep(&store).unwrap());
        }
        assert!(std::fs::read_dir(&store).unwrap().count() <= KEPT + 1);
        let link = AltiumLink::now(&main, std::slice::from_ref(&doc));
        assert!(link.kept(&store).is_some());

        // The copy of a design that is in use outlives any number of imports after it.
        for i in 0..KEPT + 3 {
            std::thread::sleep(std::time::Duration::from_millis(20));
            link.used(&store);
            std::fs::write(&doc, format!("more {i}\0")).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(20));
            assert!(AltiumLink::now(&main, std::slice::from_ref(&doc)).keep(&store).unwrap());
        }
        assert!(link.kept(&store).is_some());

        // One that cannot be written says why.
        let full = root.join("full");
        std::fs::write(&full, "").unwrap();
        assert!(AltiumLink::now(&main, std::slice::from_ref(&doc)).keep(&full).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }
}
