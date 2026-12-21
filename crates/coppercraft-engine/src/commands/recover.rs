//! Getting work back after a crash, from the autosave (see `crate::autosave`).

use crate::{Command, Error, Session, params};
use serde::Deserialize;
use serde_json::json;
use std::path::PathBuf;

pub fn all() -> Vec<&'static Command> {
    vec![&PROJECT_RECOVER]
}

cmd!(PROJECT_RECOVER, "project.recover", "Recover Autosave", "Get back unsaved work after a crash: open the autosave of the project at `path` (default: the open project; none for a project never saved) with its changes marked unsaved, so the next save keeps them. With `\"discard\": true` the autosave is thrown away instead.", edits: false,
    example: json!({}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { path: Option<PathBuf>, #[serde(default)] discard: bool }
        let a: A = params("project.recover", v)?;
        let path = a.path.or_else(|| s.path.clone());
        let what = path.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "the unsaved project".into());
        if a.discard {
            crate::autosave::clear(path.as_deref());
            return Ok(json!({"discarded": true}));
        }
        let pending = crate::autosave::dir_for(path.as_deref()).join("autosave.ccprj");
        if !pending.exists() {
            return Err(Error::Refused(format!("there is no autosave for {what}; nothing to recover")));
        }
        recover(s, &pending, path)?;
        Ok(json!({"recovered": pending}))
    });

fn recover(s: &mut Session, autosave: &std::path::Path, path: Option<PathBuf>) -> crate::Result<()> {
    let p = coppercraft_model::file::open(autosave).map_err(|e| Error::Refused(format!("the autosave {} cannot be read ({e}); discard it with {{\"discard\": true}}", autosave.display())))?;
    s.replace(p, path);
    s.dirty = true;
    s.edits += 1;
    Ok(())
}
