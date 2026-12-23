//! System git for library repositories: it never asks for a password and never forces a push.

pub(crate) use coppercraft_vcs::redact;
use std::ffi::OsStr;
use std::path::Path;

type Out<T> = Result<T, String>;

/// Run system git (never prompting for a password), returning stdout or its first error line.
pub(crate) fn git(dir: Option<&Path>, args: &[&str]) -> Out<String> {
    git_output(dir, args, None).map(|text| text.trim().to_string())
}

pub(crate) fn git_output(dir: Option<&Path>, args: &[&str], index: Option<&Path>) -> Out<String> {
    let env: Vec<_> = index.iter().map(|i| ("GIT_INDEX_FILE", i.as_os_str())).collect();
    String::from_utf8(git_bytes(dir, args, &env, None)?).map_err(|_| "Git returned a non-UTF-8 path or result".into())
}

/// [`git`] with these environment variables.
pub(crate) fn git_env(dir: &Path, args: &[&str], env: &[(&str, &OsStr)]) -> Out<String> {
    git_bytes(Some(dir), args, env, None).map(|out| String::from_utf8_lossy(&out).trim().to_string())
}

/// Git's stdout as it is, with `input` on its stdin.
pub(crate) fn git_bytes(dir: Option<&Path>, args: &[&str], env: &[(&str, &OsStr)], input: Option<&[u8]>) -> Out<Vec<u8>> {
    use std::io::{Seek, Write};
    let mut c = std::process::Command::new("git");
    if let Some(d) = dir {
        c.arg("-C").arg(d);
    }
    c.envs(env.iter().copied());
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
    Err(err.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with("To ")).map_or_else(|| "git failed".into(), redact))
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
    let Err(e) = git(Some(dir), &["push", "-q", "--no-follow-tags", "origin", &format!("{rev}:refs/heads/{branch}")]) else { return Ok(()) };
    if into_working_folder(dir, url, rev, branch) { Ok(()) } else { Err(e) }
}

/// Bring commit `rev` of `dir` into `url`, when that is a folder on this computer with `branch`
/// checked out and no changes of its own: git takes no push there.
pub(crate) fn into_working_folder(dir: &Path, url: &str, rev: &str, branch: &str) -> bool {
    let work = Path::new(url);
    work.join(".git").exists()
        && git(Some(work), &["symbolic-ref", "--short", "HEAD"]).is_ok_and(|b| b == branch)
        && git(Some(work), &["status", "--porcelain", "--untracked-files=no"]).is_ok_and(|st| st.is_empty())
        && git(Some(work), &["fetch", "-q", "--no-tags", &dir.to_string_lossy(), rev]).is_ok()
        && git(Some(work), &["merge", "-q", "--ff-only", rev]).is_ok()
}
