//! System git for library repositories: it never asks for a password and never forces a push.

use std::path::Path;

type Out<T> = Result<T, String>;

/// Run system git (never prompting for a password), returning stdout or its first error line.
pub(crate) fn git(dir: Option<&Path>, args: &[&str]) -> Out<String> {
    git_output(dir, args, None).map(|text| text.trim().to_string())
}

pub(crate) fn git_output(dir: Option<&Path>, args: &[&str], index: Option<&Path>) -> Out<String> {
    String::from_utf8(git_bytes(dir, args, index, None)?).map_err(|_| "Git returned a non-UTF-8 path or result".into())
}

/// Git's stdout as it is, with `input` on its stdin.
pub(crate) fn git_bytes(dir: Option<&Path>, args: &[&str], index: Option<&Path>, input: Option<&[u8]>) -> Out<Vec<u8>> {
    use std::io::{Seek, Write};
    let mut c = std::process::Command::new("git");
    if let Some(d) = dir {
        c.arg("-C").arg(d);
    }
    if let Some(index) = index {
        c.env("GIT_INDEX_FILE", index);
    }
    if let Some(input) = input {
        let file = || -> std::io::Result<std::fs::File> {
            let mut f = tempfile::tempfile()?;
            f.write_all(input)?;
            f.rewind()?;
            Ok(f)
        };
        c.stdin(file().map_err(|e| format!("cannot write a temporary file: {e}"))?);
    }
    let out = c.args(args).env("GIT_TERMINAL_PROMPT", "0").output().map_err(|e| format!("cannot run git ({e}); install git and try again"))?;
    if out.status.success() {
        return Ok(out.stdout);
    }
    // A push starts its complaint with where it was going, which says nothing about why.
    let err = String::from_utf8_lossy(&out.stderr);
    Err(err.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with("To ")).unwrap_or("git failed").to_string())
}

/// The arguments that give a commit the user's own git identity, or CopperCraft's when git has none.
pub(crate) fn identity(dir: &Path) -> Vec<&'static str> {
    if git(Some(dir), &["config", "user.email"]).is_err() { vec!["-c", "user.name=CopperCraft", "-c", "user.email=library@coppercraft.invalid"] } else { vec![] }
}

/// Write a commit of `tree` on `parent`, signed when the user's git signs its commits.
pub(crate) fn commit_tree(dir: &Path, tree: &str, parent: &str, message: &str) -> Out<String> {
    let mut args = identity(dir);
    args.extend(["commit-tree", tree, "-p", parent, "-m", message]);
    if git(Some(dir), &["config", "--bool", "commit.gpgSign"]).is_ok_and(|value| value == "true") {
        args.push("-S");
    }
    git(Some(dir), &args)
}

/// The repository's default branch, as last fetched.
pub(crate) fn default_branch(dir: &Path) -> Out<String> {
    git(Some(dir), &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"]).map(|h| h.trim_start_matches("origin/").to_string())
}

/// The commit `branch` was at when last fetched, if the repository has it.
pub(crate) fn branch_tip(dir: &Path, branch: &str) -> Option<String> {
    git(Some(dir), &["rev-parse", "--verify", "--quiet", &format!("refs/remotes/origin/{branch}^{{commit}}")]).ok()
}

/// Send commit `rev` of the checkout `dir` to `branch` of `url`, its origin. Git refuses when the
/// branch has a commit that `rev` does not follow. A local working folder with the branch checked
/// out takes the commit by fast-forward instead.
pub(crate) fn push(dir: &Path, url: &str, rev: &str, branch: &str) -> Out<()> {
    let Err(e) = git(Some(dir), &["push", "-q", "origin", &format!("{rev}:refs/heads/{branch}")]) else { return Ok(()) };
    let work = Path::new(url);
    let taken = work.join(".git").exists()
        && git(Some(work), &["symbolic-ref", "--short", "HEAD"]).is_ok_and(|b| b == branch)
        && git(Some(work), &["status", "--porcelain", "--untracked-files=no"]).is_ok_and(|st| st.is_empty())
        && git(Some(work), &["fetch", "-q", &dir.to_string_lossy(), rev]).is_ok()
        && git(Some(work), &["merge", "-q", "--ff-only", rev]).is_ok();
    if taken { Ok(()) } else { Err(e) }
}
