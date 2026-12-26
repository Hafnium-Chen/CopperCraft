//! Where a library's address leads, and whether the person at this computer agreed to it. The
//! address comes from the project, which may come from someone else, so git is not started against
//! it before a yes. What was agreed to is kept in the user's own CopperCraft folder.

use super::super::libs::{git, refuse, shown};
use super::words::unseen;
use crate::{Result, Session};
use coppercraft_model::LibraryPin;
use coppercraft_model::file::sha256_hex;
use std::path::{Path, PathBuf};

pub struct Address {
    /// What git is given: the literal address, or a whole path.
    pub url: String,
    /// Where git goes for it after its own rewriting (`url.<base>.insteadOf`).
    pub fetch: String,
    pub push: String,
    /// What a fetch is given to look where `push` went; none when git would go elsewhere for it.
    pub look: Option<String>,
    /// The same, as it may be shown: what a person agrees to.
    pub shown: String,
    /// What a yes is remembered by: the whole address, without the parts that may be secret.
    pub key: String,
}

/// Said of an address with more to it than is shown.
const HIDDEN: &str = " (with a sign-in or a query that is not shown)";

impl Address {
    /// Work out where the library `pin` is, without going there.
    pub fn of(pin: &LibraryPin) -> Result<Address> {
        let odd = || refuse(format!("the address of library {0} cannot be read safely: it could lead elsewhere than it seems to. Nothing was contacted. Take the library off the project (library.remove {{name: \"{0}\"}}) and add it again with the address its owner gives you (library.add)", pin.name));
        if !plain(&pin.url) { return Err(odd()) }
        let failed = |e: String| refuse(format!("library {}: cannot tell where its address leads ({e})", pin.name));
        // A remote with a name nobody has settings for, in a repository of its own.
        let temp = tempfile::tempdir().map_err(|e| failed(e.to_string()))?;
        let dir = Some(temp.path());
        let name = format!("send{}", temp.path().file_name().unwrap_or_default().to_string_lossy().replace(|c: char| !c.is_ascii_alphanumeric(), ""));
        git(None, &["init", "-q", "--bare", "--template=", "--", &temp.path().to_string_lossy()]).map_err(failed)?;
        git(dir, &["config", &format!("remote.{name}.url"), &pin.url]).map_err(failed)?;
        let mut fetch = git(dir, &["remote", "get-url", &name]).map_err(failed)?;
        let mut push = git(dir, &["remote", "get-url", "--push", &name]).map_err(failed)?;
        let there = if push == fetch { None } else {
            git(dir, &["config", &format!("remote.{name}.url"), &push]).map_err(failed)?;
            Some(git(dir, &["remote", "get-url", &name]).map_err(failed)?)
        };
        let mut url = pin.url.clone();
        if fetch == url && is_path(&url) {
            // A path is from where the program runs, not from a temporary folder.
            let whole = std::path::absolute(&url).map_or_else(|_| url.clone(), |p| p.to_string_lossy().into_owned());
            if push == url { push.clone_from(&whole) }
            fetch.clone_from(&whole);
            url = whole;
        }
        if !plain(&fetch) || !plain(&push) { return Err(odd()) }
        let look = there.map_or(Some(url.clone()), |t| (t == push).then_some(t));
        Ok(Address::new(url, fetch, push, look))
    }

    pub fn new(url: String, fetch: String, push: String, look: Option<String>) -> Address {
        let one = |url: &str| {
            // The user name of ssh is no secret, and there is no password in it.
            let open = url.strip_prefix("ssh://").is_some_and(|r| !r[..r.find('@').unwrap_or(0)].contains([':', '/', '%']) && !r.contains(['?', '#', ';']));
            if open || shown(url) == url { url.to_string() } else { shown(url) + HIDDEN }
        };
        let shown = if fetch == push { one(&fetch) } else { format!("{}, sending to {}", one(&fetch), one(&push)) };
        let key = if shown.contains(HIDDEN) { format!("{shown}\t{}", sha256_hex(format!("{fetch}\n{push}").as_bytes())) } else { shown.clone() };
        Address { url, fetch, push, look, shown, key }
    }

    /// Every form of it that git may name.
    pub fn all(&self) -> [&str; 3] {
        [&self.url, &self.fetch, &self.push]
    }

    /// Whether the person at this computer agreed to it before.
    pub fn known(&self, s: &Session) -> bool {
        std::fs::read_to_string(list(s)).is_ok_and(|t| t.lines().any(|l| l == self.key))
    }

    pub fn approve(&self, s: &Session) -> Result<()> {
        if self.known(s) { return Ok(()) }
        let file = list(s);
        let add = || -> std::io::Result<()> {
            if let Some(dir) = file.parent() { std::fs::create_dir_all(dir)? }
            let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&file)?;
            std::io::Write::write_all(&mut f, format!("{}\n", self.key).as_bytes())
        };
        add().map_err(|e| refuse(format!("cannot note in {} that the address may be used ({e}); make that file writable and try again", file.display())))
    }
}

/// One address to a line. Beside the library cache when that was moved for a session, as tests do.
fn list(s: &Session) -> PathBuf {
    let usual = s.cache == coppercraft_engine_core::library_cache();
    if usual { coppercraft_engine_core::app_data().join("approved-libraries.txt") } else { s.cache.with_file_name("approved-libraries.txt") }
}

/// A path on this computer, by how it is written: looking for it could already go to a server.
fn is_path(url: &str) -> bool {
    let first = url.split('/').next().unwrap_or("");
    let drive = first.len() > 1 && first.as_bytes()[1] == b':' && first.as_bytes()[0].is_ascii_alphabetic() && url[2..].starts_with(['/', '\\']);
    drive || !first.contains(':')
}

/// Whether a person and git read the same place in the address.
fn plain(url: &str) -> bool {
    if url.trim().is_empty() || url.starts_with('-') || url.chars().any(|c| c.is_control() || unseen(c)) {
        return false;
    }
    // `ext::sh -c x` runs a program.
    if url.split_once("::").is_some_and(|(helper, _)| helper.bytes().all(|c| c.is_ascii_alphanumeric() || b"+-.".contains(&c))) {
        return false;
    }
    let Some((scheme, rest)) = url.split_once("://") else { return true };
    if scheme.eq_ignore_ascii_case("file") { return Path::new(rest).has_root() }
    let (place, path) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    let host = place.rsplit('@').next().unwrap_or("");
    let later = place == host && path.match_indices('@').any(|(i, _)| !path[..i].ends_with('/'));
    !host.is_empty() && !host.starts_with(':') && !host.contains('%') && place.matches('@').count() < 2 && !later && !place.contains(|c: char| c.is_whitespace() || "\\\"'`<>".contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_told_from_an_address_by_how_it_is_written() {
        for yes in ["/srv/a.git", "a/b.git", "../a", "C:/parts/a", "C:\\parts\\a"] { assert!(is_path(yes), "{yes}") }
        for no in ["https://h.example/a", "git@h.example:a.git", "h:a", "ssh://h/a"] { assert!(!is_path(no), "{no}") }
    }

    #[test]
    fn ordinary_addresses_can_be_used() {
        for yes in ["https://h.example/a.git", "https://sam:pw@h.example:8443/@scope/a", "git@h.example:team/a.git", "ssh://git@h.example/a", "http://[::1]:80/a", "[::1]:a", "file:///srv/a", "/srv/a b.git"] { assert!(plain(yes), "{yes}") }
        for no in ["file://nas/a", "fd::3", "https://h%2ex/a", "https://a b/c", "", " "] { assert!(!plain(no), "{no}") }
    }

    #[test]
    fn what_is_shown_has_no_secret_and_says_so() {
        let at = |u: &str| Address::new(u.into(), u.into(), u.into(), None);
        for whole in ["ssh://git@h.example/a.git", "git@h.example:a.git", "https://h.example/a.git", "/srv/a.git"] { assert_eq!((at(whole).shown, at(whole).key), (whole.to_string(), whole.to_string())) }
        for more in ["https://sam:S3CRET@h.example/a", "ssh://sam:S3CRET@h.example/a", "ssh://sam%3AS3CRET@h.example/a", "https://S3CRET@h.example/ssh://a", "https://h.example/a?key=S3CRET"] {
            let a = at(more);
            assert!(a.shown.ends_with(HIDDEN) && !a.key.contains("S3CRET") && a.key != at(&more.replace("S3", "S4")).key, "{}", a.key);
        }
    }
}
