//! Pinned libraries: a `.cclib` kept in a git repository, checked out once into a cache shared
//! by every project (`cache`), pinned by commit in the `.ccprj`. The cache is only for
//! searching and placing new parts; a project opens without it because its own `<project>.cclib`
//! already holds every part the design uses.

use super::library::part_diff;
use crate::{Command, Error, Result, Session, params};
use coppercraft_model::LibraryPin;
use serde::Deserialize;
use serde_json::json;
use std::path::{Path, PathBuf};

pub fn all() -> Vec<&'static Command> {
    vec![&LIB_ADD, &LIB_UPDATE, &LIB_REMOVE]
}

/// Run system git (never prompting for a password), returning stdout or its first error line.
fn git(dir: Option<&Path>, args: &[&str]) -> std::result::Result<String, String> {
    let mut c = std::process::Command::new("git");
    if let Some(d) = dir {
        c.arg("-C").arg(d);
    }
    let out = c.args(args).env("GIT_TERMINAL_PROMPT", "0").output().map_err(|e| format!("cannot run git ({e}); install git and try again"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        Err(err.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("git failed").to_string())
    }
}

fn refuse(e: String) -> Error {
    Error::Refused(e)
}

fn check_name(name: &str) -> Result<()> {
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)) || name.starts_with('.') {
        return Err(refuse(format!("`{name}` is not a usable library name; use letters, digits, `-`, `_` or `.` (for example \"team-parts\")")));
    }
    Ok(())
}

fn check_path(path: &str) -> Result<()> {
    let p = Path::new(path);
    if path.is_empty() || p.is_absolute() || p.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        return Err(refuse(format!("`path` is the .cclib file inside the repository (\"parts.cclib\", \"libs/team.cclib\"), a folder in it whose .cclib files all load (\"passives\"), or \".\" for every .cclib in it; not `{path}`")));
    }
    Ok(())
}

/// Whether a pin's `path` names a folder of libraries rather than one .cclib file.
pub(crate) fn is_folder(path: &str) -> bool {
    Path::new(path).extension().is_none_or(|e| e != coppercraft_parts::cclib::EXT)
}

/// The checkout of `name`: cloned from `url` if missing, else fetched. Refuses a cache entry that came from another url.
fn ensure_checkout(cache: &Path, name: &str, url: &str) -> Result<PathBuf> {
    let dir = cache.join(name);
    if dir.join(".git").exists() {
        let have = git(Some(&dir), &["remote", "get-url", "origin"]).unwrap_or_default();
        if have != url {
            return Err(refuse(format!("the library cache already has a `{name}` from {have}; pick another name, or library.remove it and delete {}", dir.display())));
        }
        git(Some(&dir), &["fetch", "-q", "--tags", "origin"]).map_err(|e| refuse(format!("cannot fetch {url}: {e}; check the url and your access")))?;
    } else {
        std::fs::create_dir_all(cache).map_err(|e| refuse(format!("cannot make {}: {e}", cache.display())))?;
        git(None, &["clone", "-q", "--", url, &dir.to_string_lossy()]).map_err(|e| refuse(format!("cannot clone {url}: {e}; check the url (a git address or a local path) and your access")))?;
    }
    Ok(dir)
}

/// A revision name (or the remote's default tip) as a full commit id.
fn resolve(dir: &Path, rev: Option<&str>) -> Result<String> {
    match rev.filter(|r| !r.is_empty()) {
        Some(r) => {
            let spec = format!("{r}^{{commit}}");
            git(Some(dir), &["rev-parse", "--verify", &format!("origin/{r}^{{commit}}")]).or_else(|_| git(Some(dir), &["rev-parse", "--verify", &spec])).map_err(|_| refuse(format!("the repository has no revision `{r}`; give a commit id, tag or branch name (git -C {} log shows them)", dir.display())))
        }
        None => git(Some(dir), &["rev-parse", "--verify", "refs/remotes/origin/HEAD^{commit}"]).or_else(|_| git(Some(dir), &["rev-parse", "--verify", "HEAD^{commit}"])).map_err(|_| refuse("the repository has no commits yet; commit and push the library first".into())),
    }
}

/// The library file as of a commit; for a folder, every .cclib under it in path order.
fn file_at(dir: &Path, rev: &str, path: &str) -> Result<Vec<coppercraft_parts::Part>> {
    let all = || git(Some(dir), &["ls-tree", "-r", "--name-only", rev]).unwrap_or_default().lines().filter(|l| l.ends_with(".cclib")).map(String::from).collect::<Vec<_>>();
    let short = &rev[..rev.len().min(10)];
    let files = if is_folder(path) {
        let prefix = path.trim_end_matches('/');
        let files: Vec<String> = all().into_iter().filter(|f| prefix == "." || f.starts_with(&format!("{prefix}/"))).collect();
        if files.is_empty() {
            let found = all().join(", ");
            return Err(refuse(format!("the repository has no .cclib file under `{path}` at {short}{}", if found.is_empty() { "; it holds none at all".to_string() } else { format!("; the .cclib files it has: {found}") })));
        }
        files
    } else {
        vec![path.to_string()]
    };
    let mut parts = vec![];
    for f in files {
        let text = git(Some(dir), &["show", &format!("{rev}:{f}")]).map_err(|_| {
            let found = all().join(", ");
            refuse(format!("the repository has no `{f}` at {short}{}", if found.is_empty() { "; it holds no .cclib file at all".to_string() } else { format!("; the .cclib files it has: {found}") }))
        })?;
        parts.extend(coppercraft_parts::cclib::parse(&text).map_err(|e| refuse(format!("`{f}` is not a readable .cclib: {e}")))?);
    }
    Ok(parts)
}

fn checkout(dir: &Path, rev: &str) -> Result<()> {
    git(Some(dir), &["checkout", "-q", "--detach", rev]).map(|_| ()).map_err(|e| refuse(format!("cannot move {} to {}: {e}; commit or discard the edits in that folder first", dir.display(), &rev[..10])))
}

fn pin_of(s: &Session, name: &str) -> Result<LibraryPin> {
    s.project.libraries.iter().find(|l| l.name.eq_ignore_ascii_case(name) && !l.url.is_empty()).cloned().ok_or_else(|| {
        let names: Vec<&str> = s.project.libraries.iter().filter(|l| !l.url.is_empty()).map(|l| l.name.as_str()).collect();
        refuse(if names.is_empty() { format!("the project lists no pinned library `{name}` (library.add {{name, url, path}} adds one)") } else { format!("the project lists no pinned library `{name}`; it has: {}", names.join(", ")) })
    })
}

cmd!(LIB_ADD, "library.add", "Add Library", "Pin a parts library kept in git: `url` (a git address or a local path) and `path` (the .cclib file inside it, a folder whose .cclib files all load such as \"passives\", or \".\" for every .cclib in the repository). It is cloned, or fetched, with system git into the cache shared by every project, checked out at `rev` (a commit, tag or branch; default the repository's latest) and pinned by commit in the project file. Its parts then show in library.search and sch.place.part. Refused with the fix when git cannot reach the url, the revision does not exist, or the file is not in the repository. Parts you place are copied into the project's own library on save, so the project opens without the cache.", edits: true,
    example: json!({"name": "team-parts", "url": "https://git.example.com/team/parts.git", "path": "parts.cclib"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { name: String, url: String, path: String, #[serde(default)] rev: Option<String> }
        let a: A = params("library.add", v)?;
        check_name(&a.name)?;
        check_path(&a.path)?;
        if a.url.trim().is_empty() || a.url.starts_with('-') {
            return Err(refuse("`url` is the repository to clone, such as https://git.example.com/team/parts.git or a local path".into()));
        }
        if s.project.libraries.iter().any(|l| l.name.eq_ignore_ascii_case(&a.name)) {
            return Err(refuse(format!("the project already lists a library `{}`; library.update moves its pin, library.remove drops it", a.name)));
        }
        let dir = ensure_checkout(&s.cache, &a.name, &a.url)?;
        let rev = resolve(&dir, a.rev.as_deref())?;
        let parts = file_at(&dir, &rev, &a.path)?;
        checkout(&dir, &rev)?;
        s.project.libraries.push(LibraryPin { name: a.name.clone(), url: a.url, rev: rev.clone(), path: a.path });
        s.load_project_parts();
        Ok(json!({"name": a.name, "rev": rev, "parts": parts.len(), "checkout": dir, "next": "library.search finds its parts; sch.place.part places them"}))
    });

cmd!(LIB_UPDATE, "library.update", "Update Library", "Move a pinned library to a newer commit (`rev`: a commit, tag or branch; default the repository's latest). Without `apply` it fetches and shows what would change: `changed` parts (what differs: symbol, footprint, fields, verification), `new`, `removed`, and which of them `used_by_design` places. With `apply: true` it checks that commit out and moves the pin. Components already placed keep the copy they have.", edits: true,
    example: json!({"name": "team-parts"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { name: String, #[serde(default)] rev: Option<String>, #[serde(default)] apply: bool }
        let a: A = params("library.update", v)?;
        let pin = pin_of(s, &a.name)?;
        let dir = ensure_checkout(&s.cache, &pin.name, &pin.url)?;
        let target = resolve(&dir, a.rev.as_deref())?;
        if target == pin.rev {
            return Ok(json!({"name": pin.name, "rev": pin.rev, "up_to_date": true}));
        }
        let (old, new) = (file_at(&dir, &pin.rev, &pin.path).unwrap_or_default(), file_at(&dir, &target, &pin.path)?);
        let (mut changed, mut added, mut removed) = (vec![], vec![], vec![]);
        for n in &new {
            match old.iter().find(|o| o.id == n.id) {
                Some(o) if o == n => {}
                Some(o) => changed.push(json!({"id": n.id, "differs": part_diff(o, n)})),
                None => added.push(n.id.clone()),
            }
        }
        removed.extend(old.iter().filter(|o| !new.iter().any(|n| n.id == o.id)).map(|o| o.id.clone()));
        let used: Vec<String> = s.project.sch_components().map(|(_, c)| c.lib_ref.clone()).collect();
        let mut used_by_design: Vec<String> = changed.iter().filter_map(|c| c["id"].as_str()).map(String::from).chain(removed.iter().cloned()).filter(|id| used.contains(id)).collect();
        used_by_design.sort();
        used_by_design.dedup();
        if a.apply {
            checkout(&dir, &target)?;
            if let Some(l) = s.project.libraries.iter_mut().find(|l| l.name == pin.name) {
                l.rev = target.clone();
            }
            s.load_project_parts();
        }
        Ok(json!({"name": pin.name, "from": pin.rev, "to": target, "changed": changed, "new": added, "removed": removed, "used_by_design": used_by_design, "applied": a.apply,
            "next": if a.apply { "parts placed from now on use the new commit" } else { "run again with \"apply\": true to move the pin" }}))
    });

cmd!(LIB_REMOVE, "library.remove", "Remove Library", "Unpin a library from the project. Its checkout stays in the shared cache for other projects. Parts of it the design uses stay in the project's own library, so the project still opens and builds.", edits: true,
    example: json!({"name": "team-parts"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { name: String }
        let a: A = params("library.remove", v)?;
        let pin = pin_of(s, &a.name)?;
        s.project.libraries.retain(|l| l.name != pin.name);
        s.load_project_parts();
        Ok(json!({"removed": pin.name}))
    });

#[cfg(test)]
mod tests {
    use crate::Session;
    use serde_json::json;
    use std::path::Path;

    fn sh(dir: &Path, args: &[&str]) {
        let st = std::process::Command::new("git").args(["-c", "user.name=t", "-c", "user.email=t@t", "-C"]).arg(dir).args(args).status().unwrap();
        assert!(st.success(), "git {args:?}");
    }

    /// A bare repository holding teams.cclib with two parts, and a working clone to push changes from.
    fn remote(tag: &str) -> (std::path::PathBuf, std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!("coppercraft-libs-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let (bare, work) = (root.join("team.git"), root.join("work"));
        std::fs::create_dir_all(&bare).unwrap();
        sh(&bare, &["init", "-q", "--bare", "-b", "main"]);
        std::process::Command::new("git").arg("clone").arg("-q").arg(&bare).arg(&work).output().unwrap();
        let mut parts = vec![];
        for (id, mpn) in [("TEAM-R1", "R-ONE"), ("TEAM-R2", "R-TWO")] {
            let mut p = coppercraft_parts::builtin().into_iter().find(|p| p.id == "RES-0603").unwrap();
            (p.id, p.mpn) = (id.into(), mpn.into());
            parts.push(p);
        }
        coppercraft_parts::cclib::save(&work.join("parts.cclib"), &parts).unwrap();
        sh(&work, &["add", "."]);
        sh(&work, &["commit", "-q", "-m", "first"]);
        sh(&work, &["push", "-q", "origin", "HEAD:main"]);
        (root, work)
    }

    #[test]
    fn a_git_library_is_added_updated_edited_and_removed() {
        let (root, work) = remote("full");
        let url = root.join("team.git").to_string_lossy().to_string();
        let proj = root.join("proj");
        std::fs::create_dir_all(&proj).unwrap();
        let mut s = Session::default();
        s.cache = root.join("cache");
        s.run("project.save", json!({"path": proj.join("p.ccprj")})).unwrap();

        // Refusals say what to do.
        let e = s.run("library.add", json!({"name": "team", "url": root.join("nope.git"), "path": "parts.cclib"})).unwrap_err().to_string();
        assert!(e.contains("cannot clone") && e.contains("check the url"), "{e}");
        let e = s.run("library.add", json!({"name": "team", "url": url, "path": "nofolder"})).unwrap_err().to_string();
        assert!(e.contains("no .cclib file under") && e.contains("parts.cclib"), "{e}");
        let e = s.run("library.add", json!({"name": "team", "url": url, "path": "missing.cclib"})).unwrap_err().to_string();
        assert!(e.contains("parts.cclib"), "names the .cclib files that exist: {e}");
        let e = s.run("library.add", json!({"name": "team", "url": url, "path": "parts.cclib", "rev": "nothere"})).unwrap_err().to_string();
        assert!(e.contains("no revision"), "{e}");
        assert!(s.project.libraries.is_empty(), "a refused add changes nothing");

        // Add: pinned by full commit, its parts searchable and tagged.
        let r = s.run("library.add", json!({"name": "team", "url": url, "path": "parts.cclib"})).unwrap();
        assert_eq!(r["parts"], 2, "{r}");
        let rev1 = r["rev"].as_str().unwrap().to_string();
        assert_eq!(rev1.len(), 40);
        assert_eq!(s.project.libraries[0].rev, rev1);
        assert_eq!(s.run("library.search", json!({"query": "TEAM-R"})).unwrap().as_array().unwrap().len(), 2);
        assert_eq!(s.pinned["TEAM-R1"].0, "team");
        assert!(s.run("library.add", json!({"name": "team", "url": url, "path": "parts.cclib"})).unwrap_err().to_string().contains("already lists"));

        // Use a part and save: the project's own library holds it, so it opens with no cache.
        s.run("sch.sheet.add", json!({"name": "Main"})).unwrap();
        s.run("sch.place.part", json!({"sheet": 0, "part": "TEAM-R1", "at": ["1000mil", "1000mil"], "designator": "R1"})).unwrap();
        s.run("project.save", json!({})).unwrap();
        let hdr = std::fs::read_to_string(proj.join("p.ccprj")).unwrap();
        assert!(hdr.contains(&rev1) && hdr.contains("parts.cclib"), "the pin is in the project file: {hdr}");
        let mut t = Session::default();
        t.cache = root.join("no-cache-here");
        t.run("project.open", json!({"path": proj.join("p.ccprj")})).unwrap();
        assert!(t.library.get("TEAM-R1").is_some() && t.library.get("TEAM-R2").is_none(), "only the used part, with no cache");

        // Upstream changes R1, drops R2 and adds R3.
        let mut parts = coppercraft_parts::cclib::load(&work.join("parts.cclib")).unwrap();
        parts.retain(|p| p.id != "TEAM-R2");
        parts[0].mpn = "R-ONE-B".into();
        let mut r3 = parts[0].clone();
        r3.id = "TEAM-R3".into();
        parts.push(r3);
        coppercraft_parts::cclib::save(&work.join("parts.cclib"), &parts).unwrap();
        sh(&work, &["commit", "-q", "-am", "second"]);
        sh(&work, &["push", "-q", "origin", "HEAD:main"]);
        let r = s.run("library.update", json!({"name": "team"})).unwrap();
        assert_eq!(r["changed"][0]["id"], "TEAM-R1", "{r}");
        assert_eq!(r["changed"][0]["differs"], json!(["fields"]));
        assert_eq!((&r["new"], &r["removed"], &r["used_by_design"]), (&json!(["TEAM-R3"]), &json!(["TEAM-R2"]), &json!(["TEAM-R1"])));
        assert_eq!(s.project.libraries[0].rev, rev1, "showing the diff does not move the pin");
        assert!(s.library.get("TEAM-R3").is_none());
        let r = s.run("library.update", json!({"name": "team", "apply": true})).unwrap();
        let rev2 = r["to"].as_str().unwrap().to_string();
        assert_ne!(rev2, rev1);
        assert_eq!(s.project.libraries[0].rev, rev2);
        assert!(s.library.get("TEAM-R3").is_some() && s.library.get("TEAM-R1").unwrap().mpn == "R-ONE-B");
        assert_eq!(s.run("library.update", json!({"name": "team"})).unwrap()["up_to_date"], true);

        // Editing in place: open a pinned part, change it, save: the checkout's .cclib changes, git shows it.
        let r = s.run("part.open", json!({"part": "TEAM-R3"})).unwrap();
        assert_eq!(r["part"], "TEAM-R3", "edited in place, not copied to -EDIT: {r}");
        s.run("part.set", json!({"part": "TEAM-R3", "description": "edited in the checkout"})).unwrap();
        let saved = s.run("part.save", json!({"part": "TEAM-R3"})).unwrap();
        assert_eq!(saved["library"], "team", "{saved}");
        let checkout = root.join("cache/team");
        assert!(coppercraft_parts::cclib::load(&checkout.join("parts.cclib")).unwrap().iter().any(|p| p.id == "TEAM-R3" && p.description == "edited in the checkout"));
        let dirty = std::process::Command::new("git").arg("-C").arg(&checkout).args(["status", "--porcelain"]).output().unwrap();
        assert!(String::from_utf8_lossy(&dirty.stdout).contains("parts.cclib"), "a git commit there is the review");
        assert_eq!(s.library.get("TEAM-R3").unwrap().description, "edited in the checkout");
        assert!(!s.project_parts.contains(&"TEAM-R3".to_string()), "still a library part, not a project part");

        // Remove: unpinned, the used part stays in the project's library.
        s.run("library.remove", json!({"name": "team"})).unwrap();
        assert!(s.project.libraries.iter().all(|l| l.url.is_empty()));
        assert!(s.library.get("TEAM-R3").is_none());
        let e = s.run("library.remove", json!({"name": "team"})).unwrap_err().to_string();
        assert!(e.contains("no pinned library"), "{e}");
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn a_folder_pins_every_library_under_it() {
        let (root, work) = remote("folder");
        let mut p = coppercraft_parts::builtin().into_iter().find(|p| p.id == "CAP-0603").unwrap();
        p.id = "TEAM-C1".into();
        std::fs::create_dir_all(work.join("passives")).unwrap();
        coppercraft_parts::cclib::save(&work.join("passives/caps.cclib"), &[p]).unwrap();
        sh(&work, &["add", "."]);
        sh(&work, &["commit", "-q", "-m", "caps"]);
        sh(&work, &["push", "-q", "origin", "HEAD:main"]);
        let url = root.join("team.git").to_string_lossy().to_string();
        let proj = root.join("proj");
        std::fs::create_dir_all(&proj).unwrap();
        let mut s = Session::default();
        s.cache = root.join("cache");
        s.run("project.save", json!({"path": proj.join("p.ccprj")})).unwrap();
        let r = s.run("library.add", json!({"name": "all", "url": url, "path": "."})).unwrap();
        assert_eq!(r["parts"], 3, "{r}");
        assert!(s.library.get("TEAM-C1").is_some() && s.library.get("TEAM-R1").is_some());
        assert!(s.pinned["TEAM-C1"].1.ends_with("passives/caps.cclib"), "edits go back to the file the part came from");
        let r = s.run("library.add", json!({"name": "passives", "url": url, "path": "passives"})).unwrap();
        assert_eq!(r["parts"], 1, "{r}");
        s.run("library.remove", json!({"name": "all"})).unwrap();
        assert!(s.library.get("TEAM-C1").is_some() && s.library.get("TEAM-R1").is_none(), "only the folder's parts stay");
        std::fs::remove_dir_all(root).ok();
    }
}
