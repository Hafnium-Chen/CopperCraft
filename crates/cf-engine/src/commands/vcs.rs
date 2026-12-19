//! Revisions: the project folder is a git repository (no `git` program needed, except for push
//! and pull to a remote). Commit saves first, so a revision is always what is on disk; diff
//! compares objects, not lines.

use crate::{Command, Error, Result, Session, params};
use cf_model::Project;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub fn all() -> Vec<&'static Command> {
    vec![&VCS_INIT, &VCS_STATUS, &VCS_COMMIT, &VCS_LOG, &VCS_DIFF, &VCS_DISCARD, &VCS_TAG, &VCS_REMOTE_SET, &VCS_PUSH, &VCS_PULL]
}

fn refused(e: impl std::fmt::Display) -> Error {
    Error::Refused(e.to_string())
}

/// The project's main file (.ccprj or lone document), from where it was opened or saved.
fn project_file(s: &Session) -> Result<PathBuf> {
    let p = s.path.as_ref().ok_or_else(|| Error::Refused("the project has not been saved yet; run project.save with a path first".into()))?;
    cf_model::file::locate(p).map_err(refused)
}

fn repo(s: &Session) -> Result<cf_vcs::Repo> {
    cf_vcs::open(&project_file(s)?).map_err(refused)
}

/// After the first save of a new project: make a repository in its folder unless it is
/// already inside one. Returns the folder when one was made.
pub(super) fn ensure_repo(file: &Path) -> Result<Option<PathBuf>> {
    let dir = file.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    if cf_vcs::is_repo(dir) {
        return Ok(None);
    }
    cf_vcs::init(dir).map_err(|e| Error::Refused(format!("saved, but could not make a git repository in {}: {e}", dir.display())))?;
    Ok(Some(dir.to_path_buf()))
}

cmd!(VCS_INIT, "vcs.init", "Start Version Control", "Make the project's folder (or `path`) a git repository so every saved revision can be kept, compared and restored. Adds a .gitignore that skips Project Outputs/. Doing it twice is harmless.", edits: false,
    example: json!({}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { path: Option<PathBuf> }
        let a: A = params("vcs.init", v)?;
        let dir = match a.path {
            Some(p) => p,
            None => project_file(s)?.parent().map(Path::to_path_buf).unwrap_or_default(),
        };
        let r = cf_vcs::init(&dir).map_err(refused)?;
        Ok(json!({"root": r.root()}))
    });

cmd!(VCS_STATUS, "vcs.status", "Changes", "List the files that differ from the last revision (added, modified, deleted). `unsaved` is true when there are edits not yet saved to disk.", edits: false,
    example: json!({}),
    run: |s, _| {
        let r = repo(s)?;
        Ok(json!({"root": r.root(), "branch": r.branch(), "files": r.status().map_err(refused)?, "unsaved": s.dirty}))
    });

cmd!(VCS_COMMIT, "vcs.commit", "Save Revision", "Save the project, then record every file in its folder as a new revision with `message` saying what changed. The author is git's user.name and user.email, or \"Coppercraft user\".", edits: false,
    example: json!({"message": "Move R1 next to the LED"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { message: String }
        let a: A = params("vcs.commit", v)?;
        if a.message.trim().is_empty() {
            return Err(Error::Refused("vcs.commit needs a `message` saying what changed".into()));
        }
        s.run("project.save", json!({}))?;
        let c = repo(s)?.commit_all(&a.message).map_err(refused)?;
        Ok(serde_json::to_value(c).unwrap_or_default())
    });

cmd!(VCS_LOG, "vcs.log", "History", "The newest `limit` revisions (default 20), newest first, each with its id, message, author, date and the files it changed.", edits: false,
    example: json!({"limit": 10}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { limit: Option<usize> }
        let a: A = params("vcs.log", v)?;
        Ok(json!({"commits": repo(s)?.log(a.limit.unwrap_or(20)).map_err(refused)?}))
    });

cmd!(VCS_DIFF, "vcs.diff", "Compare Revisions", "What changed between two revisions, object by object: components, tracks, vias, wires, labels, pours and nets added, removed or changed, each with a one-line summary such as \"R1 moved 2.0 mm\" and a `sel` to highlight it. `from` defaults to the last revision (HEAD), `to` to the design as it is now, saved or not. Revisions are ids from vcs.log, tags, or HEAD~1.", edits: false,
    example: json!({"from": "HEAD"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { from: Option<String>, to: Option<String> }
        let a: A = params("vcs.diff", v)?;
        let (r, file) = (repo(s)?, project_file(s)?);
        let from_rev = a.from.unwrap_or_else(|| "HEAD".into());
        let from = r.project_at(&from_rev, &file).map_err(|e| {
            if r.log(1).map(|l| l.is_empty()).unwrap_or(false) { Error::Refused("there are no revisions yet; run vcs.commit first".into()) } else { refused(e) }
        })?;
        let to = match &a.to {
            Some(rev) => r.project_at(rev, &file).map_err(refused)?,
            None => s.project.clone(),
        };
        let changes: Vec<Value> = cf_vcs::diff(&from, &to).into_iter().map(|c| {
            let sel = sel(if c.change == cf_vcs::ChangeKind::Removed { &from } else { &to }, &c);
            let mut v = serde_json::to_value(&c).unwrap_or_default();
            if let (Some(sel), Some(o)) = (sel, v.as_object_mut()) {
                o.insert("sel".into(), sel);
            }
            v
        }).collect();
        Ok(json!({"from": from_rev, "to": a.to.unwrap_or_else(|| "working".into()), "changes": changes}))
    });

/// The selection reference for a changed object, in the project it exists in.
fn sel(p: &Project, c: &cf_vcs::Change) -> Option<Value> {
    let (id, doc) = (c.id?, c.doc?);
    match c.on {
        "sheet" => p.sheets.iter().position(|x| x.id == doc).map(|i| json!({"in": "sheet", "sheet": i, "id": id})),
        "board" => p.boards.iter().position(|x| x.id == doc).map(|i| json!({"in": "board", "board": i, "id": id})),
        _ => None,
    }
}

cmd!(VCS_DISCARD, "vcs.discard", "Discard Changes", "Throw away every change since the last revision: modified and deleted files are put back as they were and the project is reopened. New files are left alone. This cannot be undone.", edits: false,
    example: json!({}),
    run: |s, _| {
        let (r, file) = (repo(s)?, project_file(s)?);
        let restored = r.discard().map_err(refused)?;
        let p = cf_model::file::open(&file).map_err(refused)?;
        s.replace(p, Some(file));
        Ok(json!({"restored": restored}))
    });

cmd!(VCS_TAG, "vcs.tag", "Tag Revision", "Give the last revision (or `rev`) a name such as \"v1.0\" or \"sent-to-fab\", so it can be found and compared later.", edits: false,
    example: json!({"name": "v1.0"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { name: String, rev: Option<String> }
        let a: A = params("vcs.tag", v)?;
        let id = repo(s)?.tag(&a.name, a.rev.as_deref()).map_err(refused)?;
        Ok(json!({"name": a.name, "id": id}))
    });

cmd!(VCS_REMOTE_SET, "vcs.remote.set", "Set Remote", "Say where the shared copy of the project lives, so vcs.push and vcs.pull can exchange revisions with it: an SSH address (git@server:team/board.git), an https address, or a folder. An empty `url` removes it; no `url` just shows the current one. Logins come from your SSH agent or git's credential helper; Coppercraft never asks for a password.", edits: false,
    example: json!({"url": "git@git.example.com:team/led-board.git"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { url: Option<String> }
        let a: A = params("vcs.remote.set", v)?;
        let r = repo(s)?;
        let url = match a.url {
            Some(u) => r.set_remote(&u).map_err(refused)?,
            None => r.remote_url(),
        };
        Ok(json!({"remote": cf_vcs::REMOTE, "url": url}))
    });

cmd!(VCS_PUSH, "vcs.push", "Push", "Send this branch's revisions to the remote (vcs.remote.set) so others can pull them. Only committed revisions go; `uncommitted` counts the changed files that stay here until vcs.commit. Refused, with the fix, when the remote has revisions you have not pulled yet.", edits: false,
    example: json!({}),
    run: |s, _| {
        let p = repo(s)?.push().map_err(refused)?;
        Ok(serde_json::to_value(p).unwrap_or_default())
    });

cmd!(VCS_PULL, "vcs.pull", "Pull", "Fetch the remote's new revisions and merge them into yours. Schematics and boards merge object by object, so edits to different parts, tracks or wires never conflict. When the same object was changed on both sides nothing changes and `conflicts` lists each one per file; pull again with `prefer`: \"ours\" or \"theirs\" to settle them all that way. Needs every change committed first. The project is reopened after a merge.", edits: false,
    example: json!({}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { prefer: Option<String> }
        let a: A = params("vcs.pull", v)?;
        if s.dirty {
            return Err(Error::Refused("there are unsaved edits; commit them first (vcs.commit), or discard them, then pull".into()));
        }
        let (r, file) = (repo(s)?, project_file(s)?);
        let p = r.pull(a.prefer.as_deref()).map_err(refused)?;
        if !p.files.is_empty() {
            let project = cf_model::file::open(&file).map_err(|e| refused(format!("pulled, but the merged project does not open: {e}")))?;
            s.replace(project, Some(file));
        }
        Ok(serde_json::to_value(p).unwrap_or_default())
    });
