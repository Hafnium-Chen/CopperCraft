//! Contribute Part: send finished parts to a library shared in git. The commit is built from the
//! branch as the repository has it now and holds only what [`clean`] lets through, so the
//! checkout, the pin and the project stay as they are, and so does everything others have sent.

mod clean;
mod step;

use super::choosefp::pairing;
use super::libs::{self, git, git_bytes, git_output, is_folder, refuse};
use super::library::part_diff;
use crate::{Command, Result, Session, params};
use clean::{Clean, Pool, Source, clean};
use coppercraft_model::{LibraryPin, pcb};
use coppercraft_parts::{Part, cclib};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub fn all() -> Vec<&'static Command> {
    vec![&CHECK, &SEND]
}

#[derive(Deserialize)]
struct Ask {
    parts: Vec<String>,
    library: String,
    #[serde(default)]
    file: Option<String>,
    #[serde(default)]
    branch: Option<String>,
    #[serde(default)]
    project_name_ok: bool,
    #[serde(default)]
    lines: bool,
}

/// Something that stops the parts from being sent. `kind` is for a program, `text` says what is
/// wrong and what to do.
struct Problem {
    part: String,
    kind: &'static str,
    text: String,
}

/// The library as the repository has it: the commit, its files with their modes, and what the
/// .cclib files the pin covers hold.
struct Theirs {
    tip: String,
    files: BTreeMap<String, String>,
    libraries: BTreeMap<String, cclib::Contents>,
}

/// Everything a send does, worked out before anything is written.
#[derive(Default)]
struct Plan {
    branch: String,
    /// The .cclib file in the repository.
    file: String,
    problems: Vec<Problem>,
    warnings: Vec<String>,
    rows: Vec<Value>,
    left_out: Vec<String>,
    sent: Vec<String>,
    already: Vec<String>,
    lines: Vec<String>,
    /// Path in the repository and the whole new content.
    write: Vec<(String, Vec<u8>)>,
}

impl Plan {
    fn stop(&mut self, part: &str, kind: &'static str, text: String) {
        self.problems.push(Problem { part: part.into(), kind, text });
    }

    fn ready(&self) -> bool {
        self.problems.is_empty() && !self.sent.is_empty()
    }

    fn message(&self) -> String {
        let ids = self.sent.join(", ");
        if ids.len() <= 60 { format!("Add {ids}") } else { format!("Add {} parts\n\n{ids}", self.sent.len()) }
    }
}

/// The two forms of a number that was written and read again can differ in the last digit.
fn canon<T: serde::Serialize>(v: &T) -> Value {
    fn walk(v: &mut Value) {
        match v {
            Value::Number(n) if n.is_f64() => *v = json!((n.as_f64().unwrap_or(0.0) * 1e6).round() / 1e6),
            Value::Array(a) => a.iter_mut().for_each(walk),
            Value::Object(o) => o.values_mut().for_each(walk),
            _ => {}
        }
    }
    let mut v = serde_json::to_value(v).unwrap_or_default();
    walk(&mut v);
    v
}

fn folder_of(file: &str) -> &str {
    file.rsplit_once('/').map_or("", |(d, _)| d)
}

fn beside(file: &str, path: &str) -> String {
    let dir = folder_of(file);
    if dir.is_empty() { path.to_string() } else { format!("{dir}/{path}") }
}

impl Theirs {
    fn read(dir: &Path, tip: String, pin: &LibraryPin) -> Result<Theirs> {
        let list = git_output(Some(dir), &["ls-tree", "-r", "-z", &tip], None).map_err(refuse)?;
        let files: BTreeMap<String, String> = list.split_terminator('\0').filter_map(|l| l.split_once('\t')).map(|(about, path)| (path.to_string(), about.split(' ').next().unwrap_or("").to_string())).collect();
        let prefix = pin.path.trim_end_matches('/');
        let inside = |f: &str| if is_folder(&pin.path) { f.ends_with(".cclib") && (prefix == "." || f.starts_with(&format!("{prefix}/"))) } else { f == pin.path };
        let mut libraries = BTreeMap::new();
        for f in files.keys().filter(|f| inside(f)) {
            let text = git_output(Some(dir), &["cat-file", "blob", &format!("{tip}:{f}")], None).map_err(refuse)?;
            let held = cclib::parse_all(&text).map_err(|e| refuse(format!("`{f}` in library {} cannot be read ({e}), so nothing can be added to it; ask whoever looks after the library to repair it, or update CopperCraft", pin.name)))?;
            libraries.insert(f.clone(), held);
        }
        Ok(Theirs { tip, files, libraries })
    }

    fn bytes(&self, dir: &Path, path: &str) -> std::result::Result<Vec<u8>, String> {
        git_bytes(Some(dir), &["cat-file", "blob", &format!("{}:{path}", self.tip)], None, None)
    }
}

/// The .cclib file of the repository that new parts go into.
fn target(pin: &LibraryPin, file: Option<&str>, theirs: Option<&Theirs>, first: Option<&Part>) -> Result<String> {
    if !is_folder(&pin.path) {
        return Ok(pin.path.clone());
    }
    let prefix = pin.path.trim_end_matches('/');
    let whole = |f: &str| if prefix == "." { f.to_string() } else { format!("{prefix}/{f}") };
    let have: Vec<(&String, &cclib::Contents)> = theirs.iter().flat_map(|t| &t.libraries).collect();
    if let Some(f) = file.filter(|f| !f.is_empty()) {
        libs::check_path(f)?;
        if is_folder(f) {
            return Err(refuse(format!("`file` must be a .cclib file in the library (such as caps.cclib), not {f}")));
        }
        let f = whole(f);
        return Ok(have.iter().find(|(h, _)| h.eq_ignore_ascii_case(&f)).map_or(f, |(h, _)| h.to_string()));
    }
    if have.len() < 2 {
        return Ok(have.first().map_or_else(|| whole("parts.cclib"), |(f, _)| f.to_string()));
    }
    // The file that holds the parts of this kind, by their designator letters.
    let kind = first.map_or("", |p| p.prefix.as_str());
    let mut counts: Vec<(usize, &String)> = have.iter().map(|(f, c)| (c.parts.iter().filter(|p| p.prefix.eq_ignore_ascii_case(kind)).count(), *f)).collect();
    counts.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)));
    if counts[0].0 > counts[1].0 {
        return Ok(counts[0].1.clone());
    }
    let names: Vec<&str> = have.iter().map(|(f, _)| f.strip_prefix(&format!("{prefix}/")).unwrap_or(f)).collect();
    Err(refuse(format!("library {} has several files; give `file`, the one the part goes into: {}", pin.name, names.join(", "))))
}

/// The names of the open project, which a sent part may not hold: in lower case, words apart by one space.
fn project_names(s: &Session) -> Vec<String> {
    let stem = s.path.as_deref().and_then(Path::file_stem).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut names: Vec<String> = [s.project.name.as_str(), stem.as_str()].into_iter().map(words).filter(|n| n.len() > 3 && !["untitled", "project", "board", "design", "new project"].contains(&n.as_str())).collect();
    names.dedup();
    names
}

fn words(text: &str) -> String {
    text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

fn holds(text: &str, name: &str) -> bool {
    format!(" {} ", words(text)).contains(&format!(" {name} "))
}

/// The part as its library has it, or the reason it cannot be sent as it is.
fn chosen(s: &Session, id: &str) -> Result<(Part, Option<String>)> {
    super::footprint::needs_part(id)?;
    let open = s.editing.iter().find(|p| p.id == id);
    let Some(p) = s.library.get(id).or(open) else {
        return Err(refuse(format!("no library part `{id}`; library.search finds the ids")));
    };
    let unsaved = open.is_some_and(|o| s.library.get(id).is_none_or(|p| p != o));
    Ok((p.clone(), unsaved.then(|| "it is open with changes that are not saved; save it first (part.save)".into())))
}

fn clean_mine(s: &Session, p: &Part, pool: &mut Pool) -> Clean {
    let dir = super::part_3d::library_dir(s, &p.id);
    clean(p, pool, &|from| match from {
        Source::File(path) => super::part_3d::read_model(dir.as_deref(), path).map(|(b, _)| b).map_err(|e| e.to_string()),
        Source::Embedded(id) => s.project.models.iter().find(|m| m.id == id).map(|m| m.step.to_vec()).ok_or_else(|| "the model is not in this project".into()),
    })
}

/// Look at the parts and work out the send, with no network. `theirs` is None when the library
/// has no checkout here yet.
fn plan(s: &Session, a: &Ask, pin: &LibraryPin, branch: String, theirs: Option<(&Path, &Theirs)>) -> Result<Plan> {
    let mut out = Plan { branch, ..Default::default() };
    let mut pool = Pool::default();
    let names = if a.project_name_ok { vec![] } else { project_names(s) };
    let mut ids: Vec<&String> = a.parts.iter().collect();
    ids.sort();
    ids.dedup();
    if ids.is_empty() {
        return Err(refuse("give `parts`, the ids of the library parts to send".into()));
    }
    let mut mine: Vec<Part> = vec![];
    for id in ids {
        let (part, unsaved) = chosen(s, id)?;
        if let Some(why) = unsaved { out.stop(id, "unsaved", why) }
        let c = clean_mine(s, &part, &mut pool);
        look(&mut out, &c, &names);
        out.left_out.extend(c.left_out.iter().map(|l| format!("{id}: {l}")));
        mine.push(c.part);
    }
    out.file = target(pin, a.file.as_deref(), theirs.map(|t| t.1), mine.first())?;
    // The branch and the file name are seen by everyone too.
    for (what, text) in [("branch", &a.branch), ("file", &a.file)] {
        let Some(text) = text else { continue };
        if let Some(n) = names.iter().find(|n| holds(text, n)) {
            return Err(refuse(format!("the {what} name \"{text}\" holds this project's name \"{n}\"; give another `{what}`, or send `project_name_ok: true` if it is an ordinary word there")));
        }
    }
    let Some((dir, theirs)) = theirs else {
        out.warnings.push(format!("library {} has not been fetched on this computer yet, so whether it has these parts is checked when they are sent", pin.name));
        out.sent = mine.iter().map(|p| p.id.clone()).collect();
        return Ok(out);
    };
    let their = |file: &str, p: &Part, pool: &mut Pool| {
        let file = file.to_string();
        clean(p, pool, &move |from| match from {
            Source::File(path) => theirs.bytes(dir, &beside(&file, path)),
            Source::Embedded(_) => Err("not in the library".into()),
        }).part
    };
    let mut new: Vec<Part> = vec![];
    for (at, p) in mine.into_iter().enumerate() {
        let held = theirs.libraries.iter().flat_map(|(f, c)| c.parts.iter().map(move |q| (f, q)));
        if let Some((f, q)) = held.clone().find(|(_, q)| q.id.eq_ignore_ascii_case(&p.id)) {
            // A check against the datasheet is not a difference to the part.
            let bare = |p: &Part| canon(&Part { verified: None, datasheet_rev: String::new(), id: p.id.to_lowercase(), ..p.clone() });
            let c = their(f, q, &mut pool);
            let same = bare(&c) == bare(&p);
            out.rows[at]["in_library"] = json!(if same { "same" } else { "different" });
            if same {
                out.already.push(p.id.clone());
            } else {
                let what = part_diff(&c, &p).join(", ");
                let fix = if s.pinned.get(&p.id).is_some_and(|(l, _)| *l == pin.name) { "library.commit shares changes to a part of the library itself" } else { "keep the one there (library.update brings it in), or give yours another name (part.rename) if it is a different part" };
                out.stop(&p.id, "different_part", format!("library {} already has a part {} that differs ({what}), and it is never replaced from here; {fix}", pin.name, q.id));
            }
            continue;
        }
        out.rows[at]["in_library"] = json!("no");
        if let Some((_, q)) = held.clone().find(|(_, q)| !p.mpn.trim().is_empty() && q.mpn.trim().eq_ignore_ascii_case(p.mpn.trim())) {
            out.rows[at]["same_number"] = json!(q.id);
            out.warnings.push(format!("{}: library {} has {} with the same maker's part number {}; send yours only if it is meant to be a second one", p.id, pin.name, q.id, p.mpn));
        }
        new.push(p);
    }
    // One name is one footprint in a library file: the same drawing is shared, another refused.
    let kept: Vec<&pcb::Footprint> = theirs.libraries.get(&out.file).into_iter().flat_map(|c| c.all_footprints()).collect();
    let mut shared: Vec<Option<&pcb::Footprint>> = vec![];
    for (n, p) in new.iter().enumerate() {
        let name = &p.footprint.name;
        let named = |f: &pcb::Footprint| !name.is_empty() && f.name.eq_ignore_ascii_case(name);
        let drawn = canon(&p.footprint);
        let mut alike = kept.iter().filter(|f| named(f)).peekable();
        let taken = alike.peek().is_some();
        let same = alike.find(|f| canon(&their(&out.file, &Part { footprint: (**f).clone(), ..Part::default() }, &mut pool).footprint) == drawn).copied();
        if let Some(q) = new[..n].iter().find(|q| named(&q.footprint) && canon(&q.footprint) != drawn) {
            out.stop(&p.id, "different_footprint", format!("it and {} each have a footprint named {name}, drawn differently; choose one of them for both (part.footprint.use), or give one another name (footprint.rename)", q.id));
        } else if taken && same.is_none() {
            out.stop(&p.id, "different_footprint", format!("library {} already has a footprint {name} that is drawn differently, and it is never replaced from here; choose that one for the part (part.footprint.use), or give yours another name (footprint.rename)", pin.name));
        }
        shared.push(same);
    }
    let mut paths = Paths { dir, theirs, file: out.file.clone(), pool: &pool, named: BTreeMap::new(), write: vec![] };
    let mut add = vec![];
    for (mut p, same) in new.into_iter().zip(shared) {
        let stem = if p.footprint.name.is_empty() { p.id.clone() } else { p.footprint.name.clone() };
        p.model3d = paths.place(&p.model3d, &stem);
        match same {
            Some(f) => p.footprint = f.clone(),
            None => for b in &mut p.footprint.bodies { b.file = paths.place(&b.file, &stem) },
        }
        out.sent.push(p.id.clone());
        add.push(p);
    }
    out.write = paths.write;
    if !add.is_empty() && !out.problems.iter().any(|p| p.kind == "different_footprint") {
        if theirs.files.get(&out.file).is_some_and(|mode| !mode.starts_with("100")) {
            return Err(refuse(format!("`{}` in library {} is not an ordinary file; pin the .cclib file itself", out.file, pin.name)));
        }
        let text = if theirs.files.contains_key(&out.file) { theirs.bytes(dir, &out.file).map_err(refuse)? } else { vec![] };
        let (text, lines) = cclib::add_to_text(&String::from_utf8_lossy(&text), &add).map_err(|e| refuse(format!("cannot add to `{}`: {e}", out.file)))?;
        out.lines = lines;
        out.write.insert(0, (out.file.clone(), text.into_bytes()));
    }
    Ok(out)
}

/// Where the 3D models go in the repository: `models/<footprint>.step` beside the library file.
struct Paths<'a> {
    dir: &'a Path,
    theirs: &'a Theirs,
    file: String,
    pool: &'a Pool,
    /// Model path in a cleaned part -> path for the library.
    named: BTreeMap<String, String>,
    write: Vec<(String, Vec<u8>)>,
}

impl Paths<'_> {
    fn place(&mut self, path: &str, stem: &str) -> String {
        let Some(bytes) = self.pool.of(path) else { return path.to_string() };
        if let Some(p) = self.named.get(path) {
            return p.clone();
        }
        let stem: String = stem.chars().map(|c| if c.is_ascii_alphanumeric() || "._-+".contains(c) { c } else { '-' }).collect();
        let stem = stem.trim_start_matches('.');
        for n in 1.. {
            let name = format!("models/{stem}{}.step", if n == 1 { String::new() } else { format!("-{n}") });
            let at = beside(&self.file, &name);
            // Any case: two names that differ only in case are one file on many computers.
            if let Some(there) = self.theirs.files.keys().find(|f| f.eq_ignore_ascii_case(&at)) {
                let same = self.theirs.bytes(self.dir, there).is_ok_and(|b| b == *bytes || step::clean(&b).is_ok_and(|b| b == *bytes));
                if !same { continue }
                let there = there[folder_of(&self.file).len()..].trim_start_matches('/').to_string();
                self.named.insert(path.into(), there.clone());
                return there;
            }
            if self.write.iter().any(|(f, _)| f.eq_ignore_ascii_case(&at)) { continue }
            self.write.push((at, bytes.clone()));
            self.named.insert(path.into(), name.clone());
            return name;
        }
        unreachable!("a free name")
    }
}

/// What the part itself lacks, and what in it may not be sent.
fn look(out: &mut Plan, c: &Clean, names: &[String]) {
    let p = &c.part;
    let pins: BTreeSet<&str> = p.pins().map(|n| n.number.as_str()).collect();
    let pads = p.footprint.items.iter().filter(|i| matches!(i.kind, pcb::Kind::Pad(_))).count();
    let (no_pad, no_pin) = pairing(pins.iter().copied(), &p.footprint);
    if p.symbol_only() {
        out.stop(&p.id, "no_footprint", "it has no footprint; choose one (part.footprint.use) and send it again".into());
    } else if !no_pad.is_empty() {
        out.stop(&p.id, "pins_without_pad", format!("footprint {} has no pad for pin {}; choose a footprint that fits (part.footprint.use) or correct the pads", p.footprint.name, no_pad.join(", ")));
    }
    for why in &c.models {
        out.stop(&p.id, "model", format!("its 3D model cannot be sent: {why}. Attach it again, or take it off the part (part.model.set)"));
    }
    if p.datasheet.is_empty() { out.warnings.push(format!("{}: no datasheet link is sent; part.set {{datasheet}} adds one", p.id)) }
    let mut said = BTreeSet::new();
    for (what, text) in clean::texts(p) {
        let shown: String = text.chars().take(80).collect();
        if what != "datasheet link" && let Some(why) = clean::private_place(text) && said.insert(what.clone()) {
            out.stop(&p.id, "private", format!("its {what} {why} (\"{shown}\"); change it, then send it again"));
        } else if let Some(n) = names.iter().find(|n| holds(text, n)) && said.insert(what.clone()) {
            out.stop(&p.id, "project_name", format!("its {what} holds this project's name \"{n}\" (\"{shown}\"); change it, or send `project_name_ok: true` if it is an ordinary word there"));
        }
    }
    let sent: Vec<Value> = clean::texts(p).into_iter().filter(|(w, _)| !w.contains(" of pin ") && !w.contains(" of a pad")).map(|(w, t)| json!([w, t])).collect();
    out.rows.push(json!({
        "part": p.id, "mpn": p.mpn, "pins": pins.len(), "footprint": p.footprint.name, "pads": pads, "pins_without_pad": no_pad, "pads_without_pin": no_pin, "datasheet": p.datasheet,
        "model": p.models().next().is_some(), "verified": p.verified.is_some(), "in_library": "not_checked", "sent": sent,
    }));
}

/// The branch the parts go to, and the commit they go on top of. A branch the repository does not
/// have yet starts at its default branch.
fn branch_of(dir: &Path, pin: &LibraryPin, asked: Option<&str>) -> Result<(String, String)> {
    let main = || libs::default_branch(dir).map_err(|_| refuse(format!("cannot tell the default branch of library {}; give `branch`", pin.name)));
    let branch = match asked.filter(|b| !b.is_empty()) {
        Some(b) if git(Some(dir), &["check-ref-format", &format!("refs/heads/{b}")]).is_err() => return Err(refuse(format!("`{b}` is not a branch name; use one such as add-{b}", b = b.replace(|c: char| !c.is_ascii_alphanumeric(), "")))),
        Some(b) => b.to_string(),
        None => main()?,
    };
    let tip = match libs::branch_tip(dir, &branch) {
        Some(t) => t,
        None => libs::branch_tip(dir, &main()?).ok_or_else(|| refuse(format!("library {} has no commits on its default branch; give `branch`", pin.name)))?,
    };
    Ok((branch, tip))
}

/// Who the commit will say made it, as git writes it: `Name <email>`.
fn author(dir: &Path) -> String {
    let mut args = libs::identity(dir);
    args.extend(["var", "GIT_AUTHOR_IDENT"]);
    git(Some(dir), &args).ok().and_then(|a| a.rfind('>').map(|i| a[..=i].to_string())).unwrap_or_default()
}

fn library_of(s: &Session, a: &Ask) -> Result<LibraryPin> {
    let pin = libs::pin_of(s, &a.library)?;
    libs::check_name(&pin.name)?;
    libs::check_path(&pin.path)?;
    Ok(pin)
}

cmd!(CHECK, "library.contribute.check", "Check Parts to Contribute", "Look at library parts before sharing them with library.contribute, without using the network or changing anything. `parts` are library part ids and `library` the name of a git library the project lists. `ready` says whether they can be sent; `problems` lists what stops them (no footprint, a pin with no pad, unsaved changes, a 3D model that cannot be read, a text that holds a file location, a price or this project's name, a different part or footprint of the same name in the library), each with the fix. `parts` has a row for each: pins, pads, datasheet link (its presence only: the link is not opened), whether it was verified, whether the library has it (as last fetched), and in `sent` every text that would leave this computer. `left_out` names what stays here, `files` what the commit would write, `commit` its message, author and branch. `lines: true` adds the exact lines that go into the library file.", edits: false, effect: Reads,
    example: json!({"parts": ["TLV9061IDBVR"], "library": "team-parts"}),
    run: |s, v| {
        let a: Ask = params("library.contribute.check", v)?;
        let pin = library_of(s, &a)?;
        let dir = s.cache.join(&pin.name);
        let fetched = dir.join(".git").exists();
        let (p, who) = if fetched {
            libs::verify_checkout(&dir, &pin.name, &pin.url)?;
            let (branch, tip) = branch_of(&dir, &pin, a.branch.as_deref())?;
            let theirs = Theirs::read(&dir, tip, &pin)?;
            (plan(s, &a, &pin, branch, Some((&dir, &theirs)))?, author(&dir))
        } else {
            (plan(s, &a, &pin, a.branch.clone().unwrap_or_default(), None)?, author(&std::env::temp_dir()))
        };
        let mut out = json!({
            "ready": p.ready(), "library": pin.name, "file": p.file, "parts": p.rows, "already_there": p.already, "warnings": p.warnings, "left_out": p.left_out,
            "problems": p.problems.iter().map(|x| json!({"part": x.part, "kind": x.kind, "text": x.text})).collect::<Vec<_>>(),
            "files": p.write.iter().map(|(f, b)| json!({"path": f, "bytes": b.len()})).collect::<Vec<_>>(),
            "commit": {"message": p.message(), "author": who, "branch": p.branch},
        });
        if a.lines { out["lines"] = json!(p.lines) }
        Ok(out)
    });

cmd!(SEND, "library.contribute", "Contribute Part", "Send finished library parts to a library shared in git, for everyone who uses it: `parts` are library part ids, `library` the name of a git library the project lists (library.add adds one). Only the symbol, footprint, 3D model, name, maker and part number, description, electrical values, datasheet link and datasheet check are sent. Prices, supplier numbers, notes, other parameters, file locations and the project's name stay here. A part that was not checked against its datasheet can be sent and stays marked as not verified. The parts go in one commit on top of the repository's newest one, on `branch` (default its default branch; a new name makes a branch, for a library where changes are reviewed first). A folder library may need `file`, the .cclib the parts go into. Nothing in the library is ever replaced: a part it already has is skipped, a different one with the same id or footprint name is refused. The commit shows your git name and email. The project, its pins and the local checkout do not change; library.update brings the sent part into a project. Use library.contribute.check first. Refused, with nothing sent, when a part is not ready, the repository cannot be reached or you may not push to it.", edits: false, effect: Files,
    example: json!({"parts": ["TLV9061IDBVR"], "library": "team-parts"}),
    run: |s, v| {
        let a: Ask = params("library.contribute", v)?;
        let pin = library_of(s, &a)?;
        let (p, rev) = send(s, &a, &pin)?;
        Ok(json!({
            "library": pin.name, "branch": p.branch, "rev": rev, "file": p.file, "sent": p.sent, "already_there": p.already, "warnings": p.warnings, "left_out": p.left_out, "message": p.message(),
            "files": p.write.iter().map(|(f, _)| f).collect::<Vec<_>>(), "next": "library.update {name, apply: true} brings the parts into a project that lists the library. Here, where the project has its own copy, add use_library: true to use the shared one",
        }))
    });

/// How often a send starts again because someone else's commit got there first.
const TRIES: usize = 3;

fn send(s: &Session, a: &Ask, pin: &LibraryPin) -> Result<(Plan, String)> {
    let none = |e: String| refuse(format!("nothing was sent: {}", e.trim_start_matches("refused: ")));
    let mut moved = String::new();
    for _ in 0..TRIES {
        let dir = libs::ensure_checkout(&s.cache, &pin.name, &pin.url).map_err(|e| none(e.to_string()))?;
        let (branch, tip) = branch_of(&dir, pin, a.branch.as_deref())?;
        let theirs = Theirs::read(&dir, tip, pin)?;
        let p = plan(s, a, pin, branch, Some((&dir, &theirs)))?;
        if !p.problems.is_empty() {
            return Err(none(p.problems.iter().map(|x| format!("{}: {}", x.part, x.text)).collect::<Vec<_>>().join("; ")));
        }
        if p.sent.is_empty() {
            return Err(none(format!("library {} already has {}", pin.name, p.already.join(", "))));
        }
        let rev = commit(&dir, &theirs, &p).map_err(|e| none(format!("cannot write the commit: {e}")))?;
        let Err(e) = libs::push(&dir, &pin.url, &rev, &p.branch) else {
            let _ = git(Some(&dir), &["fetch", "-q", "origin"]);
            return Ok((p, rev));
        };
        // The answer can be lost after the commit arrived, and someone else's can arrive first.
        if git(Some(&dir), &["fetch", "-q", "origin"]).is_ok() {
            let now = libs::branch_tip(&dir, &p.branch);
            if now.as_deref() == Some(&rev) {
                return Ok((p, rev));
            }
            if now.is_some_and(|n| n != theirs.tip) {
                moved = e;
                continue;
            }
        }
        return Err(none(format!("cannot push to {} on {} ({e}); check that you may write to it, or give `branch` a new name if that branch only takes reviewed changes", p.branch, pin.name)));
    }
    Err(none(format!("others kept adding to library {} at the same moment ({moved}); try again", pin.name)))
}

/// Write the commit into the checkout's object store. No branch, file or index there names it.
fn commit(dir: &Path, theirs: &Theirs, p: &Plan) -> std::result::Result<String, String> {
    let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
    let index: PathBuf = temp.path().join("index");
    git_output(Some(dir), &["read-tree", &theirs.tip], Some(&index))?;
    for (path, bytes) in &p.write {
        let oid = String::from_utf8_lossy(&git_bytes(Some(dir), &["hash-object", "-w", "--stdin"], None, Some(bytes))?).trim().to_string();
        let mode = theirs.files.get(path).map_or("100644", String::as_str);
        git_output(Some(dir), &["update-index", "--add", "--cacheinfo", &format!("{mode},{oid},{path}")], Some(&index))?;
    }
    let tree = git_output(Some(dir), &["write-tree"], Some(&index))?;
    libs::commit_tree(dir, tree.trim(), &theirs.tip, &p.message())
}
