//! The changes between two versions as a table's rows: one for each thing that differs, with what
//! it was and what it is, and one for each net whose tracks changed.

use crate::shell::panel_parts::{Col, More, Table};
use crate::shell::panel_rows::{error_ink, warn_ink};
use crate::shell::props::spaced;
use coppercraft_model::pcb::{Board, Kind as Item};
use coppercraft_model::{Id, Project};
use coppercraft_vcs::{Change, ChangeKind};
use egui::{Color32, Ui};
use solidcraft_theme::Tokens;
use std::collections::{BTreeMap, HashMap};

/// Below this width a [`table`] leaves the document out: the row's tip has it.
const NARROW: f32 = 560.0;

/// One thing that differs.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub kind: ChangeKind,
    pub object: String,
    pub before: String,
    pub after: String,
    pub document: String,
    /// `sheet`, `board` or `project`, its id, and the objects there this is about.
    pub on: &'static str,
    pub doc: Option<Id>,
    pub ids: Vec<Id>,
}

/// The colour a kind of change is written in.
pub fn color(k: ChangeKind) -> Color32 {
    let t = Tokens::get();
    match k {
        ChangeKind::Added if solidcraft_theme::is_dark() => Color32::from_rgb(0x7F, 0xD0, 0xA0),
        ChangeKind::Added => t.form_success,
        ChangeKind::Changed => warn_ink(&t),
        ChangeKind::Removed => error_ink(&t),
    }
}

pub fn word(k: ChangeKind) -> &'static str {
    match k {
        ChangeKind::Added => "Added",
        ChangeKind::Removed => "Removed",
        ChangeKind::Changed => "Changed",
    }
}

/// The name of the net each track, arc and via of a board is on.
fn nets(b: &Board) -> HashMap<Id, &str> {
    b.items.iter().filter(|i| matches!(i.kind, Item::Track { .. } | Item::Arc { .. } | Item::Via(_))).filter_map(|i| Some((i.id, b.net_name(i.net?)?))).collect()
}

/// The copper of one net: how long it is, and its vias.
fn copper(b: Option<&Board>, net: &str) -> (i64, usize) {
    let Some((b, net)) = b.and_then(|b| Some((b, b.net(net)?))) else { return (0, 0) };
    (coppercraft_drc::net_length(b, net), b.items.iter().filter(|i| i.net == Some(net) && matches!(i.kind, Item::Via(_))).count())
}

/// The rows for `changes`, which made `to` of `from`: added, then changed, then removed.
pub fn rows(from: &Project, to: &Project, changes: &[Change], mm: bool) -> Vec<Row> {
    let mut out = vec![];
    // Every net whose copper changed, by board, with the objects that did.
    let mut routes: BTreeMap<(Id, String), Vec<Id>> = BTreeMap::new();
    let mut known: HashMap<Id, [HashMap<Id, &str>; 2]> = HashMap::new();
    let board = |p: &Project, id: Id| p.boards.iter().position(|b| b.id == id);
    for c in changes {
        if let (true, Some(doc), Some(id)) = (["track", "arc", "via"].contains(&c.object), c.doc, c.id) {
            let maps = known.entry(doc).or_insert_with(|| [from, to].map(|p| board(p, doc).map(|i| nets(&p.boards[i])).unwrap_or_default()));
            if let Some(net) = maps[1].get(&id).or(maps[0].get(&id)) {
                routes.entry((doc, net.to_string())).or_default().push(id);
                continue;
            }
        }
        let document = match c.on {
            "sheet" => to.sheets.iter().chain(from.sheets.iter()).find(|s| Some(s.id) == c.doc).map(|s| s.name.clone()),
            "board" => to.boards.iter().chain(from.boards.iter()).find(|b| Some(b.id) == c.doc).map(|b| b.name.clone()),
            _ => None,
        };
        let row = |object: String, before: &str, after: &str| Row {
            kind: c.change,
            object,
            before: before.into(),
            after: after.into(),
            document: document.clone().unwrap_or_else(|| "Project".into()),
            on: c.on,
            doc: c.doc,
            ids: c.id.into_iter().collect(),
        };
        if c.details.is_empty() {
            out.push(row(c.name.clone(), "", ""));
        }
        out.extend(c.details.iter().map(|d| {
            let object = match d.what.strip_prefix("pad ").and_then(|p| p.strip_suffix(" net")) {
                Some(pad) => format!("{}.{pad} net", c.name),
                None => format!("{} {}", c.name, d.what).trim_end().to_string(),
            };
            row(object, &d.from, &d.to)
        }));
    }
    for ((doc, net), ids) in routes {
        let (a, b) = (board(from, doc).map(|i| &from.boards[i]), board(to, doc).map(|i| &to.boards[i]));
        let (was, is) = (copper(a.map(|b| &**b), &net), copper(b.map(|b| &**b), &net));
        // The vias are named where they are what differs, or all there is.
        let vias = was.1 != is.1;
        let say = |(long, n): (i64, usize)| {
            let long = (long > 0).then(|| spaced(long, mm));
            let vias = (n > 0 && (vias || long.is_none())).then(|| format!("{n} via{}", if n == 1 { "" } else { "s" }));
            long.into_iter().chain(vias).collect::<Vec<_>>().join(", ")
        };
        let kind = match (was, is) {
            ((0, 0), _) => ChangeKind::Added,
            (_, (0, 0)) => ChangeKind::Removed,
            _ => ChangeKind::Changed,
        };
        let document = b.or(a).map(|b| b.name.clone()).unwrap_or_default();
        out.push(Row { kind, object: format!("{net} route"), before: say(was), after: say(is), document, on: "board", doc: Some(doc), ids });
    }
    out.sort_by_key(|r| match r.kind {
        ChangeKind::Added => 0,
        ChangeKind::Changed => 1,
        ChangeKind::Removed => 2,
    });
    out
}

fn plural(object: &str, n: usize) -> String {
    let name = match object {
        "component" => "part".to_string(),
        o => o.replace('_', " "),
    };
    match name.as_str() {
        _ if n == 1 => format!("1 {name}"),
        s if s.ends_with(['s', 'x', 'h']) => format!("{n} {name}es"),
        s if s.ends_with('y') => format!("{n} {}ies", &s[..s.len() - 1]),
        _ => format!("{n} {name}s"),
    }
}

/// A document's changes on one line: "6 parts: footprint 0603 to 0402, 2 tracks added".
pub fn summary<'a>(changes: impl Iterator<Item = &'a Change>) -> String {
    const SAID: usize = 3;
    let mut groups: Vec<(&str, ChangeKind, Vec<&Change>)> = vec![];
    for c in changes {
        match groups.iter_mut().find(|g| g.0 == c.object && g.1 == c.change) {
            Some(g) => g.2.push(c),
            None => groups.push((c.object, c.change, vec![c])),
        }
    }
    // Parts first: they say most.
    groups.sort_by_key(|g| g.0 != "component");
    let say = |(object, kind, all): &(&str, ChangeKind, Vec<&Change>)| {
        let n = plural(object, all.len());
        if *kind != ChangeKind::Changed {
            return format!("{n} {}", word(*kind).to_lowercase());
        }
        let mut whats: Vec<&str> = vec![];
        for d in all.iter().flat_map(|c| &c.details).filter(|d| !d.what.is_empty()) {
            let what = if d.what.starts_with("pad ") { "nets" } else { &d.what };
            if !whats.contains(&what) {
                whats.push(what);
            }
        }
        let first = all[0].details.first();
        match first.filter(|d| all.iter().all(|c| c.details.len() == 1 && c.details.first() == Some(d))) {
            Some(d) if !d.what.is_empty() => format!("{n}: {} {} to {}", d.what, short(&d.from), short(&d.to)),
            _ if whats.is_empty() => format!("{n} changed"),
            _ => format!("{n}: {}", whats.into_iter().take(SAID).collect::<Vec<_>>().join(" and ")),
        }
    };
    let mut said: Vec<String> = groups.iter().take(SAID).map(say).collect();
    if groups.len() > SAID {
        said.push(format!("and {} more", groups[SAID..].iter().map(|g| g.2.len()).sum::<usize>()));
    }
    said.join(", ")
}

fn short(value: &str) -> &str {
    if value.is_empty() { "none" } else { value }
}

/// `count` rows, `height` high in all. Gives the one that was clicked.
pub fn table<'r>(ui: &mut Ui, id: &str, height: f32, count: usize, row: &dyn Fn(usize) -> &'r Row, picked: Option<usize>, reveal: Option<usize>) -> Option<usize> {
    let col = |title, width| Col { title, width, right: false };
    let wide = ui.available_width();
    let all = [col("Change", 66.0), col("Object", (wide * 0.14).clamp(120.0, 240.0)), col("Before", 0.0), col("After", 0.0), col("Document", 122.0)];
    let few = [col("Change", 54.0), col("Object", 0.0), col("Before", 0.0), col("After", 0.0)];
    let mut tip = |_: &mut Ui, i: usize, r: &egui::Response| {
        r.clone().on_hover_ui(|ui| {
            let r = row(i);
            ui.label(format!("{} in {}", r.object, r.document));
            let (before, after) = (short(&r.before), short(&r.after));
            match r.kind {
                ChangeKind::Changed if !r.before.is_empty() => ui.label(format!("Was {before}, is {after}")),
                ChangeKind::Removed => ui.label(format!("Removed: {before}")),
                _ => ui.label(format!("{}: {after}", word(r.kind))),
            };
        });
    };
    let table = Table {
        id,
        cols: if wide < NARROW { &few } else { &all },
        rows: count,
        tip: "",
        selected: |i| picked == Some(i),
        cell: |i: usize, c: usize| {
            let r = row(i);
            let cells: [&str; 5] = [word(r.kind), &r.object, &r.before, &r.after, &r.document];
            cells[c].to_string()
        },
    };
    let ink = |i: usize, c: usize| (c == 0).then(|| color(row(i).kind));
    table.show_more(ui, height, None, More { ink: Some(&ink), row: Some(&mut tip), reveal, ..Default::default() }).picked.map(|p| p.0)
}
