//! The change order's rows in their groups, and what a tick does to the rows that depend on it.

use crate::shell::dialog::Mark;
use coppercraft_engine::commands::eco::{Change, Kind};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// One change in the words the list shows.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Line {
    /// "Add Component", "Rename Pin": its group is the plural of this.
    pub action: String,
    pub object: String,
    pub from: Option<String>,
    pub to: Option<String>,
}

impl Line {
    /// The change as plain text: "10k to 47k".
    pub fn detail(&self) -> String {
        match (&self.from, &self.to) {
            (Some(from), Some(to)) => format!("{from} to {to}"),
            (from, to) => from.as_ref().or(to.as_ref()).cloned().unwrap_or_default(),
        }
    }

    pub fn mark(&self) -> Mark {
        match self.action.split(' ').next() {
            Some("Add") => Mark::Added,
            Some("Remove") => Mark::Removed,
            _ => Mark::Changed,
        }
    }

    /// The sign in one word, as the Action column has it.
    pub fn verb(&self) -> &'static str {
        match self.mark() {
            Mark::Added => "Add",
            Mark::Removed => "Remove",
            _ => "Change",
        }
    }
}

#[derive(Debug)]
pub struct Row {
    /// What `leave_out` calls it; for a library update the name of its part, which is what is ticked.
    pub id: String,
    pub line: Line,
    /// The file it changes.
    pub document: String,
    /// The rows this one cannot be made without.
    needs: Vec<usize>,
    /// The part of a library update it belongs to: its rows go together.
    target: Option<usize>,
    pub on: bool,
    /// Turned off because a row it needs is off, so it comes back with that row.
    pub followed: bool,
    /// Why it cannot be made.
    pub problem: Option<String>,
    /// Validate Changes found that it can be made.
    pub checked: bool,
    pub done: bool,
}

pub struct Group {
    pub title: String,
    rows: Range<usize>,
    pub closed: bool,
}

/// What the chips leave in the list.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Show {
    #[default]
    All,
    Only(Mark),
    Warnings,
    Errors,
}

/// One line of the table.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Entry {
    /// A group, how many of its rows are in the list, and how many of those are ticked.
    Group { group: usize, rows: usize, on: usize },
    Row(usize),
}

#[derive(Default)]
pub struct List {
    pub rows: Vec<Row>,
    pub groups: Vec<Group>,
}

fn shown(value: Option<String>) -> String {
    match value {
        None => "(none)".into(),
        Some(v) if v.is_empty() => "(empty)".into(),
        Some(v) => v,
    }
}

impl List {
    /// The engine's list, which is in the order of its groups. `document` names the file a change is in.
    pub fn design(changes: Vec<Change>, document: impl Fn(&Change) -> String) -> Self {
        let at: HashMap<String, usize> = changes.iter().enumerate().map(|(i, c)| (c.id.clone(), i)).collect();
        let kinds: Vec<Kind> = changes.iter().map(|c| c.kind).collect();
        let rows = changes.into_iter().map(|c| {
            let (document, title) = (document(&c), c.kind.title());
            let needs = c.needs.iter().filter_map(|n| at.get(n).copied()).collect();
            let mut line = Line { action: title.strip_suffix('s').unwrap_or(title).into(), object: c.object, from: c.from, to: c.to };
            if line.mark() == Mark::Changed {
                (line.from, line.to) = (Some(shown(line.from)), Some(shown(line.to)));
            }
            Row { id: c.id, line, document, needs, target: None, on: true, followed: false, problem: c.problem, checked: false, done: false }
        }).collect();
        let mut list = Self { rows, groups: vec![] };
        list.group(|i| kinds[i].title().to_string());
        // One line per pad is the bulk of a new board, and rarely what is looked for.
        for g in list.groups.iter_mut().filter(|g| g.title == Kind::ChangePadNet.title()) {
            g.closed = list.rows[g.rows.clone()].iter().all(|r| r.problem.is_none());
        }
        list
    }

    /// The rows of a library update: each with its document, and the number and name of its part. All of them are ticked.
    pub fn library(lines: Vec<(Line, String, usize, String)>) -> Self {
        const ORDER: [&str; 13] = ["Update Symbol", "Set Footprint", "Update Footprint", "Remove Pin", "Add Pin", "Rename Pin", "Change Pin", "Undo Pin Swap", "Change Symbol", "Remove Pad", "Add Pad", "Change Pad", "Change Footprint"];
        let mut rows: Vec<Row> = lines.into_iter().map(|(line, document, target, id)| Row { id, line, document, needs: vec![], target: Some(target), on: true, followed: false, problem: None, checked: false, done: false }).collect();
        rows.sort_by_key(|r| ORDER.iter().position(|a| *a == r.line.action));
        let mut list = Self { rows, groups: vec![] };
        let titles: Vec<String> = list.rows.iter().map(|r| format!("{}s", r.line.action)).collect();
        list.group(|i| titles[i].clone());
        list
    }

    fn group(&mut self, title: impl Fn(usize) -> String) {
        for i in 0..self.rows.len() {
            let title = title(i);
            match self.groups.last_mut() {
                Some(g) if g.title == title => g.rows.end = i + 1,
                _ => self.groups.push(Group { title, rows: i..i + 1, closed: false }),
            }
        }
    }

    /// The ticks and folds of `old`, for the changes that are still in the list.
    pub fn keep(&mut self, old: &List) {
        let off: HashMap<&str, bool> = old.rows.iter().filter(|r| !r.on).map(|r| (r.id.as_str(), r.followed)).collect();
        for r in &mut self.rows {
            if let Some(&followed) = off.get(r.id.as_str()) {
                (r.on, r.followed) = (false, followed);
            }
        }
        self.untick_dependents();
        for g in &mut self.groups {
            if let Some(o) = old.groups.iter().find(|o| o.title == g.title) {
                g.closed = o.closed;
            }
        }
    }

    /// Tick or untick `which`. What cannot be made without an unticked change goes off with it, and
    /// comes back with it; what a ticked change needs is ticked too.
    pub fn set(&mut self, which: &[usize], on: bool) {
        if let Some(targets) = which.iter().map(|&i| self.rows[i].target).collect::<Option<HashSet<usize>>>() {
            for r in self.rows.iter_mut().filter(|r| r.target.is_some_and(|t| targets.contains(&t))) {
                (r.on, r.checked) = (on, r.checked && on && r.on);
            }
            return;
        }
        let mut todo = which.to_vec();
        while let Some(i) = todo.pop() {
            let r = &mut self.rows[i];
            if r.on != on {
                (r.on, r.checked) = (on, false);
                if on { todo.extend(&r.needs) }
            }
            r.followed = false;
        }
        if !on {
            return self.untick_dependents();
        }
        loop {
            let back: Vec<usize> = (0..self.rows.len()).filter(|&i| self.rows[i].followed && self.rows[i].needs.iter().all(|&n| self.rows[n].on)).collect();
            if back.is_empty() { return }
            for i in back {
                (self.rows[i].on, self.rows[i].followed) = (true, false);
            }
        }
    }

    fn untick_dependents(&mut self) {
        loop {
            let off: Vec<usize> = (0..self.rows.len()).filter(|&i| self.rows[i].on && self.rows[i].needs.iter().any(|&n| !self.rows[n].on)).collect();
            if off.is_empty() { return }
            for i in off {
                let r = &mut self.rows[i];
                (r.on, r.followed, r.checked) = (false, true, false);
            }
        }
    }

    /// After a check: a ticked change that was not made and does not wait for one with a problem
    /// has one itself.
    pub fn fail_unmade(&mut self, why: &str) {
        let mut waits: Vec<bool> = self.rows.iter().map(|r| r.problem.is_some()).collect();
        while let Some(i) = (0..waits.len()).find(|&i| !waits[i] && self.rows[i].needs.iter().any(|&n| waits[n])) {
            waits[i] = true;
        }
        for (r, waits) in self.rows.iter_mut().zip(waits) {
            if r.on && !r.checked && !waits { r.problem = Some(why.into()) }
        }
    }

    /// The unticked rows that row `i` needs, as "Add C4".
    pub fn waits_for(&self, i: usize) -> String {
        let of: Vec<String> = self.rows[i].needs.iter().map(|&n| &self.rows[n]).filter(|r| !r.on).map(|r| format!("{} {}", r.line.verb(), r.line.object)).collect();
        of.join(", ")
    }

    pub fn ticked(&self) -> impl Iterator<Item = &Row> {
        self.rows.iter().filter(|r| r.on)
    }

    /// The ticked rows that cannot be made.
    pub fn problems(&self) -> impl Iterator<Item = &Row> {
        self.ticked().filter(|r| r.problem.is_some())
    }

    /// The changes that are left out, by the names the engine takes.
    pub fn left_out(&self) -> Vec<String> {
        self.rows.iter().filter(|r| !r.on).map(|r| r.id.clone()).collect()
    }

    pub fn is_target_on(&self, target: usize) -> bool {
        self.ticked().any(|r| r.target == Some(target))
    }

    pub fn count(&self, show: Show) -> usize {
        self.rows.iter().filter(|r| r.passes(show, "")).count()
    }

    /// The rows of a group that the chips and the name filter leave in the list.
    pub fn rows_of(&self, group: usize, show: Show, name: &str) -> Vec<usize> {
        let name = name.trim().to_lowercase();
        self.groups[group].rows.clone().filter(|&i| self.rows[i].passes(show, &name)).collect()
    }

    /// The table: each group with something in it, and its rows unless it is folded. A name or an
    /// error that is looked for shows inside folded groups too.
    pub fn entries(&self, show: Show, name: &str) -> Vec<Entry> {
        let name = name.trim().to_lowercase();
        let mut out = vec![];
        for (group, g) in self.groups.iter().enumerate() {
            let at = out.len();
            let (mut rows, mut on) = (0, 0);
            let open = !g.closed || !name.is_empty() || show == Show::Errors;
            for i in g.rows.clone().filter(|&i| self.rows[i].passes(show, &name)) {
                (rows, on) = (rows + 1, on + usize::from(self.rows[i].on));
                if open { out.push(Entry::Row(i)) }
            }
            if rows > 0 { out.insert(at, Entry::Group { group, rows, on }) }
        }
        out
    }
}

impl Row {
    fn passes(&self, show: Show, name: &str) -> bool {
        let kind = match show {
            Show::All => true,
            Show::Only(mark) => self.line.mark() == mark,
            Show::Errors => self.on && self.problem.is_some(),
            Show::Warnings => false,
        };
        kind && (name.is_empty() || [Some(&self.line.object), self.line.from.as_ref(), self.line.to.as_ref()].into_iter().flatten().any(|t| t.to_lowercase().contains(name)))
    }
}
