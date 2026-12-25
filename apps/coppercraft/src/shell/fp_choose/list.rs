//! The rows of Choose Footprint. What the libraries hold is read once, when the window opens;
//! sorting and searching run on their own thread, so typing never waits for them.

use crate::shell::jobs::Job;
use coppercraft_engine::Session;
use coppercraft_engine::commands::footprint;
use coppercraft_model::pcb;
use std::collections::HashMap;
use std::sync::Arc;

pub(super) struct Row {
    pub name: String,
    pub library: String,
    /// The first part that links to it, which tells two of one name in one library apart.
    pub part: Option<String>,
    pub users: usize,
    pub pads: usize,
    pub fits: bool,
    /// What the part or component has now.
    pub current: bool,
    /// The name in lower case, then everything else the search looks in.
    key: String,
    text: String,
}

/// Which rows are listed.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(super) enum Only {
    Fits,
    #[default]
    All,
    /// One library, by its place in [`List::libraries`].
    Library(usize),
}

/// Every footprint, in the order it is listed: those that fit first.
#[derive(Default)]
pub(super) struct List {
    pub rows: Vec<Row>,
    /// The project's own first and the built-in ones last.
    pub libraries: Vec<String>,
}

/// The rows a search found.
#[derive(Default)]
pub(super) struct Found {
    asked: Option<(String, Only)>,
    pub shown: Vec<u32>,
    /// How many the search finds of those that fit, of all, and in each library.
    pub fits: usize,
    pub all: usize,
    pub libraries: Vec<usize>,
}

/// One row for each footprint of each library. Two with one name are two rows, but a built-in
/// one is left out when a project library has the same, as linking would take that one.
pub(super) fn rows(s: &Session, target: &str, now: Option<&str>, fits: impl Fn(&pcb::Footprint) -> bool) -> Vec<Row> {
    let own = s.project_lib_path();
    let about: HashMap<&str, (&str, &str)> = s.library.parts.iter().map(|p| (p.id.as_str(), (coppercraft_model::param(&p.params, "Package").unwrap_or_default(), p.description.as_str()))).collect();
    let listed = footprint::listed(s, own.as_deref(), true, |_| true);
    let mut out: Vec<Row> = Vec::with_capacity(listed.len());
    for same in listed.chunk_by(|a, b| a.footprint.name.eq_ignore_ascii_case(&b.footprint.name)) {
        for e in same.iter().filter(|e| e.library != "Built-in" || !same.iter().any(|o| o.library != "Built-in" && o.footprint == e.footprint)) {
            let mut text = format!("{} {}", e.library, e.footprint.description);
            for id in &e.parts {
                let (package, description) = about.get(id).copied().unwrap_or_default();
                text.extend([" ", id, " ", package, " ", description]);
            }
            out.push(Row {
                name: e.footprint.name.clone(),
                library: e.library.into(),
                part: e.parts.first().map(|p| p.to_string()),
                users: e.parts.len(),
                pads: super::pads(e.footprint).count(),
                fits: fits(e.footprint),
                current: now.map_or_else(|| e.parts.contains(&target), |n| n.eq_ignore_ascii_case(&e.footprint.name)),
                key: String::new(),
                text,
            });
        }
    }
    out
}

impl List {
    fn new(mut rows: Vec<Row>) -> List {
        for r in &mut rows {
            r.key = r.name.to_lowercase();
            r.text = r.text.to_lowercase();
        }
        let place = |l: &str| match l { "Project" => 0, "Built-in" => 2, _ => 1 };
        rows.sort_by(|a, b| (!a.fits, &a.key, place(&a.library), &a.library).cmp(&(!b.fits, &b.key, place(&b.library), &b.library)));
        let mut libraries: Vec<String> = vec![];
        for r in &rows {
            if !libraries.contains(&r.library) { libraries.push(r.library.clone()) }
        }
        libraries.sort_by(|a, b| (place(a), a).cmp(&(place(b), b)));
        List { rows, libraries }
    }

    /// The rows with every word of `search`: a name that starts with it comes before one that
    /// has it further on, and that before a word found only in the parts' descriptions.
    fn find(&self, search: &str, only: Only) -> Found {
        let search_low = search.to_lowercase();
        let words: Vec<&str> = search_low.split_whitespace().collect();
        let mut found = Found { asked: Some((search.into(), only)), libraries: vec![0; self.libraries.len()], ..Default::default() };
        let mut hits: Vec<(bool, u8, u32)> = vec![];
        for (i, r) in self.rows.iter().enumerate() {
            if !words.iter().all(|w| r.key.contains(w) || r.text.contains(w)) { continue }
            let library = self.libraries.iter().position(|l| *l == r.library).unwrap_or(0);
            found.all += 1;
            found.fits += r.fits as usize;
            found.libraries[library] += 1;
            if match only { Only::Fits => r.fits, Only::All => true, Only::Library(l) => l == library } {
                let rank = words.iter().map(|w| if r.key.starts_with(w) { 0 } else if r.key.contains(w) { 1 } else { 2 }).max().unwrap_or(0);
                hits.push((!r.fits, rank, i as u32));
            }
        }
        hits.sort_unstable();
        found.shown = hits.into_iter().map(|h| h.2).collect();
        found
    }
}

impl Found {
    /// Is this the answer to that question?
    pub fn answers(&self, search: &str, only: Only) -> bool {
        self.asked.as_ref().is_some_and(|(s, o)| s == search && *o == only)
    }
}

/// The search thread.
pub(super) struct Work(Job<(Arc<List>, Found)>);

impl Work {
    /// Sort the rows, and list those that fit, or all when none does.
    pub fn first(ctx: &egui::Context, rows: Vec<Row>) -> Work {
        Work(Job::start("Listing the footprints", ctx, move |_| {
            let list = List::new(rows);
            let only = if list.rows.iter().any(|r| r.fits) { Only::Fits } else { Only::All };
            let found = list.find("", only);
            (Arc::new(list), found)
        }))
    }

    pub fn next(ctx: &egui::Context, list: Arc<List>, search: &str, only: Only) -> Work {
        let search = search.to_string();
        Work(Job::start("Searching the footprints", ctx, move |_| {
            let found = list.find(&search, only);
            (list, found)
        }))
    }

    /// What it found, once it is done. A search that failed finds nothing.
    pub fn poll(&mut self) -> Option<(Arc<List>, Found)> {
        self.0.poll_done().map(Result::unwrap_or_default)
    }
}
