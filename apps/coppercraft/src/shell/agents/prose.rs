//! An agent's reply as text: headings, lists, bold and code. Links are not followed and pictures
//! are not loaded: a reply can repeat text from a design or a datasheet.

use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontId, Ui};
use solidcraft_theme::Tokens;
use solidcraft_ui_kit::{assistant_prose, assistant_tool_detail, type_face};

#[derive(Debug, PartialEq)]
enum Block {
    Text(String),
    Heading(String),
    /// Depth, the mark (a bullet or `1.`) and the text.
    Item(usize, String, String),
    Code(String),
}

fn blocks(text: &str) -> Vec<Block> {
    let mut out = vec![];
    let mut lines = text.lines();
    let mut joins = false;
    while let Some(line) = lines.next() {
        let t = line.trim();
        let was = std::mem::replace(&mut joins, false);
        if t.starts_with("```") {
            let code: Vec<&str> = lines.by_ref().take_while(|l| !l.trim().starts_with("```")).collect();
            out.push(Block::Code(code.join("\n")));
        } else if t.is_empty() {
        } else if let Some(h) = Some(t.trim_start_matches('#')).filter(|h| h.len() < t.len() && h.starts_with(' ')) {
            out.push(Block::Heading(h.trim().into()));
        } else if let Some((mark, rest)) = item(t) {
            out.push(Block::Item((line.len() - line.trim_start().len()) / 2, mark, rest.into()));
            joins = true;
        } else {
            joins = true;
            match out.last_mut() {
                Some(Block::Text(p) | Block::Item(_, _, p)) if was => {
                    p.push(' ');
                    p.push_str(t);
                }
                _ => out.push(Block::Text(t.into())),
            }
        }
    }
    out
}

fn item(t: &str) -> Option<(String, &str)> {
    if let Some(rest) = ["- ", "* ", "+ "].iter().find_map(|b| t.strip_prefix(b)) {
        return Some(("\u{2022}".into(), rest.trim_start()));
    }
    let (n, rest) = t.split_once(". ")?;
    (!n.is_empty() && n.len() < 4 && n.chars().all(|c| c.is_ascii_digit())).then(|| (format!("{n}."), rest.trim_start()))
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Style {
    Plain,
    Bold,
    Code,
}

/// The runs of a paragraph. A mark without its other half is shown as it is.
fn runs(text: &str) -> Vec<(Style, &str)> {
    let mut out = vec![];
    let (mut rest, mut from) = (text, 0);
    while let Some(i) = rest[from..].find(['`', '*']).map(|i| i + from) {
        let (mark, style) = if rest[i..].starts_with('`') { ("`", Style::Code) } else { ("**", Style::Bold) };
        let inner = rest[i..].strip_prefix(mark).and_then(|r| r.find(mark).filter(|n| *n > 0).map(|n| &r[..n]));
        match inner {
            Some(inner) => {
                out.push((Style::Plain, &rest[..i]));
                out.push((style, inner));
                rest = &rest[i + inner.len() + 2 * mark.len()..];
                from = 0;
            }
            None => from = i + if rest[i..].starts_with("**") { 2 } else { 1 },
        }
    }
    out.push((Style::Plain, rest));
    out.retain(|r| !r.1.is_empty());
    out
}

fn job(text: &str, size: f32, heading: bool, t: &Tokens) -> LayoutJob {
    let mut job = LayoutJob::default();
    for (style, run) in runs(text) {
        let (font, background) = match style {
            Style::Code => (FontId::monospace(size - 1.0), t.control_fill),
            Style::Bold => (type_face::semibold(size), Color32::TRANSPARENT),
            Style::Plain if heading => (type_face::semibold(size), Color32::TRANSPARENT),
            Style::Plain => (FontId::proportional(size), Color32::TRANSPARENT),
        };
        job.append(run, 0.0, TextFormat { font_id: font, color: t.form_ink, background, ..Default::default() });
    }
    job
}

pub(super) fn show(ui: &mut Ui, text: &str) {
    let t = Tokens::get();
    let size = t.font_label;
    assistant_prose(ui, |ui| {
        ui.spacing_mut().item_spacing.y = t.space_6;
        for b in blocks(text) {
            match b {
                Block::Text(p) => {
                    ui.label(job(&p, size, false, &t));
                }
                Block::Heading(h) => {
                    ui.label(job(&h, size + 1.0, true, &t));
                }
                Block::Item(depth, mark, text) => {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = t.space_6;
                        ui.add_space(t.space_12 * depth.min(4) as f32);
                        ui.label(job(&mark, size, false, &t));
                        ui.add(egui::Label::new(job(&text, size, false, &t)).wrap());
                    });
                }
                Block::Code(code) => {
                    assistant_tool_detail(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.add(egui::Label::new(egui::RichText::new(code).font(FontId::monospace(size - 1.0)).color(t.form_ink)).wrap());
                    });
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_becomes_paragraphs_lists_and_code() {
        let b = blocks("One\ntwo\n\n## Fix\n- a\n  more\n  - b\n12. c\n```sh\nx\n\ny\n```\nend");
        let s = String::from;
        assert_eq!(b, [
            Block::Text(s("One two")),
            Block::Heading(s("Fix")),
            Block::Item(0, s("\u{2022}"), s("a more")),
            Block::Item(1, s("\u{2022}"), s("b")),
            Block::Item(0, s("12."), s("c")),
            Block::Code(s("x\n\ny")),
            Block::Text(s("end")),
        ]);
        // Half a code block, while it streams in.
        assert_eq!(blocks("```\nx"), [Block::Code(s("x"))]);
        assert_eq!(blocks("#5 is not a heading"), [Block::Text(s("#5 is not a heading"))]);
    }

    #[test]
    fn marks_without_their_other_half_stay() {
        use Style::*;
        assert_eq!(runs("a **b** `c*d` e"), [(Plain, "a "), (Bold, "b"), (Plain, " "), (Code, "c*d"), (Plain, " e")]);
        assert_eq!(runs("2 * 3 ** 4 ` \u{b5}m"), [(Plain, "2 * 3 ** 4 ` \u{b5}m")]);
        assert_eq!(runs("`"), [(Plain, "`")]);
    }
}
