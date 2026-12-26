//! The logo and pictures a project names whose files are not there: it opens without them, and a
//! save keeps naming them, so they are back once their files are.

use super::{Error, IMAGE_DIR, LOGO_FILE, Read, read_bytes, relative};
use crate::{Project, sch};
use std::collections::BTreeMap;
use std::path::Path;

/// The logo or picture that the `.ccprj` in `dir` has at `path`; None when the file is not there
/// and the project opens without it. One with a name no save gives is still needed: a save could
/// not name it again.
pub(super) fn read_picture(read: Read, dir: &Path, path: &str) -> Result<Option<Vec<u8>>, Error> {
    let may_miss = path == LOGO_FILE || path.strip_prefix(IMAGE_DIR).and_then(|p| p.strip_prefix('/')?.strip_suffix(".png")).is_some_and(is_hash);
    match read(&dir.join(relative(path)?)) {
        Ok(png) => Ok(Some(png)),
        Err(e) if may_miss && e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        // For its message.
        Err(_) => read_bytes(read, dir, path).map(Some),
    }
}

fn is_hash(name: &str) -> bool {
    name.len() == 64 && name.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The logo and pictures that `project` was opened without, by path from its folder, each with
/// the names of the sheets that show it (none for the logo).
pub fn missing_pictures(project: &Project) -> BTreeMap<String, Vec<String>> {
    let mut out = BTreeMap::new();
    if project.logo_missing && project.logo.is_empty() {
        out.insert(LOGO_FILE.to_string(), vec![]);
    }
    for sheet in &project.sheets {
        for item in &sheet.items {
            if let sch::Kind::Image(m) = &item.kind && is_hash(&m.hash) && !project.images.contains_key(&m.hash) {
                let on: &mut Vec<String> = out.entry(format!("{IMAGE_DIR}/{}.png", m.hash)).or_default();
                if on.last() != Some(&sheet.name) {
                    on.push(sheet.name.clone());
                }
            }
        }
    }
    out
}
