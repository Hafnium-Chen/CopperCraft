//! Where a project's Altium files are on this computer. The `.ccprj` is shared, so it holds no path
//! that names a user or their folders: one of files elsewhere is kept beside the copies of the originals.

use super::{AltiumLink, real, slashed};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

/// How many projects made from the same files are remembered.
const PLACES: usize = 50;

/// Where the originals of one project are.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Place {
    /// Its `.ccprj`.
    project: PathBuf,
    path: PathBuf,
    /// [`AltiumLink::files`], when the `.ccprj` has other names for some.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    files: BTreeMap<String, String>,
}

/// Whether `file` is a full path, on any system.
fn full(file: &str) -> bool {
    let b = file.as_bytes();
    file.starts_with(['/', '\\']) || b.first().is_some_and(u8::is_ascii_alphabetic) && b.get(1) == Some(&b':') && matches!(b.get(2), Some(b'/' | b'\\'))
}

/// Whether `file` names somebody's folder: a full path, or one that goes up and down again
/// through the folder with everybody's (`../../Users/ann/A.SchDoc`).
fn personal(file: &str) -> bool {
    let steps: Vec<&str> = file.split(['/', '\\']).collect();
    let down = steps.iter().take_while(|s| **s == "..").count();
    full(file) || down > 0 && steps.len() > down + 2 && ["users", "home"].contains(&steps[down].to_lowercase().as_str())
}

fn last(file: &str) -> &str {
    file.rsplit(['/', '\\']).next().unwrap_or(file)
}

/// The way from the folder `dir` to `path`, both in full. `None` when they share no folder.
fn way(dir: &Path, path: &Path) -> Option<PathBuf> {
    let (a, b): (Vec<Component>, Vec<Component>) = (dir.components().collect(), path.components().collect());
    let same = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    a[..same].iter().any(|c| matches!(c, Component::Normal(_))).then(|| {
        let up = std::iter::repeat_n("..".to_string(), a.len() - same);
        up.chain(b[same..].iter().map(|c| c.as_os_str().to_string_lossy().into_owned())).collect::<Vec<_>>().join("/").into()
    })
}

impl AltiumLink {
    /// The files under names that can be shared: a document given by a [`personal`] path has only its own.
    pub(super) fn shared_files(&self) -> BTreeMap<String, String> {
        let (away, mut out): (BTreeMap<_, _>, BTreeMap<_, _>) = self.files.clone().into_iter().partition(|(f, _)| personal(f));
        for (f, hash) in away {
            let name = last(&f);
            let free = std::iter::once(name.to_string()).chain((2..).map(|n| format!("{n}/{name}"))).find(|n| !out.contains_key(n));
            out.extend(free.map(|n| (n, hash)));
        }
        out
    }

    /// As the `.ccprj` in `dir` holds it: only the file's name when it is outside that folder.
    pub(crate) fn shared_from(&self, dir: &Path) -> AltiumLink {
        let path = real(&self.path).strip_prefix(real(dir)).map_or_else(|_| Self::name(&self.path), slashed);
        AltiumLink { path: path.into(), files: self.shared_files() }
    }

    /// As an autosave in `dir` holds it, which stays on this computer.
    pub(crate) fn local_from(&self, dir: &Path) -> AltiumLink {
        let path = real(&self.path);
        AltiumLink { path: way(&real(dir), &path).unwrap_or(path), files: self.files.clone() }
    }

    /// The link a `.ccprj` in `dir` holds, with its path in full. A full path of another system is
    /// no place here: of that one only the name counts.
    pub(crate) fn read_in(self, dir: &Path) -> AltiumLink {
        let text = self.path.to_string_lossy();
        let path = if full(&text) && !self.path.is_absolute() { dir.join(last(&text)) } else { dir.join(&self.path) };
        AltiumLink { path: real(&path), ..self }
    }

    fn places_file(&self, store: &Path) -> PathBuf {
        store.join(format!("{}.json", self.key()))
    }

    fn places(&self, store: &Path) -> Vec<Place> {
        std::fs::read(self.places_file(store)).ok().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default()
    }

    /// Remember in `store` where the originals of the project just saved as `project` are, if its
    /// file does not say it.
    pub fn remember(&self, store: &Path, project: &Path) -> std::io::Result<()> {
        let (project, path) = (real(project), real(&self.path));
        let renamed = self.shared_files() != self.files;
        let away = !path.starts_with(project.parent().unwrap_or(&project));
        let place = Place { project, path, files: if renamed { self.files.clone() } else { BTreeMap::new() } };
        let was = self.places(store);
        let mut all = was.clone();
        all.retain(|p| p.project != place.project);
        if self.path.file_name().is_some() && (away || renamed) {
            if was.contains(&place) {
                return Ok(());
            }
            all.push(place);
        }
        all.drain(..all.len().saturating_sub(PLACES));
        if all == was {
            return Ok(());
        }
        let text = serde_json::to_vec(&all)?;
        crate::file::write_atomic(&self.places_file(store), &text).map_err(|e| std::io::Error::other(e.to_string()))
    }

    /// This link, read from the `.ccprj` at `project`, with the originals where they are on this
    /// computer: where that file says, where `store` remembers them, beside the project, or where
    /// they are of another project made from the same files, as this one may be a copy of it or
    /// have been moved. When they are in none of these, the path is of a file that is not there.
    pub fn found(mut self, store: Option<&Path>, project: Option<&Path>) -> AltiumLink {
        let all = store.map(|s| self.places(s)).unwrap_or_default();
        let project = project.map(real);
        let dir = project.as_deref().and_then(Path::parent);
        let own = all.iter().find(|p| Some(&p.project) == project.as_ref());
        if let Some(p) = own.or(all.last()).filter(|p| !p.files.is_empty() && self.shared_files() == self.files) {
            self.files.clone_from(&p.files);
        }
        let beside = dir.map(|d| d.join(Self::name(&self.path)));
        // One right beside the project may be meant by its name only, and be another file.
        if self.path.exists() && (own.is_none() || beside.as_ref() != Some(&self.path)) {
            return self;
        }
        let there = |p: &PathBuf| p.exists();
        let beside = beside.filter(there).filter(|p| own.is_none() || self.differs(p).is_empty());
        // Its own place is not forgotten while a disk is not connected.
        let own = own.map(|p| p.path.clone());
        let others = all.iter().rev().filter(|_| own.is_none()).flat_map(|p| {
            let along = dir.and_then(|d| Some(real(&d.join(way(p.project.parent()?, &p.path)?))));
            along.into_iter().chain([p.path.clone()])
        });
        let found = own.clone().filter(there).or(beside).or_else(|| others.into_iter().find(there)).or(own.clone());
        self.path = found.unwrap_or(self.path);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(path: &str, files: &[&str]) -> AltiumLink {
        AltiumLink { path: path.into(), files: files.iter().map(|f| (f.to_string(), format!("hash of {f}"))).collect() }
    }

    #[test]
    fn no_shared_name_is_a_full_path() {
        let l = link("P.PrjPcb", &["P.PrjPcb", "sub/A.SchDoc", "../Shared/B.SchDoc", "home/ann/D.SchDoc", "C:/Users/ann/A.SchDoc", r"D:\lib\A.SchDoc", "//Users/ann/C.SchDoc", "../../Users/ann/E.SchDoc"]);
        let names: Vec<String> = l.shared_files().into_keys().collect();
        assert_eq!(names, ["../Shared/B.SchDoc", "2/A.SchDoc", "A.SchDoc", "C.SchDoc", "E.SchDoc", "P.PrjPcb", "home/ann/D.SchDoc", "sub/A.SchDoc"]);
        let shared = AltiumLink { files: l.shared_files(), ..l.clone() };
        assert_eq!((shared.shared_files(), shared.key()), (shared.files.clone(), l.key()), "saved again it is the same");
    }

    /// A project from another system names the original by a path that means nothing here.
    #[test]
    fn a_path_of_another_system_leaves_only_the_name() {
        let dir = real(&std::env::temp_dir());
        #[cfg(not(windows))]
        let others = [r"C:\Users\ann\Altium\P.PrjPcb", "C:/Users/ann/P.PrjPcb", r"\\server\ann\P.PrjPcb"];
        #[cfg(windows)]
        let others = ["/Users/ann/P.PrjPcb", "/home/ann/Altium/P.PrjPcb"];
        for other in others {
            let l = link(other, &[]).read_in(&dir);
            assert_eq!(l.path, dir.join("P.PrjPcb"), "{other}");
            assert_eq!(l.shared_from(&dir).path, Path::new("P.PrjPcb"), "{other}");
        }
    }

    /// Two projects of the same files each keep to their own, and one that was moved finds them.
    #[test]
    fn the_originals_are_found_again() {
        let root = real(&std::env::temp_dir()).join(format!("cc-altium-place-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let store = root.join("store");
        let at = |p: &str| root.join(p);
        for f in ["one/altium/P.PrjPcb", "two/altium/P.PrjPcb", "in/P.PrjPcb"] {
            std::fs::create_dir_all(at(f).parent().unwrap()).unwrap();
            std::fs::write(at(f), "[Design]\r\n").unwrap();
        }
        let save = |original: &str, project: &str| AltiumLink::now(&at(original), &[]).remember(&store, &at(project)).unwrap();
        let open = |project: &str| {
            let dir = at(project).parent().unwrap().to_path_buf();
            AltiumLink { path: "P.PrjPcb".into(), ..AltiumLink::now(&at("in/P.PrjPcb"), &[]) }.read_in(&dir).found(Some(&store), Some(&at(project))).path
        };
        save("in/P.PrjPcb", "in/P.ccprj");
        assert!(!store.exists(), "its own file says where they are");
        save("one/altium/P.PrjPcb", "one/cc/P.ccprj");
        save("two/altium/P.PrjPcb", "two/cc/P.ccprj");
        assert_eq!(open("one/cc/P.ccprj"), at("one/altium/P.PrjPcb"));
        assert_eq!(open("two/cc/P.ccprj"), at("two/altium/P.PrjPcb"));
        assert_eq!(open("in/P.ccprj"), at("in/P.PrjPcb"));
        // An export right beside the project, edited since, is not taken for the original.
        std::fs::create_dir_all(at("one/cc")).unwrap();
        std::fs::write(at("one/cc/P.PrjPcb"), "[Other]\r\n").unwrap();
        assert_eq!(open("one/cc/P.ccprj"), at("one/altium/P.PrjPcb"));
        std::fs::remove_file(at("one/cc/P.PrjPcb")).unwrap();
        // Moved with its originals, and without them.
        std::fs::rename(at("one"), at("new")).unwrap();
        assert_eq!(open("new/cc/P.ccprj"), at("new/altium/P.PrjPcb"));
        assert_eq!(open("else/deep/P.ccprj"), at("two/altium/P.PrjPcb"));
        // Not there for now, as on a disk that is not connected: the place is not forgotten.
        assert_eq!(open("one/cc/P.ccprj"), at("one/altium/P.PrjPcb"));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
