//! Tables in the PDF documents: columns as wide as their text, cells wrapped so none is cut, and
//! as many pages as the rows take.

use crate::pdfs::{INK, Info, RULE, frame};
use coppercraft_render::pdf::{Page, text_width};

const PAD: f32 = 3.0;

/// `s` cut to fit `w` points, with an ellipsis when cut.
pub(crate) fn fit(s: &str, size: f32, w: f32, bold: bool) -> String {
    if text_width(s, size, bold) <= w {
        return s.to_string();
    }
    let mut out = s.to_string();
    while !out.is_empty() && text_width(&format!("{out}..."), size, bold) > w {
        out.pop();
    }
    format!("{out}...")
}

/// `s` broken into lines no wider than `w`: at spaces (a designator list breaks after commas),
/// and inside a word that is `wide` by itself.
pub fn wrap(s: &str, wide: impl Fn(&str) -> bool) -> Vec<String> {
    let mut lines: Vec<String> = vec![];
    let mut cur = String::new();
    for word in s.split(' ') {
        let next = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
        if !wide(&next) {
            cur = next;
            continue;
        }
        if !cur.is_empty() {
            lines.push(std::mem::take(&mut cur));
        }
        if !wide(word) {
            cur = word.to_string();
            continue;
        }
        for c in word.chars() {
            cur.push(c);
            if wide(&cur) && cur.chars().count() > 1 {
                cur.pop();
                lines.push(std::mem::replace(&mut cur, c.to_string()));
            }
        }
    }
    lines.push(cur);
    lines
}

/// The column widths of a table that has `max_w` for columns `widths` wide, which is less than they
/// take: each gives up what it can do without by wrapping, down to its longest word (`least`).
pub fn share(widths: &[f32], least: &[f32], max_w: f32) -> Vec<f32> {
    let least: Vec<f32> = least.iter().zip(widths).map(|(l, w)| l.min(*w)).collect();
    let (floor, room) = (least.iter().sum::<f32>(), widths.iter().sum::<f32>());
    if floor >= max_w {
        return least.iter().map(|l| l * max_w / floor).collect();
    }
    least.iter().zip(widths).map(|(l, w)| l + (w - l) * (max_w - floor) / (room - floor)).collect()
}

/// Where a table goes on from: a row, and how many of its lines are drawn already.
pub(crate) type At = (usize, usize);

/// A table with a bold header row.
pub(crate) struct Table<'a> {
    header: &'a [String],
    rows: &'a [Vec<String>],
    /// The columns whose text ends at their right edge.
    right: &'a [bool],
    size: f32,
    widths: Vec<f32>,
}

impl<'a> Table<'a> {
    /// The table at most `max_w` wide: each column fits its text, and when that is too much, gives
    /// up width it can wrap in before any word is broken.
    pub(crate) fn new(header: &'a [String], rows: &'a [Vec<String>], right: &'a [bool], size: f32, max_w: f32) -> Table<'a> {
        let widest = |of: &dyn Fn(&str) -> f32| -> Vec<f32> {
            header.iter().enumerate().map(|(i, h)| {
                rows.iter().filter_map(|r| r.get(i)).map(|c| of(c)).fold(text_width(h, size, true), f32::max) + 2.0 * PAD
            }).collect()
        };
        let mut widths: Vec<f32> = widest(&|c| text_width(c, size, false)).into_iter().map(|w| w.min(max_w * 0.5)).collect();
        if widths.iter().sum::<f32>() > max_w {
            widths = share(&widths, &widest(&|c| c.split(' ').map(|w| text_width(w, size, false)).fold(0.0, f32::max)), max_w);
        }
        Table { header, rows, right, size, widths }
    }

    /// Draw the rows from `from` on, down from `at` and never below `bottom`; returns where to go on,
    /// which is past the last row when all of it is drawn. A row taller than the page is split.
    pub(crate) fn draw(&self, p: &mut Page, (x, top): (f32, f32), bottom: f32, from: At) -> At {
        let (size, line) = (self.size, self.size * 1.3);
        let total: f32 = self.widths.iter().sum();
        let mut y = top;
        p.rect((x, y - line - 2.0), (total, line + 2.0), Some(0xE8E8E8), None);
        let mut cx = x;
        for (h, w) in self.header.iter().zip(&self.widths) {
            p.text((cx + PAD, y - line + 1.5), size, &fit(h, size, w - 2.0 * PAD, true), INK, true, 0.0);
            cx += w;
        }
        y -= line + 2.0;
        p.line((x, y), (x + total, y), 0.6, INK);
        let start = y;
        let (first, mut skip) = from;
        for (n, r) in self.rows.iter().enumerate().skip(first) {
            // A hair more than the column was measured for, so rounding never breaks a word.
            let cells: Vec<Vec<String>> = r.iter().zip(&self.widths).map(|(c, w)| wrap(c, |s| text_width(s, size, false) > w - 2.0 * PAD + 0.01)).collect();
            let left = cells.iter().map(Vec::len).max().unwrap_or(1) - skip;
            let fits = ((y - bottom - 2.0) / line).floor().max(0.0) as usize;
            let mut take = left;
            if left > fits {
                if y < start && left as f32 * line + 2.0 <= start - bottom {
                    return (n, skip);
                }
                take = fits.max(usize::from(y == start));
                if take == 0 {
                    return (n, skip);
                }
            }
            let mut cx = x;
            for (i, (c, w)) in cells.iter().zip(&self.widths).enumerate() {
                let right = self.right.get(i).copied().unwrap_or(false);
                for (k, l) in c.iter().skip(skip).take(take).enumerate() {
                    let ty = y - line * (k + 1) as f32 + 1.5;
                    p.text((if right { cx + w - PAD } else { cx + PAD }, ty), size, l, INK, false, if right { 1.0 } else { 0.0 });
                }
                cx += w;
            }
            y -= line * take as f32 + 2.0;
            p.line((x, y), (x + total, y), 0.3, RULE);
            if take < left {
                return (n, skip + take);
            }
            skip = 0;
        }
        (self.rows.len(), 0)
    }
}

/// Pages of a table under `heading`, continued on as many pages as it takes. The title block says
/// `document` and `sheet`.
pub(crate) fn table_pages(info: &Info, document: &str, sheet: &str, heading: &str, header: &[String], rows: &[Vec<String>]) -> Vec<(Page, String)> {
    let right: Vec<bool> = header.iter().map(|h| ["Quantity", "Qty", "Item #"].iter().any(|n| h.eq_ignore_ascii_case(n))).collect();
    let mut out = vec![];
    let mut table: Option<Table> = None;
    let mut at = (0, 0);
    loop {
        let (mut p, (x, y, w, h)) = frame(info, document, sheet, 0, 0);
        let title = if out.is_empty() { heading.to_string() } else { format!("{heading} (continued)") };
        p.text((x, y + h - 12.0), 12.0, &title, INK, true, 0.0);
        at = table.get_or_insert_with(|| Table::new(header, rows, &right, 8.0, w)).draw(&mut p, (x, y + h - 24.0), y, at);
        out.push((p, sheet.to_string()));
        if at.0 >= rows.len() {
            return out;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(rows: &[Vec<String>]) -> (usize, String) {
        let info = Info { project: "P", revision: "A".into(), date: "2026-12-24" };
        let header: Vec<String> = ["Designator", "MPN", "Description", "Quantity"].map(String::from).to_vec();
        let pages = table_pages(&info, "Bill of Materials", "", "Bill of Materials", &header, rows);
        let n = pages.len();
        (n, coppercraft_render::pdf::text(&crate::pdfs::numbered(&info, "Bill of Materials", pages).to_bytes()))
    }

    fn row(d: &str, mpn: &str) -> Vec<String> {
        vec![d.into(), mpn.into(), "A part".into(), "1".into()]
    }

    #[test]
    fn long_text_wraps_and_a_heading_is_cut_to_fit() {
        let wide = |w: f32| move |s: &str| text_width(s, 8.0, false) > w;
        assert_eq!(wrap("R1, R2, R3, R4", wide(30.0)).len(), 2);
        assert_eq!(wrap("GRM155R71C104KA88D", wide(40.0)).concat(), "GRM155R71C104KA88D", "no letter of a part number is lost");
        assert!(fit("a very long footprint name indeed", 8.0, 40.0, false).ends_with("..."));
    }

    #[test]
    fn a_line_taller_than_a_page_goes_on_and_so_do_the_rows_after_it() {
        let many: Vec<String> = (1..=1500).map(|i| format!("C{i}")).collect();
        let (pages, text) = text(&[row("R1", "FIRST"), row(&many.join(", "), "TALL"), row("U1", "LAST")]);
        assert!(pages > 1, "{pages}");
        for want in ["(FIRST)", "C1,", "C750,", "C1500)", "(LAST)"] {
            assert!(text.contains(want), "{want} is not in the PDF of {pages} pages");
        }
    }

    #[test]
    fn a_part_number_is_whole_when_the_columns_are_narrow() {
        let number = "ABCDEFGHIJKLMNOP-1234567890";
        let long = "words ".repeat(120);
        let (_, text) = text(&[vec!["R1, R2".into(), number.into(), long, "2".into()]]);
        assert!(text.contains(&format!("({number})")), "{number} is not whole");
    }
}
