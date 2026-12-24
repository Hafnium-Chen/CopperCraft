//! A bill of materials as the app shows it: the rows `reports.bill_of_materials` gives, what is wrong
//! with each, and the table that the BOM tab and the preview of an export draw them in.

use coppercraft_outjob::{share, wrap};
use egui::{Color32, Rect, Sense, Stroke, Ui, pos2, vec2};
use serde_json::Value;
use solidcraft_theme::Tokens;
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    Ok,
    Warning,
    Error,
    NotFitted,
}

impl Status {
    pub fn color(self) -> Color32 {
        let t = Tokens::get();
        match self {
            Status::Ok => t.form_success,
            Status::Warning => t.warning,
            Status::Error => t.error,
            Status::NotFitted => t.text_dim,
        }
    }
}

pub struct Line {
    /// Its number in the whole bill, whatever is shown of it.
    pub number: u64,
    pub parts: Vec<String>,
    pub status: Status,
    /// The kinds of its problems.
    pub problems: Vec<String>,
    /// The columns the variant changes, by place.
    pub changed: Vec<usize>,
    pub cells: Vec<String>,
}

pub struct Problem {
    pub kind: String,
    pub error: bool,
    pub title: String,
    pub parts: Vec<String>,
    pub details: Vec<String>,
}

pub struct Bill {
    pub columns: Vec<String>,
    pub lines: Vec<Line>,
    pub problems: Vec<Problem>,
    pub available: Vec<String>,
}

fn words(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().map(|v| v.as_str().unwrap_or_default().replace('\n', " ")).collect()
}

/// "1 line", "3 lines".
pub fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

impl Bill {
    pub fn read(v: &Value) -> Bill {
        let columns = words(&v["columns"]);
        let lines = v["lines"].as_array().into_iter().flatten().zip(v["rows"].as_array().into_iter().flatten()).map(|(l, r)| Line {
            number: l["number"].as_u64().unwrap_or(0),
            parts: words(&l["parts"]),
            status: match l["status"].as_str() {
                Some("error") => Status::Error,
                Some("warning") => Status::Warning,
                Some("not_fitted") => Status::NotFitted,
                _ => Status::Ok,
            },
            problems: words(&l["problems"]),
            changed: words(&l["changed"]).iter().filter_map(|c| columns.iter().position(|x| x == c)).collect(),
            cells: words(r),
        }).collect();
        let problems = v["problems"].as_array().into_iter().flatten().map(|p| Problem {
            kind: p["kind"].as_str().unwrap_or_default().into(),
            error: p["severity"] == "error",
            title: p["title"].as_str().unwrap_or_default().into(),
            parts: words(&p["parts"]),
            details: words(&p["details"]),
        }).collect();
        Bill { columns, lines, problems, available: words(&v["available"]) }
    }

    /// How many lines fail the check `kind`; the parts themselves when they are on no line.
    pub fn failing(&self, kind: &str) -> usize {
        match self.lines.iter().filter(|l| l.problems.iter().any(|p| p == kind)).count() {
            0 => self.problems.iter().filter(|p| p.kind == kind && kind == "not_on_board").map(|p| p.parts.len()).sum(),
            n => n,
        }
    }

    /// The lines with an error, and those with a warning (with the parts that are on no line).
    pub fn wrong(&self) -> (usize, usize) {
        let of = |s| self.lines.iter().filter(|l| l.status == s).count();
        (of(Status::Error), of(Status::Warning) + self.failing("not_on_board"))
    }

    /// How many parts the bill buys, and how many it leaves off.
    pub fn parts(&self) -> (usize, usize) {
        let of = |off| self.lines.iter().filter(|l| (l.status == Status::NotFitted) == off).map(|l| l.parts.len()).sum();
        (of(false), of(true))
    }

    fn shown(&self, f: &Filter) -> Vec<usize> {
        let find = f.search.trim().to_lowercase();
        let has = |l: &Line| find.is_empty() || l.cells.iter().any(|c| c.to_lowercase().contains(&find));
        let fails = |l: &Line| f.check.as_ref().is_none_or(|k| l.problems.contains(k));
        (0..self.lines.len()).filter(|&i| {
            let l = &self.lines[i];
            (f.not_fitted || l.status != Status::NotFitted) && fails(l) && has(l)
        }).collect()
    }
}

/// Which lines the table shows.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Filter {
    pub not_fitted: bool,
    pub search: String,
    /// Only the lines that fail this check.
    pub check: Option<String>,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Col {
    Number,
    Status,
    /// A column of the bill, by place, under this heading.
    Cell(usize, String),
}

impl Col {
    fn title(&self) -> &str {
        match self {
            Col::Number => "#",
            Col::Status => "Status",
            Col::Cell(_, t) => t,
        }
    }

    fn text(&self, l: &Line) -> String {
        match self {
            Col::Number => l.number.to_string(),
            Col::Status if l.status == Status::NotFitted => "Not Fitted".into(),
            Col::Status => String::new(),
            Col::Cell(i, _) => match l.cells.get(*i).map(String::as_str) {
                Some("") if self.missing(l) => "None".into(),
                c => c.unwrap_or_default().into(),
            },
        }
    }

    /// Whether the buyer misses what this column does not say.
    fn missing(&self, l: &Line) -> bool {
        let kind = match self.title() {
            "MPN" => "no_part_number",
            "Supplier PN" => "no_supplier_number",
            _ => return false,
        };
        l.problems.iter().any(|p| p == kind)
    }
}

const PAD: egui::Vec2 = vec2(8.0, 6.0);

/// A table of a bill: only the rows in view are drawn, and the layout is kept until the bill, what is
/// shown of it or the width changes.
#[derive(Default)]
pub struct Table {
    bill: Option<Rc<Bill>>,
    key: Option<(Filter, [u32; 2], Vec<Col>)>,
    /// The lines shown, and the top of each with the end of the last.
    pub shown: Vec<usize>,
    tops: Vec<f32>,
    /// The height of the heading, as high as its tallest title.
    head: f32,
    widths: Vec<f32>,
    glyphs: HashMap<char, f32>,
}

impl Table {
    fn width(&self, s: &str) -> f32 {
        s.chars().filter_map(|c| self.glyphs.get(&c)).sum()
    }

    /// `text` as it stands in a column `w` wide.
    fn lines(&self, text: &str, w: f32) -> Vec<String> {
        let room = w - 2.0 * PAD.x;
        if self.width(text) <= room { vec![text.to_string()] } else { wrap(text, |s| self.width(s) > room) }
    }

    fn lay_out(&mut self, ui: &Ui, bill: &Rc<Bill>, filter: &Filter, cols: &[Col], font: &egui::FontId, line: f32) {
        let avail = (ui.available_width() - 12.0).max(200.0);
        let key = (filter.clone(), [avail.to_bits(), font.size.to_bits()], cols.to_vec());
        if self.key.as_ref() == Some(&key) && self.bill.as_ref().is_some_and(|b| Rc::ptr_eq(b, bill)) {
            return;
        }
        // Columns keep their width while the table is searched or filtered.
        let texts: Vec<Vec<String>> = cols.iter().map(|c| std::iter::once(c.title().to_string()).chain(bill.lines.iter().map(|l| c.text(l))).collect()).collect();
        self.glyphs.clear();
        ui.fonts_mut(|f| {
            for c in texts.iter().flatten().flat_map(|s| s.chars()) {
                self.glyphs.entry(c).or_insert_with(|| f.glyph_width(font, c));
            }
        });
        let widest = |of: &dyn Fn(&str) -> f32| texts.iter().map(|c| c.iter().map(|s| of(s)).fold(0.0, f32::max) + 2.0 * PAD.x + 1.0).collect::<Vec<f32>>();
        let mut widths: Vec<f32> = widest(&|s| self.width(s)).into_iter().map(|w| w.min(avail * 0.5)).collect();
        let spare = avail - widths.iter().sum::<f32>();
        if spare < 0.0 {
            let least = widest(&|s| s.split(' ').map(|w| self.width(w)).fold(0.0, f32::max));
            // Narrower than its words, the table scrolls sideways instead of breaking them.
            let floor: f32 = least.iter().zip(&widths).map(|(l, w)| l.min(*w)).sum();
            widths = share(&widths, &least, avail.max(floor + 1.0));
        } else {
            let wide = |c: &Col| matches!(c, Col::Cell(..));
            let total: f32 = cols.iter().zip(&widths).filter(|c| wide(c.0)).map(|c| c.1).sum();
            for (_, w) in cols.iter().zip(&mut widths).filter(|c| wide(c.0)) {
                *w += spare * *w / total;
            }
        }
        self.shown = bill.shown(filter);
        // The first text of every column is its title.
        let height = |i: usize| texts.iter().zip(&widths).map(|(c, w)| self.lines(&c[i], *w).len()).max().unwrap_or(1) as f32 * line + 2.0 * PAD.y;
        let head = height(0);
        let mut tops = vec![0.0];
        for &i in &self.shown {
            tops.push(tops[tops.len() - 1] + height(i + 1));
        }
        (self.head, self.tops) = (head, tops);
        self.widths = widths;
        (self.bill, self.key) = (Some(bill.clone()), Some(key));
    }

    /// Draw the table in what is left of `ui`; returns the line that was clicked.
    pub fn show(&mut self, ui: &mut Ui, bill: &Rc<Bill>, filter: &Filter, cols: &[Col], selected: Option<usize>) -> Option<usize> {
        let t = Tokens::get();
        let font = egui::TextStyle::Body.resolve(ui.style());
        let line = ui.fonts_mut(|f| f.row_height(&font)).ceil();
        self.lay_out(ui, bill, filter, cols, &font, line);
        let head = self.head;
        let total = vec2(self.widths.iter().sum(), head + self.tops[self.shown.len()]);
        let mut clicked = None;
        egui::ScrollArea::both().auto_shrink([false, false]).show_viewport(ui, |ui, view| {
            let (all, _) = ui.allocate_exact_size(total, Sense::hover());
            let top = all.top() + view.top();
            let first = self.tops.partition_point(|y| *y <= view.top()).saturating_sub(1);
            let rows = self.shown.iter().enumerate().skip(first).take_while(|(k, _)| self.tops[*k] < view.bottom());
            for (k, &i) in rows {
                let l = &bill.lines[i];
                let r = Rect::from_min_max(pos2(all.left(), all.top() + head + self.tops[k]), pos2(all.right(), all.top() + head + self.tops[k + 1]));
                let mut resp = ui.interact(r, ui.scope_id().with(("bom-line", i)), Sense::click());
                let on_head = |p: egui::Pos2| p.y < top + head;
                if resp.clicked() && !resp.interact_pointer_pos().is_some_and(on_head) {
                    clicked = Some(i);
                }
                if selected == Some(i) {
                    ui.painter().rect_filled(r, 0.0, t.selected_bg);
                }
                let mut x = r.left();
                for (c, w) in cols.iter().zip(&self.widths) {
                    let cell = Rect::from_min_size(pos2(x, r.top()), vec2(*w, r.height()));
                    if *c == Col::Status && l.status != Status::NotFitted {
                        square(ui, pos2(x + PAD.x + 7.0, r.top() + PAD.y + line / 2.0), l.status.color());
                        if !l.problems.is_empty() && resp.hover_pos().is_some_and(|p| cell.contains(p) && !on_head(p)) {
                            let said: Vec<&str> = l.problems.iter().map(|k| title(k)).collect();
                            resp = resp.on_hover_text(said.join("\n"));
                        }
                    }
                    let color = if l.status == Status::NotFitted { t.text_dim } else if c.missing(l) { t.warning } else { t.text };
                    let bold = matches!(c, Col::Cell(n, _) if l.changed.contains(n));
                    self.cell(ui, cell, &c.text(l), c, color, bold, &font);
                    x += w;
                }
                ui.painter().hline(r.x_range(), r.bottom(), Stroke::new(1.0, t.file_border));
            }
            // The heading stays in view, over the rows.
            let bar = Rect::from_min_size(pos2(all.left(), top), vec2(total.x.max(view.right()), head));
            ui.painter().rect_filled(bar, 0.0, t.panel_header);
            ui.painter().hline(bar.x_range(), bar.bottom(), Stroke::new(1.0, t.file_border));
            let mut x = all.left();
            for (c, w) in cols.iter().zip(&self.widths) {
                self.cell(ui, Rect::from_min_size(pos2(x, top), vec2(*w, head)), c.title(), c, t.text_dim, false, &font);
                x += w;
            }
        });
        clicked
    }

    fn cell(&self, ui: &Ui, r: Rect, text: &str, col: &Col, color: Color32, bold: bool, font: &egui::FontId) {
        if text.is_empty() {
            return;
        }
        let right = matches!(col.title(), "Quantity" | "Qty");
        let galley = ui.painter().layout_no_wrap(self.lines(text, r.width()).join("\n"), font.clone(), color);
        let x = if right { r.right() - PAD.x - galley.size().x } else { r.left() + PAD.x };
        // The app has no bold font: drawn twice, a hair apart.
        for dx in if bold { &[0.0, 0.6][..] } else { &[0.0][..] } {
            ui.painter().galley(pos2(x + dx, r.top() + PAD.y), galley.clone(), color);
        }
    }
}

/// The coloured square that marks a line or a check.
pub fn square(ui: &Ui, centre: egui::Pos2, color: Color32) {
    ui.painter().rect_filled(Rect::from_center_size(centre, vec2(12.0, 12.0)), 3.0, color);
}

/// The check that finds problems of `kind`, by its name in the list.
pub fn title(kind: &str) -> &str {
    CHECKS.iter().find(|c| c.0 == kind).map_or(kind, |c| c.1)
}

/// The checks of a bill, by problem kind. The first six are always listed, the others when they fail.
pub const CHECKS: [(&str, &str); 9] = [
    ("value_part_number", "Value does not match the part number"),
    ("board_differs", "Board does not match the schematic"),
    ("no_supplier_number", "No supplier part number"),
    ("no_part_number", "No part number"),
    ("several_part_numbers", "One line, two part numbers"),
    ("not_on_board", "Part is not on the board"),
    ("alternate_footprint", "Alternate has another footprint"),
    ("not_in_schematic", "Part is not in the schematic"),
    ("only_on_board", "Field is only on the board"),
];
