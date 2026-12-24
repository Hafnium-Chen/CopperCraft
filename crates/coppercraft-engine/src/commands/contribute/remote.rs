//! The shared library as its repository has it now, fetched into a repository made for one check
//! or send and removed after it. Nothing is read from or written to a server through the clone in
//! the library cache, so no branch, tag or setting there can add to what is sent or redirect it.

use super::super::libs::{git, git_bytes, git_env, git_output, git_within, identity, into_working_folder, too_long};
use super::address::Address;
use std::path::{Path, PathBuf};
use std::time::Duration;

type Out<T> = Result<T, String>;

pub struct Remote {
    /// Removed with everything in it when this is dropped.
    _temp: tempfile::TempDir,
    pub dir: PathBuf,
    at: Address,
    limit: Duration,
    pub branch: String,
    /// The branch's newest commit; empty for a branch the repository does not have.
    pub head: String,
    /// The commit the new one goes on top of.
    pub base: String,
    /// The folder whose git settings say who the commit is from.
    who: PathBuf,
}

/// Why the repository could not be read: it did not answer, or what was asked for is wrong.
pub enum Trouble {
    Unreachable(String),
    Refused(String),
}

/// How long the server may take for one answer.
pub const LIMIT: Duration = Duration::from_secs(30);

/// Starts the names of our folders in the temporary folder.
const OURS: &str = "coppercraft-send-";

/// Remove what sends that were killed left behind in `dir`.
fn sweep(dir: &Path, age: Duration) {
    for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        // Of the entry itself, so that a link to a folder is not one.
        let old = f.metadata().is_ok_and(|m| m.is_dir() && m.modified().is_ok_and(|t| t.elapsed().is_ok_and(|e| e > age)));
        if old && f.file_name().to_string_lossy().starts_with(OURS) { let _ = std::fs::remove_dir_all(f.path()); }
    }
}

const FETCHED: &str = "refs/coppercraft/base";

impl Remote {
    /// Fetch `branch` of `at` (its default branch when none is given; a new one starts there).
    /// `clone` lends the commits it has, to fetch less, and git settings of its own.
    pub fn open(at: Address, branch: Option<&str>, clone: &Path, limit: Duration) -> Result<Remote, Trouble> {
        let refused = |e: &str| Trouble::Refused(e.to_string());
        sweep(&std::env::temp_dir(), Duration::from_secs(24 * 3600));
        let temp = tempfile::Builder::new().prefix(OURS).tempdir().map_err(|e| Trouble::Refused(format!("cannot make a temporary folder: {e}")))?;
        let place = at.shown.clone();
        let away = |e: String| Trouble::Unreachable(format!("{place} cannot be reached ({e}); check the address, the network and your access"));
        let heads = git_within(Some(temp.path()), &["ls-remote", "--symref", "--", &at.url, "HEAD", "refs/heads/*"], &at.all(), limit).map_err(away)?;
        let tip = |branch: &str| {
            let name = format!("refs/heads/{branch}");
            heads.lines().filter_map(|l| l.split_once('\t')).find(|(id, n)| *n == name && !id.starts_with("ref: ")).map(|(id, _)| id.to_string())
        };
        let main = heads.lines().find_map(|l| l.strip_prefix("ref: refs/heads/")?.strip_suffix("\tHEAD"));
        let branch = branch.filter(|b| !b.is_empty()).or(main).ok_or_else(|| refused("the default branch cannot be told; give `branch`"))?.to_string();
        let from = if tip(&branch).is_some() { branch.as_str() } else { main.filter(|m| tip(m).is_some()).ok_or_else(|| refused("it has no commits on its default branch; give `branch`"))? };
        let long = tip(from).is_some_and(|id| id.len() > 40);

        let dir = temp.path().join("send.git");
        let bare = dir.to_string_lossy().into_owned();
        let failed = |e: String| Trouble::Refused(format!("cannot make a temporary repository: {e}"));
        git(None, &["init", "-q", "--bare", "--template=", if long { "--object-format=sha256" } else { "--object-format=sha1" }, "--", &bare]).map_err(failed)?;
        // Its own housekeeping would go on after the folder is gone.
        for (key, value) in [("gc.auto", "0"), ("maintenance.auto", "false")] {
            git(Some(&dir), &["config", key, value]).map_err(failed)?;
        }
        let objects = clone.join(".git").join("objects");
        let line = std::path::absolute(&objects).unwrap_or_default().to_string_lossy().into_owned();
        if objects.is_dir() && !line.contains(['\n', '"']) {
            std::fs::write(dir.join("objects/info/alternates"), line + "\n").map_err(|e| failed(e.to_string()))?;
        }
        let mut out = Remote { dir, at, limit, head: String::new(), base: String::new(), branch: branch.clone(), who: PathBuf::new(), _temp: temp };
        out.base = out.fetch(&out.at.url, from).map_err(away)?;
        if from == branch { out.head = out.base.clone() }
        out.who = if clone.join(".git").exists() { clone.to_path_buf() } else { out.dir.clone() };
        Ok(out)
    }

    /// Fetch one branch from `url` and nothing beside it: the commit it is at.
    fn fetch(&self, url: &str, branch: &str) -> Out<String> {
        self.ask(&["fetch", "-q", "--no-tags", "--no-recurse-submodules", "--", url, &format!("+refs/heads/{branch}:{FETCHED}")])?;
        git(Some(&self.dir), &["rev-parse", "--verify", &format!("{FETCHED}^{{commit}}")])
    }

    /// Git that goes to the server.
    fn ask(&self, args: &[&str]) -> Out<String> {
        git_within(Some(&self.dir), args, &self.at.all(), self.limit)
    }

    pub fn list(&self) -> Out<String> {
        git_output(Some(&self.dir), &["ls-tree", "-r", "-z", &self.base], None)
    }

    pub fn bytes(&self, path: &str) -> Out<Vec<u8>> {
        git_bytes(Some(&self.dir), &["cat-file", "blob", &format!("{}:{path}", self.base)], &[], None)
    }

    /// Who the commit will say made it, `Name <email>`, and whether their git signs commits.
    pub fn author(&self) -> (String, bool) {
        let mut args = identity(&self.who);
        args.extend(["var", "GIT_AUTHOR_IDENT"]);
        let name = git(Some(&self.who), &args).ok().and_then(|a| a.rfind('>').map(|i| a[..=i].to_string())).unwrap_or_default();
        (name, git(Some(&self.who), &["config", "--bool", "commit.gpgSign"]).is_ok_and(|v| v == "true"))
    }

    /// One commit with `write` (paths and whole contents) on top of the fetched one, by `author`.
    pub fn commit(&self, write: &[(String, Vec<u8>)], mode: impl Fn(&str) -> String, message: &str, author: &str) -> Out<String> {
        let dir = Some(self.dir.as_path());
        let index = self.dir.join("send-index");
        git_output(dir, &["read-tree", &self.base], Some(&index))?;
        for (path, bytes) in write {
            let oid = String::from_utf8_lossy(&git_bytes(dir, &["hash-object", "-w", "--stdin"], &[], Some(bytes))?).trim().to_string();
            git_output(dir, &["update-index", "--add", "--cacheinfo", &format!("{},{oid},{path}", mode(path))], Some(&index))?;
        }
        let tree = git_output(dir, &["write-tree"], Some(&index))?;
        let (name, email) = author.trim_end_matches('>').rsplit_once(" <").ok_or("git does not say who you are; set user.name and user.email")?;
        // In the folder with the user's settings, so that a commit is signed as theirs are, but
        // with the objects of this repository: it writes nothing there.
        let mut args = vec!["-c", "i18n.commitEncoding=UTF-8", "commit-tree", tree.trim(), "-p", &self.base, "-m", message];
        if self.author().1 { args.push("-S") }
        let objects = self.dir.join("objects");
        let env = [("GIT_OBJECT_DIRECTORY", objects.as_os_str()), ("GIT_AUTHOR_NAME", name.as_ref()), ("GIT_AUTHOR_EMAIL", email.as_ref()), ("GIT_COMMITTER_NAME", name.as_ref()), ("GIT_COMMITTER_EMAIL", email.as_ref())];
        git_env(&self.who, &args, &env)
    }

    /// Send that one commit to the one branch, at the literal address: a named remote can have
    /// another in the user's settings. Whether it arrived is looked up when git says it did not: an
    /// answer can be lost, and others can have added to it since. That is where the push went, which
    /// the user's settings can make another place than where fetches go.
    pub fn push(&self, rev: &str) -> Result<(), Pushed> {
        let to = format!("{rev}:refs/heads/{}", self.branch);
        let Err(e) = self.ask(&["-c", "push.pushOption=", "push", "-q", "--no-follow-tags", "--recurse-submodules=no", "--", &self.at.url, &to]) else { return Ok(()) };
        let stopped = too_long(&e);
        if !stopped && self.at.fetch == self.at.push && into_working_folder(&self.dir, &self.at.fetch, rev, &self.branch) { return Ok(()) }
        let Some(there) = &self.at.look else { return Err(Pushed::Unknown(e)) };
        match self.fetch(there, &self.branch) {
            Ok(now) if git(Some(&self.dir), &["merge-base", "--is-ancestor", rev, &now]).is_ok() => Ok(()),
            // The server can still be at work on what it was given.
            _ if stopped => Err(Pushed::Unknown(e)),
            Ok(now) if now != self.head => Err(Pushed::Moved),
            Ok(_) => Err(Pushed::Refused(e)),
            // A branch that is still not there did not take it.
            Err(f) if !too_long(&f) && self.ask(&["ls-remote", "--", there, "HEAD"]).is_ok() => Err(Pushed::Refused(e)),
            Err(_) => Err(Pushed::Unknown(e)),
        }
    }
}

/// Why a push did not end well.
pub enum Pushed {
    Moved,
    Refused(String),
    /// Nobody can tell whether it arrived.
    Unknown(String),
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// A bare repository with one commit on main, whose `hook` runs `script`.
    fn shared(dir: &Path, hook: &str, script: &str) -> Remote {
        let bare = dir.join("team.git");
        let g = |args: &[&str]| git(Some(&bare), args).unwrap();
        git(None, &["init", "-q", "--bare", "-b", "main", "--template=", &bare.to_string_lossy()]).unwrap();
        let tree = g(&["mktree"]);
        let first = g(&["-c", "user.name=t", "-c", "user.email=t@example.com", "commit-tree", &tree, "-m", "first"]);
        g(&["update-ref", "refs/heads/main", &first]);
        std::fs::create_dir_all(bare.join("hooks")).unwrap();
        std::fs::write(bare.join("hooks").join(hook), format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(bare.join("hooks").join(hook), std::fs::Permissions::from_mode(0o755)).unwrap();
        let url = bare.to_string_lossy().into_owned();
        let at = Address::new(url.clone(), url.clone(), url.clone(), Some(url));
        let Ok(r) = Remote::open(at, None, Path::new("/nowhere"), Duration::from_secs(3)) else { panic!("cannot open") };
        r
    }

    /// A server that takes the parts and does not answer may have them, or have them later.
    #[test]
    fn a_push_that_ran_out_of_time_is_unknown_or_found() {
        let temp = tempfile::tempdir().unwrap();
        for (hook, found) in [("pre-receive", false), ("post-receive", true)] {
            let dir = temp.path().join(hook);
            std::fs::create_dir(&dir).unwrap();
            let r = shared(&dir, hook, "sleep 40");
            let rev = r.commit(&[("a.cclib".into(), b"x".to_vec())], |_| "100644".into(), "Add A", "t <t@example.com>").unwrap();
            match r.push(&rev) {
                Ok(()) => assert!(found),
                Err(Pushed::Unknown(e)) => assert!(!found && too_long(&e), "{e}"),
                Err(_) => panic!("{hook}: said to be refused"),
            }
        }
    }

    #[test]
    fn only_our_own_old_folders_are_removed() {
        let temp = tempfile::tempdir().unwrap();
        let dir = |n: &str| { let d = temp.path().join(n); std::fs::create_dir(&d).unwrap(); d };
        let (old, new, other) = (dir("coppercraft-send-a"), dir("coppercraft-send-b"), dir("theirs"));
        std::os::unix::fs::symlink(&other, temp.path().join("coppercraft-send-c")).unwrap();
        for d in [&old, &other] {
            std::fs::File::open(d).unwrap().set_modified(std::time::SystemTime::now() - Duration::from_secs(48 * 3600)).unwrap();
        }
        sweep(temp.path(), Duration::from_secs(24 * 3600));
        assert!(!old.exists() && new.exists() && other.exists() && temp.path().join("coppercraft-send-c").exists());
    }
}
