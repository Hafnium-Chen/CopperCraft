//! Documents of one file name in different folders of an Altium project. An import calls the first
//! of them by its file name alone and the others by their path, so what one is called follows from
//! the order of the list: a document added before another of its name takes that name over. Before
//! two imports are compared, their documents are given one set of names, by where they are.

use crate::altium_merge::{hash, sheet_obj};
use coppercraft_connect::top::{TOP_PARAM, top_sheet};
use coppercraft_model::altium_link::{base_name, plain_path};
use coppercraft_model::geom::Point;
use coppercraft_model::sch::Kind;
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
    /// Its parts: the unique id, and the designator with its place.
    parts: Vec<(String, String)>,
    /// Its other objects, without ids.
    marks: HashSet<String>,
}

impl Doc {
    /// Whether the two hold the same circuit or board, some edits aside. Their parts say so where
    /// both have any: unrelated sheets can share all of a company's frame. With `places`, a part
    /// is also known by where it is, as one made here can have another unique id in Altium's files.
    fn alike(&self, other: &Doc, places: bool) -> bool {
        let most = |same: usize, a: usize, b: usize| 2 * same > a.min(b);
        if self.file.is_some() && self.file == other.file {
            return true;
        }
        if self.parts.is_empty() || other.parts.is_empty() {
            return most(self.marks.intersection(&other.marks).count(), self.marks.len(), other.marks.len());
        }
        let one = |a: &(String, String), b: &(String, String)| !a.0.is_empty() && a.0 == b.0 || (places || a.0.is_empty() || b.0.is_empty()) && a.1 == b.1;
        most(self.parts.iter().filter(|a| other.parts.iter().any(|b| one(a, b))).count(), self.parts.len(), other.parts.len())
    }

    fn may_be(&self, other: &Doc) -> bool {
        base_name(&self.path).eq_ignore_ascii_case(base_name(&other.path)) && self.alike(other, false)
    }
}

/// The path of the document called `file` in `p`, as far as its Altium link tells.
fn path_in(p: &Project, file: &str) -> String {
    p.altium_path(file).unwrap_or_else(|| file.trim_start_matches("./")).to_string()
}

fn docs(p: &Project) -> Vec<Doc> {
    let doc = |name: &String, parts, marks| {
        let path = path_in(p, name);
        Doc { name: name.clone(), file: p.altium.as_ref().and_then(|l| l.files.get(&path).cloned()), path, parts, marks }
    };
    let part = |uid: &String, r: &str, at: Point| (uid.clone(), format!("{r} {at:?}"));
    let sheets = p.sheets.iter().map(|s| {
        let parts = s.items.iter().filter_map(|i| if let Kind::Component(c) = &i.kind { Some(part(&c.unique_id, &c.designator, c.placement.at)) } else { None });
        let marks = s.items.iter().filter(|i| !matches!(i.kind, Kind::Component(_))).map(|i| sheet_obj(i, false).same.to_string());
        doc(&s.file, parts.collect(), marks.collect())
    });
    let boards = p.boards.iter().map(|b| {
        let marks = b.items.iter().map(|i| {
            let mut i = pcb::Item { id: Id(0), origin: None, ..(**i).clone() };
            i.each_net(|n| *n = None);
            hash(&i).to_string()
        });
        doc(&b.file, b.components.iter().map(|c| part(&c.unique_id, &c.designator, c.placement.at)).collect(), marks.collect())
    });
    sheets.chain(boards).collect()
}

/// What the documents of `base` are called in `theirs`, a later import of the same project. One
/// that is no longer where it was is the new one of its file name that holds the same, or is gone.
/// Also says which were moved. Refused, naming the files, when several could be it.
pub(crate) fn between(base: &Project, theirs: &Project) -> Result<(Names, Vec<String>), String> {
    let (old, new) = (docs(base), docs(theirs));
    let same = |a: &Doc, b: &Doc| plain_path(&a.path) == plain_path(&b.path);
    let mut names: Names = old.iter().filter_map(|o| Some((o.name.to_lowercase(), new.iter().find(|n| same(o, n))?.name.clone()))).collect();
    let gone: Vec<&Doc> = old.iter().filter(|o| !new.iter().any(|n| same(o, n))).collect();
    let added: Vec<&Doc> = new.iter().filter(|n| !old.iter().any(|o| same(o, n))).collect();
    let mut moved = vec![];
    for g in &gone {
        let to: Vec<&&Doc> = added.iter().filter(|n| g.may_be(n)).collect();
        let from: Vec<&&Doc> = gone.iter().filter(|o| to.iter().any(|n| o.may_be(n))).collect();
        let list = |v: &[&&Doc]| v.iter().map(|d| d.path.as_str()).collect::<Vec<_>>().join(" and ");
        let name = match to[..] {
            // Beside the project it can have the name that another has now.
            [] if g.path.contains('/') => g.path.clone(),
            [] => format!("./{}", g.path),
            [n] if from.len() == 1 => {
                moved.push(format!("{} is now {}", g.path, n.path));
                n.name.clone()
            }
            _ => return Err(format!("{} {} moved in Altium, and it is not clear which document is which now: {}. They have one file name and much the same in them", list(&from), if from.len() == 1 { "was" } else { "were" }, list(&to))),
        };
        names.insert(g.name.to_lowercase(), name);
    }
    // Nothing goes by capital letters.
    if names.iter().all(|(old, new)| *old == new.to_lowercase()) {
        names.clear();
    }
    Ok((names, moved))
}

/// Give the documents of `p` the names they have in `to`, also where its objects say what file
/// they came from. One made here keeps its name. A top sheet that shares its name, or was named by
/// its file, is then named by the new file.
pub(crate) fn rename(p: &mut Project, to: &Names) {
    if to.is_empty() {
        return;
    }
    let top = top_sheet(p).map(|t| (t, p.sheets[t].file.clone()));
    let now = |file: &mut String| if let Some(new) = to.get(&file.to_lowercase()) { file.clone_from(new) };
    let origin = |o: &mut Option<Origin>| if let Some(o) = o { now(&mut o.file) };
    for s in &mut p.sheets {
        if s.imported > 0 {
            now(&mut s.file);
        }
        s.items.iter_mut().for_each(|i| origin(&mut i.origin));
    }
    for b in &mut p.boards {
        let b = &mut **b;
        if b.imported > 0 {
            now(&mut b.file);
        }
        b.items.iter_mut().chain(b.shelved.iter_mut()).for_each(|i| origin(&mut i.origin));
        for c in &mut b.components {
            origin(&mut c.origin);
            c.footprint.items.iter_mut().for_each(|i| origin(&mut i.origin));
            c.footprint.bodies.iter_mut().for_each(|b| origin(&mut b.origin));
        }
    }
    if let Some((t, was)) = top {
        let file = &p.sheets[t].file;
        let named = |x: &&mut coppercraft_model::Param| x.name.eq_ignore_ascii_case(TOP_PARAM) && (file.contains('/') || x.value.trim().eq_ignore_ascii_case(&was));
        p.params.iter_mut().filter(named).for_each(|x| x.value.clone_from(file));
    }
}

/// Why a document made here cannot be told from one of its file name that Altium has in a folder,
/// or has where an imported one was called that until `to`.
pub(crate) fn made_twice(ours: &Project, theirs: &Project, to: &Names, sheets: &[(usize, usize)], boards: &[(usize, usize)]) -> Option<String> {
    let (here, there) = (docs(ours), docs(theirs));
    let sheet = sheets.iter().filter(|p| ours.sheets[p.0].imported == 0).copied();
    let board = boards.iter().filter(|p| ours.boards[p.0].imported == 0).map(|(i, j)| (ours.sheets.len() + i, theirs.sheets.len() + j));
    sheet.chain(board).map(|(i, j)| (&here[i], &there[j])).find(|(a, b)| (b.path.contains('/') && plain_path(&a.name) != plain_path(&b.path) || to.contains_key(&a.name.to_lowercase())) && !a.alike(b, true)).map(|(a, b)| {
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
