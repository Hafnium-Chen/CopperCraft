//! Getting work back after a crash, from the autosave (see `crate::autosave`).

use crate::{Command, Error, Session, params};
use serde::Deserialize;
use serde_json::json;
use std::path::PathBuf;

pub fn all() -> Vec<&'static Command> {
    vec![&PROJECT_RECOVER]
}

cmd!(PROJECT_RECOVER, "project.recover", "Recover Autosave", "Get back unsaved work after a crash: open the autosave of the project at `path` (default: the open project; with none open, what a project that was never saved left behind) with its changes marked unsaved, so the next save keeps them. Symbols and footprints that were open with unsaved edits open again (`parts`), still unsaved: part.save keeps each. With `\"discard\": true` the autosave is thrown away instead.", edits: false, effect: Replaces,
    example: json!({}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { path: Option<PathBuf>, #[serde(default)] discard: bool }
        let a: A = params("project.recover", v)?;
        let asked = a.path.is_some();
        let path = a.path.or_else(|| s.path.clone());
        let found = crate::autosave::pending_dir(s, path.as_deref());
        if a.discard {
            match (&path, &found) {
                (Some(p), _) => crate::autosave::discard(p),
                (None, Some(dir)) => crate::autosave::remove_abandoned(s, dir),
                (None, None) => {}
            }
            return Ok(json!({"discarded": true}));
        }
        let what = path.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "the unsaved project".into());
        let Some(dir) = found else { return Err(Error::Refused(format!("there is no autosave for {what}; nothing to recover"))) };
        let project = dir.join("autosave.ccprj");
        let real = |p: &PathBuf| p.canonicalize().unwrap_or_else(|_| p.clone());
        if project.exists() {
            recover(s, &project, path.clone())?;
        } else if let Some(p) = path.as_ref().filter(|p| asked && s.path.as_ref().map(real) != Some(real(p))) {
            // Only parts were autosaved: they go on top of the project as it was saved.
            s.run_within("project.open", json!({"path": p}))?;
        }
        let parts = crate::autosave::restore_parts(s, &dir);
        if path.is_none() {
            // The work is this session's now: kept in its own autosave, and offered to no other.
            crate::autosave::write(s).map_err(Error::Refused)?;
            crate::autosave::remove_abandoned(s, &dir);
        }
        Ok(json!({"recovered": if project.exists() || path.is_none() { project } else { dir }, "parts": parts}))
    });

fn recover(s: &mut Session, autosave: &std::path::Path, path: Option<PathBuf>) -> crate::Result<()> {
    let p = coppercraft_model::file::open(autosave).map_err(|e| Error::Refused(format!("the autosave {} cannot be read ({e}); discard it with {{\"discard\": true}}", autosave.display())))?;
    let saved = if s.tracks_document_saves() {
        path.as_deref().and_then(|file| coppercraft_model::file::open(file).ok()).map(|mut p| {
            coppercraft_connect::variants::load(&mut p);
            p
        })
    } else {
        None
    };
    s.replace(p, path);
    s.restore_document_baseline(saved.as_ref());
    s.dirty = true;
    s.edits += 1;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovered_changes_are_compared_to_the_saved_file() {
        let dir = std::env::temp_dir().join(format!("cc-recovery-markers-{}", std::process::id()));
        let mut s = crate::session();
        s.run("sch.sheet.add", json!({"name": "Top"})).unwrap();
        s.run("sch.sheet.add", json!({"name": "Other"})).unwrap();
        let saved = coppercraft_model::file::save(&s.project, &dir.join("saved/project.ccprj")).unwrap();
        s.run("sch.place.text", json!({"sheet": 1, "at": [0, 0], "text": "Unsaved"})).unwrap();
        let autosave = coppercraft_model::file::save(&s.project, &dir.join("scratch/autosave.ccprj")).unwrap();

        let mut reopened = crate::session();
        reopened.track_document_saves();
        recover(&mut reopened, &autosave, Some(saved)).unwrap();
        assert!(reopened.dirty);
        assert_eq!(reopened.document_changes().sheets, [false, true]);
        let _ = std::fs::remove_dir_all(dir);
    }
}
