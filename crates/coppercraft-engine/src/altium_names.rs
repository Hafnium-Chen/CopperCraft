//! Documents of one file name in different folders of an Altium project. An import calls the first
//! of them by its file name alone and the others by their path, so what one is called follows from
//! the order of the list: a document added before another of its name takes that name over. Before
//! two imports are compared, their documents are given one set of names, by where they are.

use crate::altium_merge::{hash, sheet_obj};
use coppercraft_connect::top::{TOP_PARAM, top_sheet};
use coppercraft_model::altium_link::{base_name, plain_path};
use coppercraft_model::{Id, Origin, Project, pcb};
use std::collections::{HashMap, HashSet};

/// What each document of an import is called in a later one, by its name in small letters.
pub(crate) type Names = HashMap<String, String>;

/// A document of an import.
struct Doc {
    /// Its name in the design, and its path from the folder of the project.
    name: String,
    path: String,
    /// The hash of the file.
    file: Option<String>,
    /// Its objects, without ids.
    marks: HashSet<String>,
}

impl Doc {
    /// Whether the two hold the same circuit or board, some edits aside.
    fn alike(&self, other: &Doc) -> bool {
        self.file.is_some() && self.file == other.file || 2 * self.marks.intersection(&other.marks).count() > self.marks.len().min(other.marks.len())
    }

    fn may_be(&self, other: &Doc) -> bool {
        base_name(&self.path).eq_ignore_ascii_case(base_name(&other.path)) && self.alike(other)
    }
}

/// The path of the document called `file` in `p`, as far as its Altium link tells.
fn path_in(p: &Project, file: &str) -> String {
    p.altium_path(file).unwrap_or_else(|| file.trim_start_matches("./")).to_string()
}

fn docs(p: &Project) -> Vec<Doc> {
    let doc = |name: &String, marks: HashSet<String>| {
        let path = path_in(p, name);
        Doc { name: name.clone(), file: p.altium.as_ref().and_then(|l| l.files.get(&path).cloned()), path, marks }
    };
    let part = |uid: &str, r: &str| format!("{uid} {r}");
    let sheets = p.sheets.iter().map(|s| doc(&s.file, s.items.iter().map(|i| match &i.kind {
        coppercraft_model::sch::Kind::Component(c) => part(&c.unique_id, &c.designator),
        _ => sheet_obj(i, false).same.to_string(),
    }).collect()));
    let boards = p.boards.iter().map(|b| doc(&b.file, b.items.iter().map(|i| {
        let mut i = pcb::Item { id: Id(0), origin: None, ..(**i).clone() };
        i.each_net(|n| *n = None);
        hash(&i).to_string()
    }).chain(b.components.iter().map(|c| part(&c.unique_id, &c.designator))).collect()));
    sheets.chain(boards).collect()
}

/// What the documents of `base` are called in `theirs`, a later import of the same project. One
/// that is no longer where it was is the new one of its file name that holds the same, or is gone.
/// Refused, naming the files, when several could be it.
pub(crate) fn between(base: &Project, theirs: &Project) -> Result<Names, String> {
    let (old, new) = (docs(base), docs(theirs));
    let same = |a: &Doc, b: &Doc| plain_path(&a.path) == plain_path(&b.path);
    let mut names: Names = old.iter().filter_map(|o| Some((o.name.to_lowercase(), new.iter().find(|n| same(o, n))?.name.clone()))).collect();
    let gone: Vec<&Doc> = old.iter().filter(|o| !new.iter().any(|n| same(o, n))).collect();
    let added: Vec<&Doc> = new.iter().filter(|n| !old.iter().any(|o| same(o, n))).collect();
    for g in &gone {
        let to: Vec<&&Doc> = added.iter().filter(|n| g.may_be(n)).collect();
        let from: Vec<&&Doc> = gone.iter().filter(|o| to.iter().any(|n| o.may_be(n))).collect();
        let list = |v: &[&&Doc]| v.iter().map(|d| d.path.as_str()).collect::<Vec<_>>().join(" and ");
        let name = match to[..] {
            // Beside the project it can have the name that another has now.
            [] if g.path.contains('/') => g.path.clone(),
            [] => format!("./{}", g.path),
            [n] if from.len() == 1 => n.name.clone(),
            _ => return Err(format!("{} {} moved in Altium, and it is not clear which document is which now: {}. They have one file name and much the same in them", list(&from), if from.len() == 1 { "was" } else { "were" }, list(&to))),
        };
        names.insert(g.name.to_lowercase(), name);
    }
    // Nothing goes by capital letters.
    if names.iter().all(|(old, new)| *old == new.to_lowercase()) {
        names.clear();
    }
    Ok(names)
}

/// Give the documents of `p` the names they have in `to`, also where its objects say what file
/// they came from. A top sheet that shares its name is then named by its file.
pub(crate) fn rename(p: &mut Project, to: &Names) {
    if to.is_empty() {
        return;
    }
    let top = top_sheet(p);
    let now = |file: &mut String| if let Some(new) = to.get(&file.to_lowercase()) { file.clone_from(new) };
    let origin = |o: &mut Option<Origin>| if let Some(o) = o { now(&mut o.file) };
    for s in &mut p.sheets {
        now(&mut s.file);
        s.items.iter_mut().for_each(|i| origin(&mut i.origin));
    }
    for b in &mut p.boards {
        let b = &mut **b;
        now(&mut b.file);
        b.items.iter_mut().chain(b.shelved.iter_mut()).for_each(|i| origin(&mut i.origin));
        for c in &mut b.components {
            origin(&mut c.origin);
            c.footprint.items.iter_mut().for_each(|i| origin(&mut i.origin));
            c.footprint.bodies.iter_mut().for_each(|b| origin(&mut b.origin));
        }
    }
    if let Some(file) = top.map(|t| p.sheets[t].file.clone()).filter(|f| f.contains('/')) {
        p.params.iter_mut().filter(|x| x.name.eq_ignore_ascii_case(TOP_PARAM)).for_each(|x| x.value.clone_from(&file));
    }
}

/// Why a document made here cannot be told from one of its file name that Altium has in a folder.
pub(crate) fn made_twice(ours: &Project, theirs: &Project, sheets: &[(usize, usize)], boards: &[(usize, usize)]) -> Option<String> {
    let (here, there) = (docs(ours), docs(theirs));
    let sheet = sheets.iter().filter(|p| ours.sheets[p.0].imported == 0).copied();
    let board = boards.iter().filter(|p| ours.boards[p.0].imported == 0).map(|(i, j)| (ours.sheets.len() + i, theirs.sheets.len() + j));
    sheet.chain(board).map(|(i, j)| (&here[i], &there[j])).find(|(a, b)| b.path.contains('/') && plain_path(&a.name) != plain_path(&b.path) && !a.alike(b)).map(|(a, b)| {
        format!("{} was made here, and Altium has another document of that name, {}: give one of them another name", if a.name.is_empty() { base_name(&b.path) } else { &a.name }, b.path)
    })
}

/// What to call the documents of these designs, which have one set of ids, where several have one
/// name: `Top (B/Top.SchDoc)`.
pub(crate) fn called(all: [&Project; 3], theirs: &Project) -> HashMap<Id, String> {
    let mut docs: HashMap<Id, (bool, &str, &str)> = HashMap::new();
    for p in all {
        docs.extend(p.sheets.iter().map(|s| (s.id, (true, s.name.as_str(), s.file.as_str()))));
        docs.extend(p.boards.iter().map(|b| (b.id, (false, b.name.as_str(), b.file.as_str()))));
    }
    let mut uses: HashMap<(bool, String), usize> = HashMap::new();
    docs.values().for_each(|d| *uses.entry((d.0, d.1.to_lowercase())).or_default() += 1);
    docs.iter().filter(|(_, d)| uses[&(d.0, d.1.to_lowercase())] > 1).map(|(id, d)| (*id, format!("{} ({})", d.1, path_in(theirs, d.2)))).collect()
}

/// `p` with its documents named as `called` has them, to say what changed.
pub(crate) fn said(p: &Project, called: &HashMap<Id, String>) -> Project {
    let mut p = p.clone();
    for s in &mut p.sheets {
        if let Some(name) = called.get(&s.id) {
            s.name.clone_from(name);
        }
    }
    for b in &mut p.boards {
        if let Some(name) = called.get(&b.id) {
            b.name.clone_from(name);
        }
    }
    p
}
