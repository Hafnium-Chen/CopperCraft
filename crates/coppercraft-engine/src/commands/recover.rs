//! Getting work back after a crash, from the autosave (see `crate::autosave`).

use crate::{Command, Error, Session, params};
use serde::Deserialize;
use serde_json::json;
use std::path::PathBuf;

pub fn all() -> Vec<&'static Command> {
    vec![&PROJECT_RECOVER]
}

cmd!(PROJECT_RECOVER, "project.recover", "Recover Autosave", "Get back unsaved work after a crash: open the autosave of the project at `path` (default: the open project; with none open, what a project that was never saved left behind) with its changes marked unsaved, so the next save keeps them. Symbols and footprints that were open with unsaved edits open again (`parts`), still unsaved: part.save keeps each. Parts open from another project are closed without saving; `parts_closed` lists them. With `\"discard\": true` the autosave is thrown away instead. An agent attached to the open window is refused while there is unsaved work, unless it adds `\"discard_unsaved\": true`.", edits: false, effect: Replaces,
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
        let other = path.is_none() || (asked && s.path.as_ref().map(real) != path.as_ref().map(real));
        // Parts outlive a save of the project: an autosaved project older than its files stays out of their way.
        let pending = crate::autosave::pending(s, path.as_deref());
        // One that waited through a save is older than the files, and still what was asked for.
        let waited = crate::autosave::waiting(s, &dir).is_some_and(|w| w.project);
        let newer = project.exists() && (waited || pending.is_none_or(|p| p.autosave == project || p.parts.is_empty()));
        let mut closed = vec![];
        if newer {
            closed = recover(s, &project, path.clone(), other)?;
        } else if let Some(p) = path.as_ref().filter(|_| other) {
            // Only parts were autosaved: they go on top of the project as it was saved.
            let opened = s.run_within("project.open", json!({"path": p}))?;
            closed = opened["parts_closed"].as_array().into_iter().flatten().filter_map(|id| Some(id.as_str()?.to_string())).collect();
        }
        let parts = crate::autosave::restore_parts(s, &dir);
        s.waiting = None;
        if path.is_none() {
            // The work is this session's now: kept in its own autosave, and offered to no other.
            crate::autosave::write(s).map_err(Error::Refused)?;
            crate::autosave::remove_abandoned(s, &dir);
        }
        let mut out = json!({"recovered": if newer { project } else { dir }, "parts": parts});
        if !closed.is_empty() {
            out["parts_closed"] = json!(closed);
        }
        Ok(out)
    });

/// Open the autosaved project over the session's. `other`: it is another project than the open
/// one, whose parts are closed; returns their ids.
fn recover(s: &mut Session, autosave: &std::path::Path, path: Option<PathBuf>, other: bool) -> crate::Result<Vec<String>> {
    let p = coppercraft_model::file::open(autosave).map_err(|e| Error::Refused(format!("the autosave {} cannot be read ({e}); discard it with {{\"discard\": true}}", autosave.display())))?;
    let saved = if s.tracks_document_saves() {
        path.as_deref().and_then(|file| coppercraft_model::file::open(file).ok()).map(|mut p| {
            coppercraft_connect::variants::load(&mut p);
            p
        })
    } else {
        None
    };
    let closed = if other { super::close_parts(s) } else { vec![] };
    s.replace(p, path);
    s.restore_document_baseline(saved.as_ref());
    s.dirty = true;
    s.edits += 1;
    Ok(closed)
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
        recover(&mut reopened, &autosave, Some(saved), true).unwrap();
        assert!(reopened.dirty);
        assert_eq!(reopened.document_changes().sheets, [false, true]);
        let _ = std::fs::remove_dir_all(dir);
    }
}
