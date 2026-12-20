//! Save As: the project to a new place, bringing the other files of its folder along.

use super::vcs;
use crate::{Command, Error, params};
use serde::Deserialize;
use serde_json::json;
use std::path::{Path, PathBuf};

pub fn all() -> Vec<&'static Command> {
    vec![&PROJECT_SAVE_AS]
}

/// Folders and files of a project folder that Save As does not copy: git's own data, autosaves,
/// generated outputs, and the design files and models the save writes fresh.
fn skip(name: &str, top: bool) -> bool {
    matches!(name, ".git" | ".coppercraft" | "Project Outputs")
        || (top && (name == "models" || [".ccprj", ".ccsch", ".ccpcb"].iter().any(|x| name.ends_with(x))))
}

/// Copy `from` into `to` without overwriting anything there; returns the files copied.
fn copy_tree(from: &Path, to: &Path, avoid: &Path, top: bool, copied: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let (src, name) = (e.path(), e.file_name().to_string_lossy().into_owned());
        if skip(&name, top) || src.canonicalize().is_ok_and(|c| c == avoid) {
            continue;
        }
        let dst = to.join(&name);
        if e.file_type()?.is_dir() {
            std::fs::create_dir_all(&dst)?;
            copy_tree(&src, &dst, avoid, false, copied)?;
        } else if !dst.exists() {
            std::fs::copy(&src, &dst)?;
            copied.push(dst);
        }
    }
    Ok(())
}

cmd!(PROJECT_SAVE_AS, "project.save_as", "Save Project As", "Save the project under a new name or in a new folder (`path`: a .ccprj, or a folder for <name>.ccprj) and carry on working there. Everything else in the old project folder (libraries, notes, output job settings) is copied along, except its git history, autosaves and Project Outputs; files already at the new place are kept. A new folder outside any git repository becomes one.", edits: false,
    example: json!({"path": "/path/to/copy/design.ccprj"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { path: PathBuf }
        let a: A = params("project.save_as", v)?;
        let old_dir = s.path.as_deref().and_then(|p| cf_model::file::locate(p).ok()).and_then(|f| f.parent().map(Path::to_path_buf)).and_then(|d| d.canonicalize().ok());
        let old = s.path.clone();
        let old_lib = s.project_lib_path();
        s.project.libraries.retain(|l| !(l.name == "project" && l.url.is_empty()));
        if let Some(dir) = a.path.parent().filter(|d| !d.as_os_str().is_empty() && a.path.extension().is_some()) {
            std::fs::create_dir_all(dir).map_err(|e| Error::Refused(format!("could not make the folder {}: {e}", dir.display())))?;
        } else if a.path.extension().is_none() {
            std::fs::create_dir_all(&a.path).map_err(|e| Error::Refused(format!("could not make the folder {}: {e}", a.path.display())))?;
        }
        super::name_from_path(s, &a.path);
        let path = cf_model::file::save(&s.project, &a.path).map_err(|e| Error::Refused(e.to_string()))?;
        let new_dir = path.parent().unwrap_or(Path::new(".")).canonicalize().unwrap_or_else(|_| path.parent().unwrap_or(Path::new(".")).to_path_buf());
        let mut copied = vec![];
        if let Some(old_dir) = old_dir.filter(|d| *d != new_dir) {
            copy_tree(&old_dir, &new_dir, &new_dir, true, &mut copied)
                .map_err(|e| Error::Refused(format!("saved to {}, but copying the other files from {} stopped: {e}", path.display(), old_dir.display())))?;
        }
        if let Some(name) = old_lib.as_ref().and_then(|l| l.file_name()) {
            // The old project's own library is rewritten under the new name below; its copy is not kept.
            let stray = new_dir.join(name);
            if copied.contains(&stray) {
                std::fs::remove_file(&stray).ok();
                copied.retain(|c| *c != stray);
            }
        }
        crate::autosave::clear(old.as_deref());
        crate::autosave::clear(Some(&path));
        s.path = Some(path.clone());
        s.dirty = false;
        super::save_project_lib(s, &path)?;
        s.load_project_parts();
        let repo = vcs::ensure_repo(&path)?;
        Ok(json!({"path": path, "copied": copied, "new_repository": repo}))
    });
