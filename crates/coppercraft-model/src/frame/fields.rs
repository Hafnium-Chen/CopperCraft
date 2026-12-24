//! What a title block shows: the fields a sheet and its project fill, and what version control
//! and saving tell it.

use super::{Orientation, PAPERS, paper_of, paper_size};
use crate::Project;
use crate::geom::{Point, Rect};

/// What version control and saving tell a title block: set by whoever opens, saves or commits
/// the project, never stored in it. Not part of the design, so any two stamps compare equal: a
/// project read back from its files equals the one that was saved.
#[derive(Debug, Clone, Default)]
pub struct Stamp {
    /// The last commit's short id or tag, "+" when changed since.
    pub revision: String,
    /// The day of the last save or commit, YYYY-MM-DD.
    pub date: String,
    /// The file name each sheet is saved as, in sheet order.
    pub files: Vec<String>,
}

impl PartialEq for Stamp {
    fn eq(&self, _: &Stamp) -> bool {
        true
    }
}

/// The calendar day (YYYY-MM-DD) of a Unix time in seconds, in UTC (add the zone's offset first
/// for a local day).
pub fn date_of(secs: i64) -> String {
    let z = secs.div_euclid(86400) + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{:04}-{m:02}-{d:02}", yoe + era * 400 + i64::from(m <= 2))
}

/// The values a sheet's frame fills its fields from.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Fields(Vec<(String, String)>);

/// A field or parameter name as it is matched: case, spaces, `_` and `-` do not count, and
/// common short names mean the long ones.
pub fn key(name: &str) -> String {
    let k: String = name.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_ascii_lowercase();
    match k.as_str() {
        "rev" => "revision".into(),
        "number" | "docnumber" | "documentno" | "drawingnumber" | "partnumber" => "documentnumber".into(),
        "drawn" | "author" => "drawnby".into(),
        "checked" => "checkedby".into(),
        "organization" | "organisation" => "company".into(),
        "filename" | "file" => "documentname".into(),
        "sheet" => "sheetnumber".into(),
        "sheets" | "sheetcount" => "sheettotal".into(),
        "project" => "projectname".into(),
        _ => k,
    }
}

/// The number of a list entry's field: 2 for the key `rev2note` in the list "Rev".
fn list_index(key: &str, list: &str) -> Option<usize> {
    if list.is_empty() || !key.is_char_boundary(list.len().min(key.len())) || key.len() <= list.len() || !key[..list.len()].eq_ignore_ascii_case(list) {
        return None;
    }
    let digits: String = key[list.len()..].chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// Whether parameter `name` is part of the numbered list `list` ("Rev": `Rev1`, `Rev1 Date`).
pub fn in_list(name: &str, list: &str) -> bool {
    list_index(&key(name), list).is_some()
}

/// The sheet a sheet symbol stands for: by file name, then file stem, then sheet name.
pub fn child_sheet(project: &Project, ss: &crate::sch::SheetSymbol) -> Option<usize> {
    let low = |s: &str| s.to_lowercase();
    let stem = |s: &str| low(s.rsplit_once('.').map_or(s, |x| x.0));
    let sheets = &project.sheets;
    sheets
        .iter()
        .position(|s| !ss.file.is_empty() && low(&s.file) == low(&ss.file))
        .or_else(|| sheets.iter().position(|s| !ss.file.is_empty() && stem(&s.file) == stem(&ss.file)))
        .or_else(|| sheets.iter().position(|s| !ss.name.is_empty() && low(&s.name) == low(&ss.name)))
}

/// The order sheets are numbered and printed in: each top sheet (one no sheet symbol points at),
/// then the sheets below it depth first, a sheet's children in reading order (top to bottom, then
/// left to right). A sheet used by several symbols counts once; sheets reached by none follow in
/// project order. Every sheet appears exactly once.
pub fn sheet_order(project: &Project) -> Vec<usize> {
    sheet_tree(project).into_iter().map(|(i, _)| i).collect()
}

/// [`sheet_order`] with how deep each sheet sits below its top sheet (0 for a top sheet).
pub fn sheet_tree(project: &Project) -> Vec<(usize, usize)> {
    let n = project.sheets.len();
    let children: Vec<Vec<usize>> = project
        .sheets
        .iter()
        .enumerate()
        .map(|(si, s)| {
            let mut v: Vec<(Point, usize)> = s.items.iter().filter_map(|it| if let crate::sch::Kind::SheetSymbol(ss) = &it.kind { child_sheet(project, ss).filter(|&c| c != si).map(|c| (ss.at, c)) } else { None }).collect();
            v.sort_by_key(|(at, _)| (-at.y, at.x));
            v.into_iter().map(|x| x.1).collect()
        })
        .collect();
    let referenced: std::collections::HashSet<usize> = children.iter().flatten().copied().collect();
    let (mut out, mut seen) = (Vec::with_capacity(n), vec![false; n]);
    fn visit(i: usize, depth: usize, children: &[Vec<usize>], seen: &mut [bool], out: &mut Vec<(usize, usize)>) {
        if std::mem::replace(&mut seen[i], true) {
            return;
        }
        out.push((i, depth));
        for &c in &children[i] {
            visit(c, depth + 1, children, seen, out);
        }
    }
    for i in (0..n).filter(|i| !referenced.contains(i)).chain(0..n) {
        visit(i, 0, &children, &mut seen, &mut out);
    }
    out
}

/// The smallest landscape ISO paper (A4 to A0) that holds `extent` drawn from its bottom-left
/// corner, for a sheet saved without a size. None when it reaches below or left of the corner or
/// is bigger than A0.
pub fn paper_for(extent: Rect) -> Option<Point> {
    if extent.is_empty() {
        return Some(paper_size(&PAPERS[0], Orientation::Landscape));
    }
    if extent.min.x < 0 || extent.min.y < 0 {
        return None;
    }
    PAPERS.iter().filter(|p| p.name.starts_with('A') && p.name.len() == 2).map(|p| paper_size(p, Orientation::Landscape)).filter(|s| extent.max.x <= s.x && extent.max.y <= s.y).min_by_key(|s| s.x)
}

impl Fields {
    /// The fields of sheet `index` of `project`.
    pub fn of(project: &Project, index: usize) -> Fields {
        let mut f = Fields::default();
        let Some(sheet) = project.sheets.get(index) else { return f };
        f.set("Title", &sheet.name);
        let order = sheet_order(project);
        f.set("SheetNumber", &(order.iter().position(|&i| i == index).unwrap_or(index) + 1).to_string());
        f.set("SheetTotal", &order.len().to_string());
        let file = project.stamp.files.get(index).map(|f| f.rsplit('/').next().unwrap_or(f).to_string());
        f.set("DocumentName", &file.unwrap_or_else(|| format!("{}.{}", sheet.name, crate::file::SHEET_EXT)));
        f.set("ProjectName", &project.name);
        f.set("Size", &paper_of(sheet.size).map_or_else(|| "Custom".to_string(), |p| if p.name.len() == 1 { format!("ANSI {}", p.name) } else { p.name.to_string() }));
        f.set("Revision", &project.stamp.revision);
        f.set("Date", &project.stamp.date);
        f.add_params(project, &sheet.params);
        f
    }

    /// Fill in the project's parameters and a sheet's own (`own`, which win), and the current
    /// revision they add up to: a "Revision" parameter, else the newest entry of the "Rev" list,
    /// else what version control says.
    pub(super) fn add_params(&mut self, project: &Project, own: &[crate::Param]) {
        let given = |p: &&crate::Param| !p.value.trim().is_empty();
        // A sheet with its own notes or revision history shows those, not a mix with the project's.
        let has_list = |list: &str| own.iter().filter(given).any(|p| key(&p.name) == format!("{list}1"));
        let hidden: Vec<&str> = ["note", "rev"].into_iter().filter(|l| has_list(l)).collect();
        for p in project.params.iter().filter(|p| !hidden.iter().any(|l| in_list(&p.name, l))).chain(own).filter(given) {
            self.set(&p.name, &p.value);
        }
        let by_hand = project.params.iter().chain(own).filter(given).any(|p| key(&p.name) == "revision");
        let newest = self.0.iter().filter_map(|(k, v)| Some((k.strip_prefix("rev")?.parse::<usize>().ok()?, v))).max_by_key(|x| x.0).map(|x| x.1.clone());
        let current = newest.filter(|_| !by_hand).or_else(|| self.get("Revision").map(str::to_string)).unwrap_or_default();
        self.set("CurrentRevision", &current);
    }

    pub fn set(&mut self, name: &str, value: &str) {
        let k = key(name);
        match self.0.iter_mut().find(|(n, _)| *n == k) {
            Some(e) => e.1 = value.to_string(),
            None => self.0.push((k, value.to_string())),
        }
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        let k = key(name);
        self.0.iter().find(|(n, _)| *n == k).map(|(_, v)| v.as_str())
    }

    /// The numbers of the entries that numbered list `list` has a value for, lowest first.
    pub(super) fn entries(&self, list: &str) -> Vec<usize> {
        let mut out: Vec<usize> = self.0.iter().filter(|(_, v)| !v.trim().is_empty()).filter_map(|(k, _)| list_index(k, list)).collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// `text` with each `{Field}` replaced (by nothing when the field is unset).
    pub fn fill(&self, text: &str) -> String {
        let mut out = String::new();
        let mut rest = text;
        while let Some(open) = rest.find('{') {
            let Some(close) = rest[open..].find('}') else { break };
            out.push_str(&rest[..open]);
            out.push_str(self.get(&rest[open + 1..open + close]).unwrap_or(""));
            rest = &rest[open + close + 1..];
        }
        out.push_str(rest);
        out
    }
}
