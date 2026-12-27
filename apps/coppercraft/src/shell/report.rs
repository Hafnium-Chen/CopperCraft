//! Help > Report a Bug and Help > Request a Feature: a window with what is written on the left and
//! exactly what Copy puts on the clipboard on the right. Nothing is sent, and the fields stay
//! until the app closes.

use super::dialog::{self, Part, Popup, Size};
use super::Shell;
use egui::{Frame, Margin, RichText, Stroke, Ui, UiBuilder, vec2};
use solidcraft_theme::Tokens;
use std::time::{Duration, Instant};

/// How long the footer says "Copied" after Copy.
const COPIED: Duration = Duration::from_secs(2);
/// Space between the fields and the preview.
const GAP: f32 = 24.0;
/// A field of several lines is this many rows tall before the column scrolls.
const ROWS: usize = 8;

/// Which report the window is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Bug,
    Feature,
}

#[derive(Default)]
struct Fields {
    title: String,
    first: String,
    second: String,
}

#[derive(Default)]
pub struct State {
    open: Option<Kind>,
    bug: Fields,
    feature: Fields,
    copied: Option<Instant>,
}

impl Kind {
    fn window_title(self) -> &'static str {
        match self {
            Self::Bug => "Report a Bug",
            Self::Feature => "Request a Feature",
        }
    }

    fn labels(self) -> [&'static str; 3] {
        match self {
            Self::Bug => ["Title", "What happened", "What you expected"],
            Self::Feature => ["Title", "What you want", "Why"],
        }
    }

    fn leads(self) -> [&'static str; 2] {
        match self {
            Self::Bug => ["What happened: ", "What I expected: "],
            Self::Feature => ["What I want: ", "Why: "],
        }
    }
}

/// The system as people know it.
fn system() -> &'static str {
    match std::env::consts::OS {
        "macos" => "macOS",
        "windows" => "Windows",
        "linux" => "Linux",
        os => os,
    }
}

/// The report as plain text: the preview shows it and Copy puts it on the clipboard.
fn report_text(kind: Kind, fields: &Fields) -> String {
    let mut lines = Vec::new();
    let title = fields.title.trim();
    if !title.is_empty() {
        lines.push(title.to_string());
    }
    for (lead, body) in kind.leads().into_iter().zip([&fields.first, &fields.second]) {
        let body = body.trim();
        if !body.is_empty() {
            lines.push(format!("{lead}{body}"));
        }
    }
    lines.push(format!("CopperCraft {}, {}", crate::version_label(), system()));
    lines.join("\n")
}

impl Shell {
    /// Help > Report a Bug or Request a Feature: open the window for `kind`, keeping what was typed.
    pub(super) fn report_show(&mut self, kind: Kind) {
        self.report.open = Some(kind);
        self.report.copied = None;
    }

    /// Draw the report window while it is open.
    pub(super) fn report_window(&mut self, ctx: &egui::Context) {
        let State { open, bug, feature, copied } = &mut self.report;
        let Some(kind) = *open else { return };
        let fields = match kind {
            Kind::Bug => bug,
            Kind::Feature => feature,
        };
        let can_copy = !fields.title.trim().is_empty();
        let (mut copy, mut close) = (false, false);
        let shown = Popup { id: "report", title: kind.window_title(), subtitle: "", size: Size::Edge(1080, 700) }.show(ctx, |ui, part| match part {
            Part::Body => body(ui, kind, &mut *fields),
            Part::Buttons => {
                copy |= dialog::main_button(ui, "Copy", can_copy).clicked();
                close |= dialog::button(ui, "Cancel").clicked();
            }
            Part::Status => {
                let left = if copy {
                    Some(COPIED)
                } else {
                    (*copied).and_then(|at| {
                        let left = COPIED.saturating_sub(at.elapsed());
                        (!left.is_zero()).then_some(left)
                    })
                };
                match left {
                    Some(left) => {
                        ui.label("Copied");
                        ui.ctx().request_repaint_after(left);
                    }
                    None => *copied = None,
                }
            }
        });
        copy |= shown.enter && can_copy;
        if copy {
            ctx.copy_text(report_text(kind, fields));
            *copied = Some(Instant::now());
        }
        if close || shown.close {
            *open = None;
        }
    }
}

/// The two columns, each scrolling when the window is smaller than what it holds.
fn body(ui: &mut Ui, kind: Kind, fields: &mut Fields) {
    let outer = ui.available_rect_before_wrap();
    let area = outer.shrink2(vec2(24.0, 16.0));
    let left_w = ((area.width() - GAP) * 0.5).max(120.0);
    let right_x = area.left() + left_w + GAP;
    let right_w = (area.right() - right_x).max(80.0);
    let height = area.height().max(40.0);
    let mut left = ui.new_child(UiBuilder::new().max_rect(egui::Rect::from_min_size(area.min, vec2(left_w, height))).id_salt("report_fields"));
    let mut right = ui.new_child(UiBuilder::new().max_rect(egui::Rect::from_min_size(egui::pos2(right_x, area.top()), vec2(right_w, height))).id_salt("report_preview"));
    egui::ScrollArea::vertical().id_salt("report_fields_scroll").max_height(height).auto_shrink([false, false]).show(&mut left, |ui| fields_column(ui, kind, fields));
    egui::ScrollArea::vertical().id_salt("report_preview_scroll").max_height(height).auto_shrink([false, false]).show(&mut right, |ui| preview(ui, kind, fields, height));
    ui.advance_cursor_after_rect(outer);
}

fn fields_column(ui: &mut Ui, kind: Kind, fields: &mut Fields) {
    let labels = kind.labels();
    ui.spacing_mut().item_spacing.y = 8.0;
    ui.label(labels[0]);
    dialog::field(ui, &mut fields.title, ui.available_width());
    ui.add_space(4.0);
    ui.label(labels[1]);
    multiline(ui, &mut fields.first);
    ui.add_space(4.0);
    ui.label(labels[2]);
    multiline(ui, &mut fields.second);
}

fn multiline(ui: &mut Ui, text: &mut String) {
    let t = Tokens::get();
    let frame = Frame::NONE.fill(t.control_fill).corner_radius(6).inner_margin(Margin::symmetric(8, 5)).stroke(Stroke::new(1.0, t.control_border));
    ui.add(egui::TextEdit::multiline(text).desired_rows(ROWS).desired_width(f32::INFINITY).frame(frame));
}

/// `height` is that of the column, which the box fills.
fn preview(ui: &mut Ui, kind: Kind, fields: &Fields, height: f32) {
    let t = Tokens::get();
    let bottom = ui.cursor().top() + height;
    ui.spacing_mut().item_spacing.y = 8.0;
    ui.label("Exactly what will be copied");
    Frame::NONE.fill(t.control_fill).stroke(Stroke::new(1.0, t.control_border)).corner_radius(6).inner_margin(Margin::symmetric(12, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        // Less the margin and the line round it.
        ui.set_min_height((bottom - ui.cursor().top() - 12.0).max(0.0));
        ui.spacing_mut().item_spacing.y = 6.0;
        let has_title = !fields.title.trim().is_empty();
        for (i, line) in report_text(kind, fields).lines().enumerate() {
            let text = if i == 0 && has_title { RichText::new(line).strong() } else { RichText::new(line) };
            ui.add(egui::Label::new(text).wrap());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_bug_report_has_every_answer_and_the_app_line() {
        let f = Fields { title: "Crash on route".into(), first: "It closed after a via.".into(), second: "A via on the board.".into() };
        let want = format!("Crash on route\nWhat happened: It closed after a via.\nWhat I expected: A via on the board.\nCopperCraft {}, {}", crate::version_label(), system());
        assert_eq!(report_text(Kind::Bug, &f), want);
    }

    #[test]
    fn a_report_with_only_a_title_leaves_the_empty_lines_out() {
        let f = Fields { title: "Crash".into(), ..Default::default() };
        assert_eq!(report_text(Kind::Bug, &f), format!("Crash\nCopperCraft {}, {}", crate::version_label(), system()));
    }

    #[test]
    fn a_feature_request_says_what_is_wanted_and_why() {
        let f = Fields { title: "Dark board".into(), first: "A dark canvas.".into(), second: "Less glare.".into() };
        let want = format!("Dark board\nWhat I want: A dark canvas.\nWhy: Less glare.\nCopperCraft {}, {}", crate::version_label(), system());
        assert_eq!(report_text(Kind::Feature, &f), want);
    }

    #[test]
    fn both_commands_open_the_window() {
        let mut s = Shell::new(&egui::Context::default(), None);
        s.dispatch("help.report_bug");
        assert_eq!(s.report.open, Some(Kind::Bug));
        s.dispatch("help.request_feature");
        assert_eq!(s.report.open, Some(Kind::Feature));
    }
}
