//! The shared library as its repository has it now, fetched into a repository made for one check
//! or send and removed after it. Nothing is read from or written to a server through the clone in
//! the library cache, so no branch, tag or setting there can add to what is sent or redirect it.

use super::super::libs::{git, git_bytes, git_env, git_output, identity, into_working_folder, redact};
use std::path::{Path, PathBuf};

type Out<T> = Result<T, String>;

pub struct Remote {
    /// Removed with everything in it when this is dropped.
    _temp: tempfile::TempDir,
    pub dir: PathBuf,
    url: String,
    /// Where git pushes to for this address, as it may be shown.
    pub shown: String,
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

const FETCHED: &str = "refs/coppercraft/base";

impl Remote {
    /// Fetch `branch` of `url` (its default branch when none is given; a new one starts there).
    /// `clone` lends the commits it has, to fetch less, and git settings of its own.
    pub fn open(url: &str, branch: Option<&str>, clone: &Path) -> Result<Remote, Trouble> {
        let refused = |e: &str| Trouble::Refused(e.to_string());
        let temp = tempfile::tempdir().map_err(|e| Trouble::Refused(format!("cannot make a temporary folder: {e}")))?;
        // A path is from where the program runs, not from the temporary folder.
        let url = if Path::new(url).exists() { std::path::absolute(url).map_or_else(|_| url.to_string(), |p| p.to_string_lossy().into_owned()) } else { url.to_string() };
        let away = |e: String| Trouble::Unreachable(format!("{} cannot be reached ({e}); check the address, the network and your access", redact(&url)));
        let heads = git(Some(temp.path()), &["ls-remote", "--symref", "--", &url, "HEAD", "refs/heads/*"]).map_err(away)?;
        let tip = |branch: &str| {
            let name = format!("refs/heads/{branch}");
            heads.lines().filter_map(|l| l.split_once('\t')).find(|(id, n)| *n == name && !id.starts_with("ref: ")).map(|(id, _)| id.to_string())
        };
        let main = heads.lines().find_map(|l| l.strip_prefix("ref: refs/heads/")?.strip_suffix("\tHEAD"));
        let branch = branch.filter(|b| !b.is_empty()).or(main).ok_or_else(|| refused("the default branch cannot be told; give `branch`"))?.to_string();
        let from = if tip(&branch).is_some() { branch.as_str() } else { main.filter(|m| tip(m).is_some()).ok_or_else(|| refused("it has no commits on its default branch; give `branch`"))? };
        let long = tip(from).is_some_and(|id| id.len() > 40);

        let dir = temp.path().join("send.git");
        let at = dir.to_string_lossy().into_owned();
        let failed = |e: String| Trouble::Refused(format!("cannot make a temporary repository: {e}"));
        git(None, &["init", "-q", "--bare", "--template=", if long { "--object-format=sha256" } else { "--object-format=sha1" }, "--", &at]).map_err(failed)?;
        // Its own housekeeping would go on after the folder is gone.
        for (key, value) in [("gc.auto", "0"), ("maintenance.auto", "false"), ("remote.origin.url", url.as_str())] {
            git(Some(&dir), &["config", key, value]).map_err(failed)?;
        }
        let objects = clone.join(".git").join("objects");
        let line = std::path::absolute(&objects).unwrap_or_default().to_string_lossy().into_owned();
        if objects.is_dir() && !line.contains(['\n', '"']) {
            std::fs::write(dir.join("objects/info/alternates"), line + "\n").map_err(|e| failed(e.to_string()))?;
        }
        let shown = git(Some(&dir), &["remote", "get-url", "--push", "origin"]).map_err(failed)?;
        let mut out = Remote { dir, shown: redact(&shown), url, head: String::new(), base: String::new(), branch: branch.clone(), who: PathBuf::new(), _temp: temp };
        out.base = out.fetch(from).map_err(|e| Trouble::Unreachable(format!("{} cannot be reached ({e}); check the address, the network and your access", redact(&out.url))))?;
        if from == branch { out.head = out.base.clone() }
        out.who = if clone.join(".git").exists() { clone.to_path_buf() } else { out.dir.clone() };
        Ok(out)
    }

    /// Fetch one branch and nothing beside it: the commit it is at.
    fn fetch(&self, branch: &str) -> Out<String> {
        git(Some(&self.dir), &["fetch", "-q", "--no-tags", "--no-recurse-submodules", "--", &self.url, &format!("+refs/heads/{branch}:{FETCHED}")])?;
        git(Some(&self.dir), &["rev-parse", "--verify", &format!("{FETCHED}^{{commit}}")])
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

    /// Send that one commit to the one branch. Whether it arrived is looked up when git says it
    /// did not: an answer can be lost, and others can have added to it since.
    pub fn push(&self, rev: &str) -> Result<(), Pushed> {
        let to = format!("{rev}:refs/heads/{}", self.branch);
        let sent = git(Some(&self.dir), &["-c", "push.pushOption=", "push", "-q", "--no-follow-tags", "--recurse-submodules=no", "--", &self.url, &to]);
        let Err(e) = sent.or_else(|e| if into_working_folder(&self.dir, &self.url, rev, &self.branch) { Ok(String::new()) } else { Err(e) }) else { return Ok(()) };
        match self.fetch(&self.branch) {
            Ok(now) if git(Some(&self.dir), &["merge-base", "--is-ancestor", rev, &now]).is_ok() => Ok(()),
            Ok(now) if now != self.head => Err(Pushed::Moved),
            Ok(_) => Err(Pushed::Refused(e)),
            // A branch that is still not there did not take it.
            Err(_) if git(Some(&self.dir), &["ls-remote", "--", &self.url, "HEAD"]).is_ok() => Err(Pushed::Refused(e)),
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
