//! The Messages panel as Altium shows it: a table of structured messages (class, document,
//! source, text, time, number) that can be filtered, sorted, copied and cross probed.

use super::Shell;
use coppercraft_model::geom::Point;
use egui::{Align2, Color32, FontId, Rect, Sense, Stroke, pos2, vec2};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sev {
    Error,
    Warning,
    Info,
}

/// Where a message came from. DRC and ERC rows have their own filter chips.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    General,
    Drc,
    Erc,
    Output,
    /// A warning from an import or export: something did not come across as it was.
    Transfer,
}

/// The panel a message belongs to. Messages holds what is wrong with the design (ERC and DRC
/// violations, as Altium's does, and what an import or export could not carry across); everything else the app says, from command results and
/// placements to exports, file and agent activity, goes to the Log panel. This is the one place
/// that decides.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dest {
    Messages,
    Log,
}

pub fn route(kind: Kind) -> Dest {
    match kind {
        Kind::Drc | Kind::Erc | Kind::Transfer => Dest::Messages,
        Kind::General | Kind::Output => Dest::Log,
    }
}

/// Whether a No ERC marker that names no kind silences a violation of `kind`.
pub(super) fn generic_waives(kind: &str) -> bool {
    matches!(kind, "unconnected_pin" | "single_pin_net")
}

#[derive(Clone, Debug)]
pub struct Msg {
    pub no: u32,
    pub sev: Sev,
    pub kind: Kind,
    /// The rule class of a DRC or ERC row, such as "Clearance Constraint".
    pub rule: String,
    pub doc: String,
    pub source: String,
    pub text: String,
    /// The fix hint or longer explanation, shown in the tooltip and the detail strip.
    pub detail: String,
    /// Seconds since the epoch.
    pub secs: u64,
    /// Board index and place to cross probe to.
    pub at: Option<(usize, Point)>,
    /// Sheet index and place to cross probe to on the schematic (ERC rows).
    pub sch: Option<(coppercraft_model::Id, Point)>,
    /// The ERC kind a No ERC marker at `sch` would waive and what the marker would sit on,
    /// when the row is at a pin or an edge.
    pub waive: Option<(String, String)>,
    /// An ERC row a No ERC marker waives: hidden unless the Suppressed chip is on, drawn grey.
    pub suppressed: bool,
}

impl Msg {
    pub fn dest(&self) -> Dest {
        route(self.kind)
    }

    /// The Class column: the rule class in brackets for checks, else Error, Warning or Info.
    pub fn class(&self) -> String {
        if !self.rule.is_empty() && matches!(self.kind, Kind::Drc | Kind::Erc) {
            return format!("[{}]", self.rule);
        }
        match self.sev {
            Sev::Error => "Error",
            Sev::Warning => "Warning",
            Sev::Info => "Info",
        }
        .into()
    }
}

#[derive(Default)]
pub struct Msgs {
    pub items: Vec<Msg>,
    next: u32,
    /// The command running now and the active document, filled in for plain pushes.
    pub source: String,
    pub doc: String,
}

/// An error or a warning by its wording; everything else is information.
pub fn classify(text: &str) -> Sev {
    let t = text.to_lowercase();
    if t.starts_with("error") || t.contains("could not") || t.contains("cannot") || t.contains("failed") || t.contains("no such") {
        Sev::Error
    } else if t.contains("warning") {
        Sev::Warning
    } else {
        Sev::Info
    }
}

impl Msgs {
    /// A plain message (the old `Vec<String>` API): classified by its wording, and attached to
    /// the running command and active document. A line that starts with spaces continues the
    /// one before it.
    pub fn push(&mut self, text: String) {
        let cont = text.starts_with(' ');
        let text = text.trim().to_string();
        let sev = classify(&text);
        let (kind, source, doc) = match self.items.last().filter(|_| cont) {
            Some(p) => (p.kind, p.source.clone(), p.doc.clone()),
            None => (Kind::General, self.source.clone(), self.doc.clone()),
        };
        self.add(Msg { no: 0, sev, kind, rule: String::new(), doc, source, text, detail: String::new(), secs: 0, at: None, sch: None, waive: None, suppressed: false });
    }

    pub fn extend(&mut self, lines: impl IntoIterator<Item = String>) {
        for l in lines {
            self.push(l);
        }
    }

    /// A message with everything stated: class, rule, place.
    pub fn add(&mut self, mut m: Msg) {
        self.next += 1;
        m.no = self.next;
        m.secs = now();
        if m.doc.is_empty() {
            m.doc = self.doc.clone();
        }
        if m.source.is_empty() {
            m.source = self.source.clone();
        }
        self.items.push(m);
    }

    /// A message of `sev` and `kind` from the running command.
    pub fn note(&mut self, sev: Sev, kind: Kind, rule: &str, text: String) -> &mut Msg {
        let text = if rule.is_empty() { text } else { drop_rule_prefix(text) };
        self.add(Msg { no: 0, sev, kind, rule: rule.into(), doc: String::new(), source: String::new(), text, detail: String::new(), secs: 0, at: None, sch: None, waive: None, suppressed: false });
        self.items.last_mut().unwrap()
    }

    /// Clear one panel's messages and leave the other's.
    pub fn clear(&mut self, dest: Dest) {
        self.items.retain(|m| m.dest() != dest);
    }

    /// Set the document of every message from index `from` on (a check names its own document).
    pub fn set_doc_from(&mut self, from: usize, doc: &str) {
        for m in self.items.iter_mut().skip(from) {
            m.doc = doc.to_string();
        }
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// How many messages are design messages (the Messages panel's rows).
    pub fn design_len(&self) -> usize {
        self.items.iter().filter(|m| m.dest() == Dest::Messages).count()
    }

    /// The text of the newest message.
    pub fn last(&self) -> Option<&String> {
        self.items.last().map(|m| &m.text)
    }

    /// Drop the messages of one filter chip (see `CHIPS`); false when `chip` is not one.
    pub fn clear_chip(&mut self, chip: usize) {
        self.items.retain(|m| m.dest() != Dest::Messages || !in_chip(m, chip));
    }
}

pub(super) fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Seconds east of UTC, from `date +%z` once (no timezone crate, no unsafe).
pub fn utc_offset() -> i64 {
    static OFF: std::sync::OnceLock<i64> = std::sync::OnceLock::new();
    *OFF.get_or_init(|| {
        let out = std::process::Command::new("date").arg("+%z").output().ok().and_then(|o| String::from_utf8(o.stdout).ok()).unwrap_or_default();
        let s = out.trim();
        let (sign, d) = match s.split_at_checked(1) {
            Some(("-", d)) => (-1, d),
            Some(("+", d)) => (1, d),
            _ => return 0,
        };
        match (d.get(..2).and_then(|h| h.parse::<i64>().ok()), d.get(2..4).and_then(|m| m.parse::<i64>().ok())) {
            (Some(h), Some(m)) => sign * (h * 3600 + m * 60),
            _ => 0,
        }
    })
}

/// "14:05:09" for a time of day `secs` (since the epoch) at `offset` seconds east of UTC.
pub fn clock(secs: u64, offset: i64) -> String {
    let t = (secs as i64 + offset).rem_euclid(86_400);
    format!("{:02}:{:02}:{:02}", t / 3600, t % 3600 / 60, t % 60)
}

fn date(secs: u64, offset: i64) -> String {
    coppercraft_outjob::date_from_epoch_days((secs as i64 + offset).div_euclid(86_400))
}

/// When a check ran: "Checked today at 7:53".
pub(super) fn checked_at(secs: u64) -> String {
    let off = utc_offset();
    let time = clock(secs, off);
    let day = date(secs, off);
    let day = if day == date(now(), off) { "today".to_string() } else { day };
    format!("Checked {day} at {}", time[..5].strip_prefix('0').unwrap_or(&time[..5]))
}

/// The filter chips, in order.
pub const CHIPS: [&str; 5] = ["Errors", "Warnings", "Info", "DRC", "ERC"];

fn in_chip(m: &Msg, chip: usize) -> bool {
    match chip {
        0 => m.sev == Sev::Error,
        1 => m.sev == Sev::Warning,
        2 => m.sev == Sev::Info,
        // Only the violations count; the summary rows that say what ran are Info.
        3 => m.kind == Kind::Drc && m.sev != Sev::Info,
        4 => m.kind == Kind::Erc && m.sev != Sev::Info,
        _ => false,
    }
}

/// The columns, in order.
const COLS: [&str; 7] = ["Class", "Document", "Source", "Message", "Time", "Date", "No."];
const DATE_WIDTH: f32 = 84.0;

/// What the user has set on the table: chips, text filter, sort, widths, selection.
pub struct View {
    pub on: [bool; 5],
    pub filter: String,
    /// Column and ascending.
    pub sort: (usize, bool),
    pub widths: [f32; COLS.len()],
    pub sel: Option<u32>,
    /// The row to scroll to when the panel is next drawn: a failure must not land out of sight.
    pub reveal: Option<u32>,
    /// Show the ERC rows that No ERC markers waive, greyed.
    pub show_suppressed: bool,
}

impl Default for View {
    fn default() -> Self {
        View { on: [true; 5], filter: String::new(), sort: (6, true), widths: [26.0, 72.0, 84.0, 0.0, 62.0, DATE_WIDTH, 36.0], sel: None, reveal: None, show_suppressed: false }
    }
}

impl View {
    /// The chips with their counts, and one for the rows No ERC markers waive when there are any.
    fn chips(&mut self, ui: &mut egui::Ui, narrow: bool, counts: &[usize], waived: usize) {
        const SHORT: [&str; 5] = ["Err", "Warn", "Info", "DRC", "ERC"];
        for (i, name) in CHIPS.iter().enumerate() {
            let label = format!("{} {}", if narrow { SHORT[i] } else { *name }, counts[i]);
            let r = ui.selectable_label(self.on[i], egui::RichText::new(label).size(11.0));
            if r.on_hover_text(*name).clicked() {
                self.on[i] = !self.on[i];
            }
        }
        let label = format!("{} {waived}", if narrow { "Sup" } else { "Suppressed" });
        if waived > 0 && ui.selectable_label(self.show_suppressed, egui::RichText::new(label).size(11.0)).on_hover_text("Show the ERC violations that No ERC markers waive, greyed").clicked() {
            self.show_suppressed = !self.show_suppressed;
        }
    }

    /// Whether `m` shows: its severity chip is on, and so is its DRC/ERC/Output chip, and it
    /// contains the filter text in any column.
    pub fn shows(&self, m: &Msg) -> bool {
        let sev = self.on[match m.sev { Sev::Error => 0, Sev::Warning => 1, Sev::Info => 2 }];
        let kind = match m.kind {
            Kind::General => true,
            Kind::Drc => self.on[3],
            Kind::Erc => self.on[4],
            Kind::Output | Kind::Transfer => true,
        };
        let f = self.filter.trim().to_lowercase();
        m.dest() == Dest::Messages && sev && kind && (!m.suppressed || self.show_suppressed) && (f.is_empty() || [m.class(), m.doc.clone(), m.source.clone(), m.text.clone(), m.detail.clone()].iter().any(|s| s.to_lowercase().contains(&f)))
    }

    /// Indexes into `items` of the rows to show, in the chosen order.
    pub fn order(&self, items: &[Msg]) -> Vec<usize> {
        let mut v: Vec<usize> = (0..items.len()).filter(|&i| self.shows(&items[i])).collect();
        let key = |m: &Msg| -> String {
            match self.sort.0 {
                0 => m.class().to_lowercase(),
                1 => m.doc.to_lowercase(),
                2 => m.source.to_lowercase(),
                3 => m.text.to_lowercase(),
                4 | 5 => format!("{:020}", m.secs),
                _ => format!("{:010}", m.no),
            }
        };
        v.sort_by(|&a, &b| {
            let o = key(&items[a]).cmp(&key(&items[b])).then(items[a].no.cmp(&items[b].no));
            if self.sort.1 { o } else { o.reverse() }
        });
        v
    }
}

fn icon(p: &egui::Painter, c: egui::Pos2, sev: Sev) {
    match sev {
        Sev::Error => {
            p.circle_filled(c, 6.0, Color32::from_rgb(0xD8, 0x3A, 0x34));
            let s = Stroke::new(1.5, Color32::WHITE);
            p.line_segment([c + vec2(-2.5, -2.5), c + vec2(2.5, 2.5)], s);
            p.line_segment([c + vec2(-2.5, 2.5), c + vec2(2.5, -2.5)], s);
        }
        Sev::Warning => {
            p.add(egui::Shape::convex_polygon(vec![c + vec2(0.0, -6.5), c + vec2(6.5, 5.0), c + vec2(-6.5, 5.0)], Color32::from_rgb(0xE8, 0xB0, 0x20), Stroke::NONE));
            p.line_segment([c + vec2(0.0, -2.0), c + vec2(0.0, 1.5)], Stroke::new(1.5, Color32::BLACK));
            p.circle_filled(c + vec2(0.0, 3.5), 0.9, Color32::BLACK);
        }
        Sev::Info => {
            p.circle_filled(c, 6.0, Color32::from_rgb(0x3A, 0x8E, 0xE0));
            p.line_segment([c + vec2(0.0, -0.5), c + vec2(0.0, 3.0)], Stroke::new(1.5, Color32::WHITE));
            p.circle_filled(c + vec2(0.0, -3.0), 0.9, Color32::WHITE);
        }
    }
}

const ROW: f32 = 20.0;

/// The rows that show between `min` and `max`, given each row's top and, last, the end of them all.
fn in_view(tops: &[f32], min: f32, max: f32) -> std::ops::Range<usize> {
    let n = tops.len() - 1;
    let end = tops.partition_point(|&t| t < max).min(n);
    tops.partition_point(|&t| t <= min).saturating_sub(1).min(end)..end
}

const FAILED: &str = " failed: see Messages";
/// The name a refused save, save as or save copy goes under.
pub(super) const SAVE: &str = "Save";

impl Shell {
    /// Every warning in an import's or export's result, listed in the Messages panel, which
    /// opens, with one status line such as "Imported with 7 warnings: see Messages". With
    /// none, only the last one's status line goes.
    pub(super) fn transfer_warnings(&mut self, done: &str, source: &str, result: &serde_json::Value) {
        // Notes that need no action (`info`) are listed without a status line or opening the panel.
        for i in result["info"].as_array().into_iter().flatten().filter_map(serde_json::Value::as_str) {
            self.messages.note(Sev::Info, Kind::Transfer, "", i.to_string()).source = source.into();
        }
        let list: Vec<&str> = result["warnings"].as_array().into_iter().flatten().filter_map(serde_json::Value::as_str).collect();
        if list.is_empty() {
            self.notice.clear();
            return;
        }
        for w in &list {
            self.messages.note(Sev::Warning, Kind::Transfer, "", w.to_string()).source = source.into();
        }
        let line = format!("{done} with {} warning{}: see Messages", list.len(), if list.len() == 1 { "" } else { "s" });
        self.messages.push(line.clone());
        self.notice = line;
        self.show_panel("view.panel.messages");
    }

    /// A refused import or export (or Edit Footprint on a board): the reason in full in Messages, which opens, and one status
    /// line such as "Gerber Files failed: see Messages".
    pub(super) fn transfer_failed(&mut self, name: &str, error: &str) {
        let row = self.messages.note(Sev::Error, Kind::Transfer, "", error.to_string());
        row.source = name.into();
        self.msg_view.reveal = Some(row.no);
        self.notice = format!("{name}{FAILED}");
        self.show_panel("view.panel.messages");
    }

    /// An import or export that worked takes the last failure's line off the status bar.
    pub(super) fn transfer_succeeded(&mut self) {
        if self.notice.ends_with(FAILED) {
            self.notice.clear();
        }
    }

    /// A save that worked takes a refused save's line off the status bar, and no other failure's.
    pub(super) fn save_succeeded(&mut self) {
        if self.notice.strip_suffix(FAILED) == Some(SAVE) {
            self.notice.clear();
        }
    }

    pub(super) fn messages_panel(&mut self, ui: &mut egui::Ui) {
        // Chips with counts, the text filter and Clear.
        let counts: Vec<usize> = (0..5).map(|c| self.messages.items.iter().filter(|m| m.dest() == Dest::Messages && !m.suppressed && in_chip(m, c) && !(matches!(c, 3 | 4) && m.sev == Sev::Info)).count()).collect();
        let waived = self.messages.items.iter().filter(|m| m.dest() == Dest::Messages && m.suppressed).count();
        // Taken before the toolbar, which would widen the panel's contents if it did not fit.
        let total = ui.available_width();
        let narrow = total < 460.0;
        // A narrow panel has no room for the filter and Clear beside the chips: they go below.
        if narrow {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                ui.spacing_mut().button_padding.x = 3.0;
                self.msg_view.chips(ui, narrow, &counts, waived);
            });
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            ui.spacing_mut().button_padding.x = 3.0;
            if !narrow {
                self.msg_view.chips(ui, narrow, &counts, waived);
            }
            let w = (ui.available_width() - 44.0).max(40.0);
            ui.add(egui::TextEdit::singleline(&mut self.msg_view.filter).hint_text("Filter").desired_width(w));
            if ui.small_button("Clear").clicked() {
                self.messages.clear(Dest::Messages);
                self.msg_view.sel = None;
            }
        });
        let wide = total >= 520.0;
        let mut widths = self.msg_view.widths;
        if !wide {
            // Keep the severity icon, message and date at the default dock width.
            (widths[1], widths[2], widths[4], widths[5], widths[6]) = (0.0, 0.0, 0.0, DATE_WIDTH, 0.0);
            widths[0] = 24.0;
        }
        // Import and export warnings are sentences: their rows wrap, so each can be read in full.
        let wraps = self.messages.items.iter().any(|m| m.kind == Kind::Transfer && self.msg_view.shows(m));
        if wraps && !wide {
            widths[5] = 0.0;
        }
        let fixed: f32 = (0..COLS.len()).filter(|&i| i != 3).map(|i| widths[i]).sum();
        widths[3] = (total - fixed).max(if wide { 120.0 } else { 0.0 });
        self.msg_view.widths[3] = widths[3];
        let xs: Vec<f32> = widths.iter().scan(0.0, |x, w| { let s = *x; *x += w; Some(s) }).collect();
        let off = utc_offset();

        // Header: click to sort, drag the edge to resize.
        let (hr, _) = ui.allocate_exact_size(vec2(total, ROW + 2.0), Sense::hover());
        ui.painter().rect_filled(hr, 0.0, ui.visuals().widgets.inactive.bg_fill);
        for (i, name) in COLS.iter().enumerate() {
            if widths[i] == 0.0 {
                continue;
            }
            let cell = Rect::from_min_size(hr.min + vec2(xs[i], 0.0), vec2(widths[i], hr.height()));
            let r = ui.interact(cell.shrink2(vec2(3.0, 0.0)), ui.auto_id_with(("mh", i)), Sense::click());
            if r.clicked() {
                self.msg_view.sort = if self.msg_view.sort.0 == i { (i, !self.msg_view.sort.1) } else { (i, true) };
            }
            let col = if r.hovered() { ui.visuals().strong_text_color() } else { ui.visuals().text_color() };
            ui.painter().with_clip_rect(cell).text(cell.left_center() + vec2(if i == 0 { 2.0 } else { 6.0 }, 0.0), Align2::LEFT_CENTER, if i == 0 && widths[0] < 60.0 { "" } else { *name }, FontId::proportional(12.0), col);
            if self.msg_view.sort.0 == i {
                let c = pos2(cell.right() - 10.0, cell.center().y);
                let up = self.msg_view.sort.1;
                let d = if up { -3.0 } else { 3.0 };
                ui.painter().add(egui::Shape::convex_polygon(vec![c + vec2(0.0, d), c + vec2(-4.0, -d), c + vec2(4.0, -d)], col, Stroke::NONE));
            }
            if i != 3 && i != 6 && wide {
                let grip = Rect::from_min_size(pos2(cell.right() - 3.0, cell.top()), vec2(6.0, cell.height()));
                let g = ui.interact(grip, ui.auto_id_with(("mg", i)), Sense::drag());
                if g.hovered() || g.dragged() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                }
                if g.dragged() {
                    self.msg_view.widths[i] = (self.msg_view.widths[i] + g.drag_delta().x).clamp(22.0, 400.0);
                }
                ui.painter().line_segment([pos2(cell.right(), cell.top() + 3.0), pos2(cell.right(), cell.bottom() - 3.0)], Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color));
            }
        }

        let order = self.msg_view.order(&self.messages.items);
        let strip = if self.msg_view.sel.is_some() { 46.0 } else { 0.0 };
        // The panel body already sits in a scroll area of unbounded height: keep this one to the
        // visible part of the panel, or its stick-to-bottom fights the outer scroll (blank space
        // above the last lines, text drawn over Clear).
        let h = (ui.clip_rect().bottom() - ui.cursor().top() - 4.0 - strip - super::panel_parts::SOON).max(60.0);
        let mut probe: Option<(usize, Point)> = None;
        let mut probe_sheet: Option<(coppercraft_model::Id, Point)> = None;
        let mut waive: Option<(coppercraft_model::Id, Point, Option<String>)> = None;
        let mut clear: Option<usize> = None;
        let mut clear_all = false;
        let newest_last = matches!(self.msg_view.sort, (4..=6, true));
        let area = egui::ScrollArea::vertical().id_salt("messages").max_height(h).auto_shrink([false, false]).stick_to_bottom(newest_last && !wraps);
        let reveal = self.msg_view.reveal.take();
        // Only a wrapped row needs its text laid out to know its height (egui keeps the layout).
        let wrap = |ui: &egui::Ui, m: &Msg| (m.kind == Kind::Transfer && widths[3] > 16.0).then(|| ui.painter().layout(m.text.clone(), FontId::proportional(12.0), ui.visuals().text_color(), widths[3] - 12.0));
        let row_height = |g: &Option<std::sync::Arc<egui::Galley>>| g.as_ref().map_or(ROW, |g| (g.size().y + 6.0).max(ROW));
        let gap = ui.spacing().item_spacing.y;
        let mut tops = vec![0.0];
        for &i in &order {
            tops.push(tops[tops.len() - 1] + row_height(&wrap(ui, &self.messages.items[i])) + gap);
        }
        let rows = |ui: &mut egui::Ui, range: std::ops::Range<usize>| {
            for &i in &order[range] {
                let m = &self.messages.items[i];
                let wrapped = wrap(ui, m);
                let height = row_height(&wrapped);
                let (r, resp) = ui.allocate_exact_size(vec2(total, height), Sense::click());
                let sel = self.msg_view.sel == Some(m.no);
                let bg = if sel { ui.visuals().selection.bg_fill } else if m.no % 2 == 0 { ui.visuals().faint_bg_color } else { Color32::TRANSPARENT };
                ui.painter().rect_filled(r, 0.0, bg);
                let p = ui.painter().with_clip_rect(r);
                icon(&p, pos2(r.left() + 11.0, r.center().y), m.sev);
                let txt = if m.suppressed { ui.visuals().weak_text_color() } else { ui.visuals().text_color() };
                let cell = |col: usize, s: &str, extra: f32| {
                    let c = Rect::from_min_size(r.min + vec2(xs[col], 0.0), vec2(widths[col] - 4.0, ROW));
                    ui.painter().with_clip_rect(c).text(c.left_center() + vec2(extra, 0.0), Align2::LEFT_CENTER, s, FontId::proportional(12.0), txt);
                };
                if widths[0] >= 60.0 {
                    cell(0, &m.class(), 22.0);
                }
                if widths[1] > 0.0 {
                    cell(1, &m.doc, 6.0);
                    cell(2, &m.source, 6.0);
                }
                match wrapped {
                    Some(galley) => p.galley(r.min + vec2(xs[3] + 6.0, 3.0), galley, txt),
                    None if widths[3] > 4.0 => cell(3, &m.text, 6.0),
                    None => {}
                }
                if wide {
                    cell(4, &clock(m.secs, off), 6.0);
                    cell(6, &m.no.to_string(), 6.0);
                }
                cell(5, &date(m.secs, off), 6.0);
                let link = m.at.is_some() || m.sch.is_some();
                let resp = if link { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };
                let resp = resp.on_hover_ui(|ui| {
                    ui.set_max_width(420.0);
                    ui.label(format!("{}  {}  {}", m.class(), m.doc, m.source));
                    ui.weak(format!("{} {}", date(m.secs, off), clock(m.secs, off)));
                    ui.label(&m.text);
                    if !m.detail.is_empty() {
                        ui.label(egui::RichText::new(&m.detail).weak());
                    }
                    if link {
                        ui.label(egui::RichText::new("Double-click to go to it").weak());
                    }
                });
                if resp.clicked() || resp.secondary_clicked() {
                    self.msg_view.sel = Some(m.no);
                }
                if resp.double_clicked() {
                    probe = m.at;
                    probe_sheet = m.sch;
                }
                resp.context_menu(|ui| {
                    if ui.button("Clear All").clicked() {
                        clear_all = true;
                        ui.close();
                    }
                    ui.menu_button("Clear Class", |ui| {
                        for (c, name) in CHIPS.iter().enumerate() {
                            if ui.button(format!("{name} ({})", counts[c])).clicked() {
                                clear = Some(c);
                                ui.close();
                            }
                        }
                    });
                    ui.separator();
                    if ui.button("Copy").clicked() {
                        let d = if m.detail.is_empty() { String::new() } else { format!("\t{}", m.detail) };
                        ui.ctx().copy_text(format!("{}\t{}\t{}\t{}\t{}\t{}\t{}{d}", m.class(), m.doc, m.source, m.text, clock(m.secs, off), date(m.secs, off), m.no));
                        ui.close();
                    }
                    if let (Some((sheet, at)), Some((kind, place))) = (m.sch, &m.waive) {
                        let specific = ("Place Specific No ERC for this violation", Some(kind), format!("Marks {place} only, for this kind of violation. Any other pin in the violation is still reported."));
                        // ERC honours a generic marker for these kinds only.
                        let generic = generic_waives(kind).then(|| ("Place Generic No ERC for this violation", None, format!("Marks {place} only, as deliberately left unconnected.")));
                        for (label, violation, hover) in std::iter::once(specific).chain(generic) {
                            if ui.button(label).on_hover_text(hover).clicked() {
                                waive = Some((sheet, at, violation.cloned()));
                                ui.close();
                            }
                        }
                    }
                    if ui.add_enabled(m.at.is_some() || m.sch.is_some(), egui::Button::new("Cross Probe")).clicked() {
                        probe = m.at;
                        probe_sheet = m.sch;
                        ui.close();
                    }
                });
            }
        };
        let area = match order.iter().position(|&i| Some(self.messages.items[i].no) == reveal) {
            Some(row) => area.vertical_scroll_offset(tops[row]),
            None => area,
        };
        // The whole height is allocated for the scroll bar; only the rows in view are drawn.
        area.show_viewport(ui, |ui, view| {
            let mut rows = rows;
            ui.set_height((tops[order.len()] - gap).max(0.0));
            let range = in_view(&tops, view.min.y, view.max.y);
            let area = Rect::from_x_y_ranges(ui.max_rect().x_range(), ui.max_rect().top() + tops[range.start]..=ui.max_rect().top() + tops[range.end]);
            ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
                // Ids go by row, so a row keeps its own as the list scrolls.
                ui.skip_ahead_auto_ids(range.start);
                rows(ui, range);
            });
        });
        // The chosen message in full, with its fix.
        if let Some(m) = self.msg_view.sel.and_then(|n| self.messages.items.iter().find(|m| m.no == n)) {
            egui::ScrollArea::vertical().id_salt("messages_detail").max_height(strip - 4.0).show(ui, |ui| {
                ui.add(egui::Label::new(&m.text).wrap());
                if !m.detail.is_empty() {
                    ui.add(egui::Label::new(egui::RichText::new(&m.detail).weak()).wrap());
                }
            });
        }
        if clear_all {
            self.messages.clear(Dest::Messages);
            self.msg_view.sel = None;
        }
        if let Some(c) = clear {
            self.messages.clear_chip(c);
        }
        if let Some((board, at)) = probe {
            self.go_to(board, at);
        }
        if let Some((sheet, at, violation)) = waive {
            self.place_no_erc(sheet, at, violation);
        }
        if let Some((sheet, at)) = probe_sheet {
            self.go_to_sheet(sheet, at);
        }
    }
}

/// What the Log panel shows: a level filter, a text filter and the selected row.
pub struct LogView {
    /// Error, Warning, Info.
    pub on: [bool; 3],
    pub filter: String,
}

impl Default for LogView {
    fn default() -> Self {
        LogView { on: [true; 3], filter: String::new() }
    }
}

impl LogView {
    /// Indexes into `items` of the Log rows to show, oldest first.
    pub fn rows(&self, items: &[Msg]) -> Vec<usize> {
        let f = self.filter.trim().to_lowercase();
        (0..items.len())
            .filter(|&i| {
                let m = &items[i];
                m.dest() == Dest::Log && self.on[match m.sev { Sev::Error => 0, Sev::Warning => 1, Sev::Info => 2 }] && (f.is_empty() || m.text.to_lowercase().contains(&f) || m.source.to_lowercase().contains(&f))
            })
            .collect()
    }
}

impl Shell {
    /// The Log panel: command results, exports and output jobs, file and agent activity, with
    /// time, source and level; filter by level or text, copy what is shown, clear.
    pub(super) fn log_panel(&mut self, ui: &mut egui::Ui) {
        let counts: Vec<usize> = [Sev::Error, Sev::Warning, Sev::Info].iter().map(|&s| self.messages.items.iter().filter(|m| m.dest() == Dest::Log && m.sev == s).count()).collect();
        let off = utc_offset();
        let line = |m: &Msg| format!("{}\t{}\t{}\t{}", clock(m.secs, off), m.class(), m.source, m.text);
        let mut copy = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            ui.spacing_mut().button_padding.x = 3.0;
            for (i, name) in ["Error", "Warning", "Info"].iter().enumerate() {
                if ui.selectable_label(self.log_view.on[i], egui::RichText::new(format!("{name} {}", counts[i])).size(11.0)).clicked() {
                    self.log_view.on[i] = !self.log_view.on[i];
                }
            }
            let w = (ui.available_width() - 90.0).max(40.0);
            ui.add(egui::TextEdit::singleline(&mut self.log_view.filter).hint_text("Filter").desired_width(w));
            copy = ui.small_button("Copy").on_hover_text("Copy the lines shown").clicked();
            if ui.small_button("Clear").clicked() {
                self.messages.clear(Dest::Log);
            }
        });
        let rows = self.log_view.rows(&self.messages.items);
        if copy {
            let text: Vec<String> = rows.iter().map(|&i| line(&self.messages.items[i])).collect();
            ui.ctx().copy_text(text.join("\n"));
        }
        let h = (ui.clip_rect().bottom() - ui.cursor().top() - 4.0).max(60.0);
        egui::ScrollArea::vertical().id_salt("log").max_height(h).auto_shrink([false, false]).stick_to_bottom(true).show_rows(ui, ROW, rows.len(), |ui, range| {
            for &i in &rows[range] {
                let m = &self.messages.items[i];
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
                if m.no % 2 == 0 {
                    ui.painter().rect_filled(r, 0.0, ui.visuals().faint_bg_color);
                }
                let p = ui.painter().with_clip_rect(r);
                icon(&p, pos2(r.left() + 11.0, r.center().y), m.sev);
                let txt = ui.visuals().text_color();
                p.text(pos2(r.left() + 24.0, r.center().y), Align2::LEFT_CENTER, clock(m.secs, off), FontId::monospace(11.0), txt);
                let text = if m.source.is_empty() { m.text.clone() } else { format!("{}: {}", m.source, m.text) };
                p.text(pos2(r.left() + 88.0, r.center().y), Align2::LEFT_CENTER, text, FontId::proportional(12.0), txt);
                resp.on_hover_text(&m.text).context_menu(|ui| {
                    if ui.button("Copy").clicked() {
                        ui.ctx().copy_text(line(m));
                        ui.close();
                    }
                });
            }
        });
    }
}

/// The rule class a DRC violation kind belongs to: "clearance" is a Clearance Constraint.
/// "NetAntennae (NetAntennae) R1.1 ..." becomes "R1.1 ...": the Class column already names the rule.
pub fn drop_rule_prefix(text: String) -> String {
    let Some((a, rest)) = text.split_once(" (") else { return text };
    let Some((b, tail)) = rest.split_once(")").map(|(b, t)| (b, t.trim_start_matches([':', ' ']))) else { return text };
    if a == b && !a.contains(' ') { tail.to_string() } else { text }
}

pub fn rule_class(kind: &str) -> String {
    match kind {
        "unrouted" => "Un-Routed Net Constraint".into(),
        "short_circuit" | "short" => "Short-Circuit Constraint".into(),
        k => format!("{} Constraint", super::keys::humanize(k)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msgs() -> Msgs {
        let mut m = Msgs::default();
        m.source = "Tools".into();
        m.doc = "A.ccpcb".into();
        m.push("could not open x: no such file".into());
        m.push("opened y".into());
        m.push("  warning: thin".into());
        let d = m.note(Sev::Error, Kind::Drc, &rule_class("clearance"), "Track too close to pad".into());
        d.at = Some((0, Point { x: 1, y: 2 }));
        m.note(Sev::Warning, Kind::Erc, "Floating Pin", "U1.3 floats".into());
        m
    }

    #[test]
    fn plain_pushes_are_classified_and_numbered() {
        let m = msgs();
        let sev: Vec<Sev> = m.items.iter().map(|m| m.sev).collect();
        assert_eq!(sev, [Sev::Error, Sev::Info, Sev::Warning, Sev::Error, Sev::Warning]);
        assert_eq!(m.items.iter().map(|m| m.no).collect::<Vec<_>>(), [1, 2, 3, 4, 5]);
        assert_eq!(m.items[0].source, "Tools");
        assert_eq!(m.items[0].doc, "A.ccpcb");
        assert_eq!(m.items[2].text, "warning: thin");
        assert_eq!(m.items[3].class(), "[Clearance Constraint]");
        assert_eq!(m.items[0].class(), "Error");
        assert_eq!(m.last().unwrap(), "U1.3 floats");
    }

    #[test]
    fn import_warnings_are_listed_in_messages_and_none_say_nothing() {
        let mut shell = crate::shell::Shell::new(&egui::Context::default(), None);
        let (rows, log) = (shell.messages.design_len(), shell.messages.len());
        shell.transfer_warnings("Imported", "Import", &serde_json::json!({"warnings": []}));
        assert!(shell.notice.is_empty() && shell.messages.len() == log);
        shell.transfer_warnings("Imported", "Import", &serde_json::json!({"warnings": ["first", "second"]}));
        assert_eq!(shell.messages.design_len(), rows + 2);
        assert_eq!(shell.notice, "Imported with 2 warnings: see Messages");
        assert_eq!(View::default().order(&shell.messages.items).len(), rows + 2);
        // A later clean one does not leave the last one's line in the status bar.
        shell.transfer_warnings("Exported", "Export", &serde_json::json!({}));
        assert!(shell.notice.is_empty() && shell.messages.design_len() == rows + 2);
        // Info notes are listed as Info, with no status line of their own.
        let log_items = shell.messages.items.len();
        shell.transfer_warnings("Imported", "Import", &serde_json::json!({"info": ["one plane was filled"]}));
        assert!(shell.notice.is_empty() && shell.messages.items.len() == log_items + 1);
        assert_eq!(shell.messages.items.last().unwrap().class(), "Info");
    }

    #[test]
    fn a_refused_export_says_why_and_a_clean_one_clears_the_status_line() {
        let mut shell = crate::shell::Shell::new(&egui::Context::default(), None);
        let dir = std::env::temp_dir().join(format!("cc-refused-{}", std::process::id()));
        let errors = |shell: &Shell| shell.messages.items.iter().filter(|m| m.dest() == Dest::Messages && m.sev == Sev::Error).map(|m| (m.source.clone(), m.text.clone())).collect::<Vec<_>>();
        // A new project's board has no outline, so there is nothing to make Gerbers of.
        shell.dispatch("app.fabrication_outputs.gerber_files");
        let rows = errors(&shell);
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0].0, "Gerber Files");
        assert!(rows[0].1.contains("outline"), "{rows:?}");
        assert_eq!(shell.notice, "Gerber Files failed: see Messages");
        assert!(shell.messages.items.iter().any(|m| m.dest() == Dest::Log && m.text == rows[0].1), "the Log keeps it too");
        shell.messages.source = "Netlist".into();
        assert!(shell.engine("export.netlist", serde_json::json!({"dir": dir})).is_some());
        assert_eq!(shell.notice, "");
        assert_eq!(errors(&shell).len(), 1);
        // Other commands' refusals stay in the Log.
        assert!(shell.engine("pcb.route", serde_json::json!({})).is_none());
        assert!(shell.notice.is_empty() && errors(&shell).len() == 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_refused_save_says_why_and_a_later_save_clears_only_its_own_line() {
        let mut shell = crate::shell::Shell::new(&egui::Context::default(), None);
        let dir = std::env::temp_dir().join(format!("cc-refused-save-{}", std::process::id()));
        let file = dir.join("x.ccprj");
        // No file yet and no path given.
        assert!(shell.engine("project.save", serde_json::json!({})).is_none());
        assert_eq!(shell.notice, "Save failed: see Messages");
        assert!(shell.messages.items.iter().any(|m| m.dest() == Dest::Messages && m.sev == Sev::Error && m.source == "Save"));
        assert!(shell.engine("project.save", serde_json::json!({"path": file})).is_some());
        assert_eq!(shell.notice, "");
        shell.transfer_failed("Gerber Files", "no outline");
        assert!(shell.engine("project.save", serde_json::json!({})).is_some());
        assert_eq!(shell.notice, "Gerber Files failed: see Messages");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// One frame of the Messages panel, and the message rows it painted: text and place.
    fn frame(ctx: &egui::Context, shell: &mut Shell, time: f64, events: Vec<egui::Event>) -> Vec<(String, Rect)> {
        let screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(700.0, 400.0)));
        let mut out = ctx.run_ui(egui::RawInput { screen_rect, time: Some(time), events, ..Default::default() }, |ui| shell.messages_panel(ui));
        out.textures_delta.clear();
        let mut rows: Vec<(String, Rect)> = out.shapes.iter().filter_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.job.text.starts_with("row ") => Some((t.galley.job.text.clone(), t.galley.rect.translate(t.pos.to_vec2()))),
            _ => None,
        }).collect();
        // The hover tooltip repeats a row's text, outside the Message column.
        let column = rows[0].1.left();
        rows.retain(|(_, r)| r.left() == column);
        rows
    }

    #[test]
    fn a_wrapped_row_among_thousands_paints_only_the_visible_ones() {
        const N: usize = 5000;
        let ctx = egui::Context::default();
        let mut shell = Shell::new(&ctx, None);
        shell.messages = Msgs::default();
        shell.msg_view.sort = (6, true);
        for i in 1..=N {
            let (kind, text) = if i == 3 { (Kind::Transfer, format!("row {i} {}", "a long warning ".repeat(40))) } else { (Kind::Drc, format!("row {i}")) };
            shell.messages.note(Sev::Warning, kind, "", text);
        }
        let mut time = 0.0;
        let mut step = |shell: &mut Shell, events| {
            time += 0.1;
            frame(&ctx, shell, time, events)
        };
        let at = pos2(300.0, 200.0);
        let click = |p: egui::Pos2, pressed| egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        let wheel = |y: f32| egui::Event::MouseWheel { source: egui::MouseWheelSource::Wheel, unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, y), phase: egui::TouchPhase::Move, modifiers: Default::default() };
        step(&mut shell, vec![egui::Event::PointerMoved(at)]);
        for (scroll, has) in [(0.0, "row 1"), (-40_000.0, ""), (-1e6, "row 5000")] {
            step(&mut shell, vec![egui::Event::PointerMoved(at), wheel(scroll)]);
            for _ in 0..30 {
                step(&mut shell, vec![]);
            }
            let rows = step(&mut shell, vec![]);
            assert!((5..=20).contains(&rows.len()), "{} rows painted", rows.len());
            assert!(has.is_empty() || rows.iter().any(|(t, r)| t == has && r.bottom() <= 400.0), "{has} is not in view");
            assert!(rows.windows(2).all(|w| w[0].1.bottom() <= w[1].1.top()), "rows overlap");
            // A click on a row chooses that row.
            let (text, place) = rows[rows.len() / 2].clone();
            let no: u32 = text.split(' ').nth(1).unwrap().parse().unwrap();
            let p = pos2(at.x, place.center().y);
            step(&mut shell, vec![egui::Event::PointerMoved(p)]);
            step(&mut shell, vec![click(p, true)]);
            step(&mut shell, vec![click(p, false)]);
            assert_eq!(shell.msg_view.sel, Some(no));
            shell.msg_view.sel = None;
        }
    }

    #[test]
    fn chips_text_filter_and_sort_pick_the_rows() {
        let m = msgs();
        let mut v = View::default();
        // Only the design messages (the DRC and ERC rows) are Messages rows.
        assert_eq!(v.order(&m.items), [3, 4]);
        v.on[3] = false;
        assert_eq!(v.order(&m.items), [4]);
        v.on = [true; 5];
        v.on[0] = false;
        assert_eq!(v.order(&m.items), [4]);
        v.on = [true; 5];
        v.filter = "FLOAT".into();
        assert_eq!(v.order(&m.items), [4]);
        v.filter.clear();
        v.sort = (6, false);
        assert_eq!(v.order(&m.items), [4, 3]);
        v.sort = (0, true);
        // The check rows sort by their bracketed rule.
        assert_eq!(v.order(&m.items), [3, 4]);
    }

    #[test]
    fn design_messages_and_everything_else_route_to_their_own_panel() {
        assert_eq!(route(Kind::Drc), Dest::Messages);
        assert_eq!(route(Kind::Erc), Dest::Messages);
        assert_eq!(route(Kind::General), Dest::Log);
        assert_eq!(route(Kind::Output), Dest::Log);
        let mut m = msgs();
        m.note(Sev::Info, Kind::Output, "", "gerbers: out/".into());
        assert_eq!(m.design_len(), 2);
        assert_eq!(m.len(), 6);
        // Clearing Messages leaves the Log and the other way round.
        m.clear(Dest::Messages);
        assert_eq!((m.design_len(), m.len()), (0, 4));
        m.note(Sev::Error, Kind::Drc, "", "x".into());
        m.clear(Dest::Log);
        assert_eq!((m.design_len(), m.len()), (1, 1));
    }

    #[test]
    fn clearing_the_log_from_its_toolbar_keeps_design_messages() {
        let ctx = egui::Context::default();
        let mut shell = Shell::new(&ctx, None);
        shell.messages = msgs();
        shell.messages.note(Sev::Info, Kind::Output, "", "gerbers: out/".into());
        let frame = |shell: &mut Shell, events| {
            let screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(640.0, 400.0)));
            let mut out = ctx.run_ui(egui::RawInput { screen_rect, events, ..Default::default() }, |ui| shell.log_panel(ui));
            out.textures_delta.clear();
            out
        };
        let first = frame(&mut shell, vec![]);
        let clear = first.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.job.text == "Clear" => Some(text.pos + text.galley.rect.center().to_vec2()),
            _ => None,
        }).expect("the Log toolbar's Clear button");
        frame(&mut shell, vec![egui::Event::PointerMoved(clear)]);
        for pressed in [true, false] {
            frame(&mut shell, vec![egui::Event::PointerButton { pos: clear, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE }]);
        }
        assert_eq!((shell.messages.len(), shell.messages.design_len()), (2, 2));
        assert!(shell.log_view.rows(&shell.messages.items).is_empty());
    }

    #[test]
    fn clearing_a_class_keeps_the_rest() {
        let mut m = msgs();
        m.clear_chip(3);
        assert_eq!(m.len(), 4);
        m.clear_chip(0);
        // The Error chip is Messages' own: the Log's error line stays.
        assert_eq!(m.items.iter().map(|m| m.no).collect::<Vec<_>>(), [1, 2, 3, 5]);
        m.clear(Dest::Messages);
        assert_eq!(m.len(), 3);
    }

    #[test]
    fn the_rule_prefix_is_dropped_when_the_class_shows_it() {
        assert_eq!(drop_rule_prefix("NetAntennae (NetAntennae) R1.1 floats".into()), "R1.1 floats");
        assert_eq!(drop_rule_prefix("NetAntennae (NetAntennae): item 36 ends".into()), "item 36 ends");
        assert_eq!(drop_rule_prefix("Track (net A) too close".into()), "Track (net A) too close");
    }

    #[test]
    fn check_chips_count_violations_not_summary_rows() {
        let mut m = msgs();
        m.note(Sev::Info, Kind::Drc, "", "DRC finished: 1 violation(s)".into());
        m.note(Sev::Info, Kind::Erc, "", "No electrical rule violations".into());
        assert_eq!(m.items.iter().filter(|x| in_chip(x, 3)).count(), 1);
        assert_eq!(m.items.iter().filter(|x| in_chip(x, 4)).count(), 1);
        m.set_doc_from(3, "B.ccpcb");
        assert_eq!(m.items[2].doc, "A.ccpcb");
        assert!(m.items[3..].iter().all(|x| x.doc == "B.ccpcb"));
    }

    #[test]
    fn the_clock_reads_time_of_day() {
        assert_eq!(clock(3 * 3600 + 5 * 60 + 9, 0), "03:05:09");
        assert_eq!(clock(1800, 10 * 3600), "10:30:00");
        assert_eq!(clock(1800, -3600), "23:30:00");
    }

    #[test]
    fn the_message_date_uses_the_same_local_day_as_the_clock() {
        assert_eq!(date(0, -3600), "1969-12-31");
        assert_eq!(date(0, 0), "1970-01-01");
        assert_eq!(date(86_399, 3600), "1970-01-02");
    }

    #[test]
    fn everything_fits_the_panel_at_default_dock_width() {
        let ctx = egui::Context::default();
        let mut shell = Shell::new(&ctx, None);
        shell.messages = msgs();
        for _ in 0..2000 {
            shell.messages.note(Sev::Error, Kind::Drc, "", "Short".into());
        }
        shell.messages.note(Sev::Warning, Kind::Transfer, "", "a long warning ".repeat(20));
        shell.msg_view.sort = (6, false);
        for width in [240.0, 264.0, 459.0, 460.0, 700.0] {
            let screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 400.0)));
            for _ in 0..2 {
                let mut out = ctx.run_ui(egui::RawInput { screen_rect, ..Default::default() }, |ui| shell.messages_panel(ui));
                out.textures_delta.clear();
                let right = |want: &str| out.shapes.iter().filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.job.text.starts_with(want) => Some(t.galley.rect.right() + t.pos.x),
                    _ => None,
                }).fold(f32::NAN, f32::max);
                for want in ["Clear", "Filter", "ERC", "Message", "a long warning"] {
                    assert!(right(want) <= width, "{want} ends at {} in a panel {width} wide", right(want));
                }
            }
        }
    }

    #[test]
    fn messages_paint_the_date_column_at_default_dock_width() {
        let ctx = egui::Context::default();
        let mut shell = Shell::new(&ctx, None);
        shell.messages = msgs();
        let expected = date(shell.messages.items[3].secs, utc_offset());
        let screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(280.0, 400.0)));
        let mut out = ctx.run_ui(egui::RawInput { screen_rect, ..Default::default() }, |ui| shell.messages_panel(ui));
        out.textures_delta.clear();
        for value in ["Date", expected.as_str()] {
            assert!(out.shapes.iter().any(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.job.text == value => {
                    shape.clip_rect.contains_rect(text.galley.rect.translate(text.pos.to_vec2()))
                }
                _ => false,
            }), "{value} should be fully visible in the Messages panel");
        }
    }
}
