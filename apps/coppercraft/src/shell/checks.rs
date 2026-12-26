//! Board checks in the editor: the live ratsnest, Design Rule Check with markers, and the
//! fabrication outputs job.

use super::msgs::{Kind, Sev, rule_class};
use super::panels::Seen;
use super::{DocKind, Shell};
use crate::view;
use coppercraft_engine::commands::NO_ERC_RULES;
use coppercraft_drc::Rat;
use coppercraft_model::geom::Point;
use coppercraft_model::{Id, Project, pcb, sch};
use egui::{Color32, Pos2, Stroke, pos2, vec2};
use std::collections::HashMap;
use serde_json::json;

/// What a finished DRC shows besides Messages.
enum Show {
    Nothing,
    /// The report, or the popup when the check found nothing.
    Found,
    /// The report, asked for by name.
    Report,
}

/// The end of the pin ERC calls `R1.2`, when it is a pin of `c`.
pub(super) fn pin_end(c: &sch::Component, pin: &str) -> Option<Point> {
    let number = pin.strip_prefix(c.designator.as_str())?.strip_prefix('.')?.rsplit('.').next()?;
    let pin = c.symbol.pins.iter().find(|p| p.number == number && (p.part == 0 || p.part == c.part))?;
    Some(c.placement.apply(pin.hot()))
}

/// The kind of `violation` when a No ERC marker can waive it where [`erc_target`] says. A marker only
/// takes effect on the pin or edge ERC names, not on a guessed centre.
pub(super) fn waivable(violation: &serde_json::Value) -> Option<&str> {
    let exact = violation["at"]["x"].is_i64() || violation["items"].as_array().into_iter().flatten().any(|r| r["pin"].is_string());
    violation["kind"].as_str().filter(|k| exact && NO_ERC_RULES.iter().any(|(rule, _)| rule == k))
}

/// A point from ERC itself, or the first referenced pin or object's location.
pub(super) fn erc_target(project: &Project, violation: &serde_json::Value) -> Option<(Id, Point)> {
    let exact = violation["at"]["x"].as_i64().zip(violation["at"]["y"].as_i64())
        .map(|(x, y)| Point { x, y });
    violation["items"].as_array()?.iter().find_map(|r| {
        let sheet = project.sheets.get(r["sheet"].as_u64()? as usize)?;
        if let Some(at) = exact {
            return Some((sheet.id, at));
        }
        let id = Id(r["id"].as_u64()?);
        let item = sheet.items.iter().find(|i| i.id == id)?;
        if let sch::Kind::Component(c) = &item.kind
            && let Some(at) = r["pin"].as_str().and_then(|pin| pin_end(c, pin))
        {
            return Some((sheet.id, at));
        }
        let bounds = view::sheet_item_box(item);
        (!bounds.is_empty()).then(|| (sheet.id, bounds.centre()))
    })
}

/// The ratsnest of `b`, worked out again only when the board differs from the cached one. `before`
/// is the board as it was at the start of the drag that `b` shows.
pub fn rats<'a>(cache: &'a mut super::board_open::Rats, b: &pcb::Board, before: Option<&pcb::Board>) -> &'a [Rat] {
    // Until something has moved, the drag shows the board the cached lines are of.
    let before = before.filter(|old| *old != b);
    if cache.as_ref().is_none_or(|c| c.2 != before.is_some() || c.0 != *b) {
        *cache = Some((b.clone(), before.map_or_else(|| coppercraft_drc::ratsnest(b), |old| coppercraft_drc::ratsnest_in_drag(b, old)), before.is_some()));
    }
    &cache.as_ref().unwrap().1
}

/// Thin lines for the unrouted connections.
pub fn draw_rats(p: &egui::Painter, xf: &view::Xf, rats: &[Rat]) {
    for r in rats {
        p.line_segment([xf.p(r.a), xf.p(r.b)], Stroke::new(1.0, Color32::from_rgb(0xE8, 0xE8, 0xB0)));
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum MarkStyle {
    Rule,
    Thermal,
    Open,
}

impl MarkStyle {
    fn from_kind(kind: &str) -> Self {
        match kind {
            "unrouted" | "unconnected_pin" => Self::Open,
            "polygon_connect" => Self::Thermal,
            _ => Self::Rule,
        }
    }
}

pub(super) struct DrcMarker {
    at: Point,
    style: MarkStyle,
    messages: Vec<String>,
}

/// Keep every finding in the report, but stack findings at the same board position in one badge.
pub(super) fn drc_markers(drc: &serde_json::Value) -> Vec<DrcMarker> {
    let mut markers: Vec<DrcMarker> = Vec::new();
    let mut by_position: HashMap<Point, usize> = HashMap::new();
    for v in drc["violations"].as_array().into_iter().flatten() {
        let (Some(x), Some(y)) = (v["at"]["x"].as_i64(), v["at"]["y"].as_i64()) else { continue };
        let at = Point { x, y };
        let style = MarkStyle::from_kind(v["kind"].as_str().unwrap_or_default());
        let message = v["message"].as_str().unwrap_or_default();
        let index = *by_position.entry(at).or_insert_with(|| {
            markers.push(DrcMarker { at, style, messages: vec![] });
            markers.len() - 1
        });
        let m = &mut markers[index];
        m.style = m.style.max(style);
        if !m.messages.iter().any(|s| s == message) {
            m.messages.push(message.to_owned());
        }
    }
    markers
}

fn draw_connection_badge(p: &egui::Painter, at: Pos2, style: MarkStyle) -> Pos2 {
    let clip = p.clip_rect();
    let dx = if at.x + 24.0 > clip.right() { -14.0 } else { 14.0 };
    let dy = if at.y - 24.0 < clip.top() { 14.0 } else { -14.0 };
    let c = at + vec2(dx, dy);
    let ink = if style == MarkStyle::Open { Color32::from_rgb(255, 199, 115) } else { Color32::from_rgb(138, 216, 254) };
    let dark = Color32::from_rgb(22, 27, 34);
    p.line_segment([at, c], Stroke::new(2.5, dark));
    p.line_segment([at, c], Stroke::new(1.0, ink));
    p.circle(c, 8.5, dark, Stroke::new(1.3, ink));
    let s = Stroke::new(1.4, ink);
    if style == MarkStyle::Open {
        // Two separate terminals, with a gap between them.
        p.circle_stroke(c + vec2(-3.5, 0.0), 2.2, s);
        p.circle_stroke(c + vec2(3.5, 0.0), 2.2, s);
    } else {
        p.circle_stroke(c, 2.3, s);
        for d in [vec2(-1.0, 0.0), vec2(1.0, 0.0), vec2(0.0, 1.0)] {
            p.line_segment([c + 2.3 * d, c + 5.2 * d], s);
        }
    }
    c
}

pub(super) fn draw_marks(p: &egui::Painter, xf: &view::Xf, board: usize, marks: &[DrcMarker], hover: Option<Pos2>) {
    let generic = Stroke::new(2.0, Color32::from_rgb(0x30, 0xFF, 0x70));
    let mut hovered = None;
    for m in marks {
        let at = xf.p(m.at);
        if !p.clip_rect().expand(24.0).contains(at) {
            continue;
        }
        let c = if m.style == MarkStyle::Rule {
            p.circle_stroke(at, 9.0, generic);
            p.line_segment([at + vec2(-4.0, -4.0), at + vec2(4.0, 4.0)], generic);
            p.line_segment([at + vec2(-4.0, 4.0), at + vec2(4.0, -4.0)], generic);
            at
        } else {
            draw_connection_badge(p, at, m.style)
        };
        if let Some(q) = hover {
            let d = q.distance_sq(c);
            if d <= 100.0 && hovered.as_ref().is_none_or(|(_, _, closest)| d < *closest) {
                hovered = Some((m, c, d));
            }
        }
    }
    if let Some((m, c, _)) = hovered {
        let id = egui::Id::new(("pcb-drc-marker", board, m.at));
        let title = match m.style {
            MarkStyle::Rule => "Design rule violation",
            MarkStyle::Thermal => "Thermal relief",
            MarkStyle::Open => "Open connection",
        };
        egui::Tooltip::always_open(p.ctx().clone(), p.layer_id(), id, c + vec2(0.0, 10.0)).show(|ui| {
            ui.strong(title);
            for message in &m.messages {
                ui.label(message);
            }
        });
    }
}

impl Shell {
    /// Tools > Design Rule Check: every violation goes to Messages (click one to go there) and
    /// stays marked on the board until the next run.
    pub(super) fn run_drc(&mut self, board: usize) {
        self.run_drc_then(board, true, |_, _| {});
    }

    /// `tab`: the person asked for this check, so say what it found: the report, or the popup
    /// when clean. `then` hears whether the check ran.
    pub(super) fn run_drc_then(&mut self, board: usize, tab: bool, then: impl FnOnce(&mut Shell, bool) + 'static) {
        self.drc_then(board, if tab { Show::Found } else { Show::Nothing }, then);
    }

    fn drc_then(&mut self, board: usize, show: Show, then: impl FnOnce(&mut Shell, bool) + 'static) {
        let seen = Seen::of(&self.session);
        self.engine_job("pcb.drc", json!({"board": board}), move |shell, v| {
            if let Some(v) = &v {
                shell.keep_check(Some(board), seen, v);
                shell.drc_done(board, v);
                match show {
                    Show::Nothing => {}
                    Show::Found => shell.drc_result(board, v),
                    Show::Report => {
                        let report = shell.drc_report(board, v);
                        shell.add_check_report(report);
                    }
                }
            }
            then(shell, v.is_some());
        });
    }

    /// The Projects panel's tick: ERC, then DRC of every board. The results go to Messages and to
    /// the marks in the panel, with no report tabs.
    pub(super) fn check_project(&mut self) {
        if self.session.project.sheets.is_empty() {
            return self.check_every_board();
        }
        self.erc_then(false, Shell::check_every_board);
    }

    /// DRC of every board, with no report tabs.
    pub(super) fn check_every_board(&mut self) {
        // The board in front comes last, so its violations are the ones marked on the canvas.
        let front = self.docs.get(self.active).filter(|d| d.kind == DocKind::Pcb).map(|d| d.index);
        let mut boards: Vec<usize> = (0..self.session.project.boards.len()).collect();
        boards.sort_by_key(|&b| Some(b) == front);
        self.check_boards(boards.into_iter());
    }

    fn check_boards(&mut self, mut boards: std::vec::IntoIter<usize>) {
        if let Some(board) = boards.next() {
            self.run_drc_then(board, false, move |shell, ran| {
                // Cancel stops the rest too.
                if ran {
                    shell.check_boards(boards);
                }
            });
        }
    }

    fn drc_done(&mut self, board: usize, v: &serde_json::Value) {
        let doc = self.board_doc(board);
        self.messages.check_again("Design Rule Check", Some(&doc));
        let from = self.messages.len();
        let marks = drc_markers(v);
        let words = self.found_words(board);
        let mut per_rule: std::collections::BTreeMap<String, usize> = Default::default();
        for x in v["violations"].as_array().into_iter().flatten() {
            let at = Point { x: x["at"]["x"].as_i64().unwrap_or(0), y: x["at"]["y"].as_i64().unwrap_or(0) };
            let sev = if x["severity"] == "warning" { Sev::Warning } else { Sev::Error };
            let class = rule_class(x["kind"].as_str().unwrap_or("?"));
            *per_rule.entry(class.clone()).or_default() += 1;
            // In plain words, with what the check wrote in full under it.
            let full = x["message"].as_str().unwrap_or_default();
            let m = self.messages.note(sev, Kind::Drc, &class, words.get(full).cloned().unwrap_or_else(|| full.into()));
            m.at = Some((board, at));
            m.detail = full.into();
            m.source = "Design Rule Check".into();
        }
        // The summary rows say what ran; the DRC chip counts only the violations above.
        let checked = coppercraft_engine::commands::drc_report::evaluated(v).map_or(per_rule.len(), |c| c.len());
        // A capped list: the counts are the true ones, and the text says it stopped.
        let listed: usize = per_rule.values().sum();
        for (class, n) in coppercraft_engine::commands::drc_report::totals(v) {
            per_rule.insert(class, n);
        }
        let count: usize = per_rule.values().sum();
        let stopped = (listed < count).then(|| format!("DRC stopped listing early: {listed}+ violation(s) ({count} found), showing {listed} of {count}. Board Options sets the limit; the report file lists all."));
        let text = if count == 0 && checked == 0 { "No rules were checked: every design rule is turned off".to_string() } else if count == 0 { format!("DRC passed: {checked} rule(s) checked, 0 violations") } else { format!("DRC finished: {count} violation(s) in {} of {} rules", per_rule.len(), checked.max(per_rule.len())) };
        self.messages.note(Sev::Info, Kind::Drc, "", stopped.unwrap_or(text)).source = "Design Rule Check".into();
        for (class, n) in &per_rule {
            self.messages.note(Sev::Info, Kind::Drc, class, format!("{class}: {n} violation(s)")).source = "Design Rule Check".into();
        }
        self.drc = Some((board, marks));
        self.messages.set_doc_from(from, &doc);
    }

    /// A violation was waived: take its marker off the board and its row out of Messages.
    pub(super) fn drop_finding(&mut self, board: usize, at: Point, message: &str) {
        if let Some((_, marks)) = self.drc.as_mut().filter(|d| d.0 == board) {
            marks.iter_mut().filter(|m| m.at == at).for_each(|m| m.messages.retain(|s| s != message));
            marks.retain(|m| !m.messages.is_empty());
        }
        if let Some(i) = self.messages.items.iter().position(|m| m.kind == Kind::Drc && m.at == Some((board, at)) && m.detail == message) {
            self.messages.items.remove(i);
        }
    }

    /// Reports > Design Rule Check: the check and its report tab, and the HTML report written to
    /// Project Outputs (the temp folder for a project not saved yet) as a file for others.
    pub(super) fn run_drc_report(&mut self, board: usize) {
        self.drc_then(board, Show::Report, move |shell, _| {
            let params = if shell.session.path.is_some() { json!({"board": board}) } else { json!({"board": board, "path": std::env::temp_dir()}) };
            shell.engine_start("pcb.drc.report", params);
        });
    }

    /// The board's name, as the Projects panel shows it.
    fn board_doc(&self, board: usize) -> String {
        self.session.project.boards.get(board).map(|b| b.name.clone()).unwrap_or_default()
    }

    /// Fix text from the engine with command ids turned into menu paths (or titles).
    pub(super) fn for_people(&self, text: &str) -> String {
        super::summary::for_people(text, |id| {
            let menu = super::summary::menu_id(id);
            let path = super::guide::menu_path(&self.ui.pcb_menus, menu).or_else(|| super::guide::menu_path(&self.ui.sch_menus, menu));
            // The shortest shortcut too, as Getting Started shows them: "Place > Wire (P,W)".
            let chord = self.keys.map.bindings.iter().filter(|b| b.command == menu).map(|b| b.keys.iter().map(|s| s.to_string()).collect::<Vec<_>>().join(",")).min_by_key(|k| (k.contains(','), k.len()));
            let name = path.map(|p| p.join(" > ")).or_else(|| self.session.command(id).map(|c| c.title.to_string()))?;
            Some(match chord {
                Some(k) => format!("{name} ({k})"),
                None => name,
            })
        })
    }

    /// Tools > Check Design for Fabrication: the verdict, then each failing check with its
    /// problems (click one with a location to jump there) and how to fix it.
    pub(super) fn run_check(&mut self, board: usize) {
        self.engine_job("design.check", json!({"board": board}), move |shell, v| {
            if let Some(v) = v {
                shell.check_done(board, &v);
            }
        });
    }

    fn check_done(&mut self, board: usize, v: &serde_json::Value) {
        let doc = self.board_doc(board);
        self.messages.check_again("Check Design for Fabrication", Some(&doc));
        let from = self.messages.len();
        let checks: Vec<&serde_json::Value> = v["checks"].as_array().into_iter().flatten().collect();
        let failing: Vec<&&serde_json::Value> = checks.iter().filter(|c| c["ok"] != true).collect();
        let blocking = failing.iter().filter(|c| c["blocking"] == true).count();
        let ready = v["ready"] == true;
        let text = if ready { "Ready to order: every blocking check passes".to_string() } else { format!("Not ready to order: {blocking} blocking check(s) fail") };
        self.messages.note(if ready { Sev::Info } else { Sev::Error }, Kind::Drc, "", text).source = "Check Design for Fabrication".into();
        for c in failing {
            let warn = if c["blocking"] == true { "" } else { " (warning)" };
            let fix = self.for_people(c["fix"].as_str().unwrap_or(""));
            let name = c["name"].as_str().unwrap_or("?").to_string();
            let sev = if warn.is_empty() { Sev::Error } else { Sev::Warning };
            let m = self.messages.note(sev, Kind::Drc, &name, format!("{name}: {} problem(s)", c["count"]));
            m.detail = format!("Fix: {fix}");
            m.source = "Check Design for Fabrication".into();
            let details: Vec<&serde_json::Value> = c["details"].as_array().into_iter().flatten().collect();
            for d in details.iter().take(10) {
                let at = d["at"]["x"].as_i64().map(|x| (board, Point { x, y: d["at"]["y"].as_i64().unwrap_or(0) }));
                let fix = d["fix"].as_str().map(|f| format!("Fix: {}", self.for_people(f))).unwrap_or_default();
                let m = self.messages.note(sev, Kind::Drc, &name, d["message"].as_str().or(d.as_str()).unwrap_or("").to_string());
                (m.at, m.detail, m.source) = (at, fix, "Check Design for Fabrication".into());
            }
            // The check lists only the first of many: `count` is all of them.
            let count = c["count"].as_u64().unwrap_or(0) as usize;
            if count > 10 {
                self.messages.note(Sev::Info, Kind::Drc, &name, format!("and {} more", count - 10)).source = "Check Design for Fabrication".into();
            }
        }
        self.messages.set_doc_from(from, &doc);
    }

    /// Tools > ERC: every schematic violation goes to Messages, errors first.
    pub(super) fn run_erc(&mut self) {
        self.erc_then(true, |_| {});
    }

    /// ERC, its report in a tab of its own with `tab`, and `then` once Messages has the result.
    pub(super) fn erc_then(&mut self, tab: bool, then: impl FnOnce(&mut Shell) + 'static) {
        let seen = Seen::of(&self.session);
        self.engine_job("sch.erc", json!({"show_suppressed": true}), move |shell, v| {
            if let Some(v) = v {
                shell.erc_done(tab, seen, &v);
            }
            then(shell);
        });
    }

    fn erc_done(&mut self, tab: bool, seen: Seen, v: &serde_json::Value) {
        use coppercraft_connect::erc_options::Level;

        self.messages.check_again("Electrical Rules Check", None);
        self.keep_check(None, seen, v);
        let leveled = |key: &str| -> Vec<_> {
            let mut list: Vec<_> = v[key].as_array().into_iter().flatten().map(|x| (x, x["severity"].as_str().and_then(Level::parse).unwrap_or(Level::Warning))).collect();
            list.sort_by_key(|(_, level)| !level.blocking());
            list
        };
        // The rows No ERC markers waive come last, hidden until the Suppressed chip is on.
        let (list, waived) = (leveled("violations"), leveled("suppressed"));
        for (&(x, level), suppressed) in list.iter().map(|r| (r, false)).chain(waived.iter().map(|r| (r, true))) {
            let fix = x["fix"].as_str().map(|f| format!("; fix: {}", self.for_people(f))).unwrap_or_default();
            let sev = if level.blocking() { Sev::Error } else { Sev::Warning };
            let rule = x["title"].as_str().map_or_else(|| super::keys::humanize(x["kind"].as_str().unwrap_or("?")), String::from);
            let target = erc_target(&self.session.project, x);
            let message = coppercraft_engine::commands::drc_report::erc_message(x);
            let m = self.messages.note(sev, Kind::Erc, &rule, message);
            m.detail = fix.trim_start_matches("; ").to_string();
            m.source = "Electrical Rules Check".into();
            m.doc = target.and_then(|t| self.session.project.sheets.iter().find(|s| s.id == t.0)).map(|s| s.name.clone()).unwrap_or_default();
            m.sch = target;
            m.suppressed = suppressed;
            let pin = x["items"].as_array().into_iter().flatten().find_map(|r| r["pin"].as_str());
            let place = || pin.map_or_else(|| x["objects"][0].as_str().unwrap_or("this place").to_string(), |p| format!("pin {p}"));
            m.waive = waivable(x).filter(|_| !suppressed).map(|k| (k.to_string(), place()));
        }
        if list.is_empty() {
            let m = self.messages.note(Sev::Info, Kind::Erc, "", "No electrical rule violations".into());
            // It covers the whole project, so this names no one document.
            (m.source, m.doc) = ("Electrical Rules Check".into(), String::new());
        }
        if tab {
            self.erc_result(v);
        }
    }

    /// Messages > right-click > Place No ERC: mark the violation's place, for one kind or every kind.
    pub(super) fn place_no_erc(&mut self, sheet: Id, at: Point, violation: Option<String>) {
        let Some(si) = self.session.project.sheets.iter().position(|s| s.id == sheet) else { return };
        self.engine("sch.place.no_erc", json!({"sheet": si, "at": [at.x, at.y], "violation": violation}));
    }

    /// File > Fabrication Outputs: the default job (Gerbers, drill, job file, BOM, pick and place)
    /// into the output folder (Preferences > Outputs) of the saved project, or a folder you pick if it is not saved.
    pub(super) fn fab_outputs(&mut self, board: usize) {
        let from = self.messages.len();
        let dir = match &self.session.path {
            // The project is a folder, or a .ccprj inside one: outputs go in that folder.
            Some(p) => super::prefs::output_dir(p),
            None => match crate::shell::dialog::FileDialog::new().set_title("Folder for fabrication outputs (save the project to use Project Outputs)").pick_folder() {
                Some(d) => d,
                None => return,
            },
        };
        self.engine_job("outjob.run", json!({"board": board, "dir": dir}), move |shell, v| match v {
            Some(v) => shell.fab_outputs_done(board, from, &v),
            // Not in `engine`, because the Output Job tab shows its own runs' errors.
            None => {
                if let Some(e) = shell.messages.last().cloned() {
                    let name = shell.messages.source.clone();
                    shell.transfer_failed(&name, &e);
                }
            }
        });
    }

    fn fab_outputs_done(&mut self, board: usize, from: usize, v: &serde_json::Value) {
        for o in v["outputs"].as_array().into_iter().flatten() {
            self.messages.note(Sev::Info, Kind::Output, "", format!("{}: {}", o["output"].as_str().unwrap_or("?"), o["path"].as_str().unwrap_or(""))).source = "Fabrication Outputs".into();
            for f in o["files"].as_array().into_iter().flatten() {
                self.messages.note(Sev::Info, Kind::Output, "", f.as_str().unwrap_or("").to_string()).source = "Fabrication Outputs".into();
            }
        }
        self.transfer_warnings("Exported", "Fabrication Outputs", v);
        self.messages.set_doc_from(from, &self.board_doc(board));
    }

    /// Show the schematic sheet with `at` in the middle, reopening its tab if needed.
    pub(super) fn go_to_sheet(&mut self, id: Id, at: Point) {
        let Some(sheet) = self.session.project.sheets.iter().position(|sheet| sheet.id == id) else {
            self.messages.push("The ERC result refers to a removed sheet. Run ERC again.".into());
            return;
        };
        self.pn_open_doc(DocKind::Schematic, sheet);
        let Some(d) = self.docs.get_mut(self.active).filter(|d| d.kind == DocKind::Schematic && d.index == sheet) else { return };
        d.centre = pos2(at.x as f32 / view::NM_PER_MIL, at.y as f32 / view::NM_PER_MIL);
        d.zoom = d.zoom.max(3.0);
        d.fit = None;
    }

    /// Show board `board` centred on `at`, zoomed in enough to see the spot.
    pub(super) fn go_to(&mut self, board: usize, at: Point) {
        let Some(i) = self.docs.iter().position(|d| d.kind == DocKind::Pcb && d.index == board) else { return };
        self.active = i;
        let d = &mut self.docs[i];
        d.centre = pos2(at.x as f32 / view::NM_PER_MIL, at.y as f32 / view::NM_PER_MIL);
        d.zoom = d.zoom.max(3.0);
        d.fit = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connection_markers_stack_findings_at_one_pad() {
        let findings = json!({"violations": [
            {"kind": "polygon_connect", "at": {"x": 10, "y": 20}, "message": "GND needs more spokes"},
            {"kind": "unrouted", "at": {"x": 10, "y": 20}, "message": "GND still has an open connection"},
            {"kind": "polygon_connect", "at": {"x": 30, "y": 40}, "message": "VBUS needs more spokes"},
            {"kind": "unconnected_pin", "at": {"x": 50, "y": 60}, "message": "A pad has no copper connection"},
        ]});
        let marks = drc_markers(&findings);
        assert_eq!(marks.len(), 3);
        assert_eq!(marks[0].style, MarkStyle::Open);
        assert_eq!(marks[0].messages, ["GND needs more spokes", "GND still has an open connection"]);
        assert_eq!(marks[1].style, MarkStyle::Thermal);
        assert_eq!(marks[2].style, MarkStyle::Open);
    }

    #[test]
    fn a_drag_that_has_moved_nothing_keeps_the_ratsnest() {
        let mut s = Shell::new(&egui::Context::default(), None).session;
        s.run("pcb.board.add", json!({"name": "B"})).unwrap();
        let id = s.run("pcb.place.via", json!({"board": 0, "at": [0, 0], "diameter": 600, "hole": 300})).unwrap()["id"].clone();
        let [still, moved] = [0, 700].map(|dx| s.preview("pcb.drag", json!({"items": [{"in": "board", "board": 0, "id": id}], "dx": dx, "dy": 0})).unwrap().boards[0].clone());
        let b = &s.project.boards[0];
        // A line that is not on the board, to tell the cached lines from new ones.
        let mut cache = Some(((**b).clone(), vec![Rat { net: pcb::NetId(1), a: Point::ZERO, b: Point::ZERO }], false));
        assert_eq!(rats(&mut cache, &still, Some(b)).len(), 1);
        assert_eq!(rats(&mut cache, &moved, Some(b)).len(), 0);
    }

    #[test]
    fn a_violation_row_places_a_no_erc_that_silences_it() {
        let mut shell = Shell::new(&egui::Context::default(), None);
        shell.engine("sch.sheet.add", json!({"name": "Main"})).unwrap();
        shell.engine("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["2000mil", "3000mil"], "designator": "R1"})).unwrap();
        shell.engine("sch.erc.set_level", json!({"kind": "unconnected_pin", "level": "Warning"})).unwrap();
        let unconnected = |s: &mut Shell| s.session.run("sch.erc", json!({})).unwrap()["violations"].as_array().unwrap().iter().filter(|v| v["kind"] == "unconnected_pin").count();
        for specific in [true, false] {
            let before = unconnected(&mut shell);
            assert!(before > 0);
            shell.messages.items.clear();
            shell.run_erc();
            let row = shell.messages.items.iter().find(|m| m.waive.as_ref().is_some_and(|w| w.0 == "unconnected_pin")).expect("a row that can be waived");
            let ((sheet, at), kind) = (row.sch.unwrap(), row.waive.clone().map(|w| w.0));
            shell.place_no_erc(sheet, at, kind.filter(|_| specific));
            assert_eq!(unconnected(&mut shell), before - 1, "specific: {specific}");
        }
    }

    #[test]
    fn a_generic_no_erc_silences_whatever_kind_the_row_is() {
        for kind in ["unconnected_pin", "single_pin_net"] {
            let mut shell = Shell::new(&egui::Context::default(), None);
            shell.engine("sch.sheet.add", json!({"name": "Main"})).unwrap();
            shell.engine("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["2000mil", "3000mil"], "designator": "R1"})).unwrap();
            for k in ["unconnected_pin", "single_pin_net"] {
                shell.engine("sch.erc.set_level", json!({"kind": k, "level": "Warning"})).unwrap();
            }
            if kind == "single_pin_net" {
                let erc = shell.session.run("sch.erc", json!({})).unwrap();
                let pin = erc["violations"].as_array().unwrap().iter().find(|v| v["items"][0]["pin"] == "R1.1").unwrap();
                shell.engine("sch.place.net_label", json!({"sheet": 0, "at": [pin["at"]["x"], pin["at"]["y"]], "text": "LONE"})).unwrap();
            }
            let count = |s: &mut Shell| s.session.run("sch.erc", json!({})).unwrap()["violations"].as_array().unwrap().iter().filter(|v| v["kind"] == kind).count();
            let before = count(&mut shell);
            assert!(before > 0, "{kind}");
            shell.run_erc();
            let row = shell.messages.items.iter().find(|m| m.waive.as_ref().is_some_and(|w| w.0 == kind)).expect(kind);
            assert!(row.waive.as_ref().unwrap().1.starts_with("pin R1."), "{kind}");
            let (sheet, at) = row.sch.unwrap();
            shell.place_no_erc(sheet, at, None);
            assert_eq!(count(&mut shell), before - 1, "{kind}");
        }
    }

    #[test]
    fn restoring_history_discards_stale_erc_results() {
        let mut shell = Shell::new(&egui::Context::default(), None);
        shell.engine("sch.sheet.add", json!({"name": "ERC target"})).unwrap();
        for command in ["edit.undo", "edit.redo"] {
            shell.messages.note(Sev::Error, Kind::Erc, "ERC", "Finding from the previous snapshot".into());
            assert_eq!(shell.messages.design_len(), 1);
            shell.engine(command, json!({})).unwrap();
            assert_eq!(shell.messages.design_len(), 0, "{command}");
        }
    }

    #[test]
    fn erc_without_coordinates_reopens_and_centres_its_referenced_sheet() {
        let mut s = Shell::new(&egui::Context::default(), None);
        let sheet = s.session.project.sheets.len();
        s.session.run("sch.sheet.add", json!({"name": "Cross-probe target"})).unwrap();
        s.session.run("sch.place.part", json!({"sheet": sheet, "part": "RES-0603", "designator": "R1", "at": ["1000mil", "1000mil"]})).unwrap();
        let second = s.session.run("sch.place.part", json!({"sheet": sheet, "part": "RES-0603", "designator": "R2", "at": ["2000mil", "1000mil"]})).unwrap();
        s.session.run("sch.set_param", json!({"sheet": sheet, "id": second["id"], "name": "Designator", "value": "R1"})).unwrap();
        let erc = s.session.run("sch.erc", json!({})).unwrap();
        let duplicate = erc["violations"].as_array().unwrap().iter().find(|v| v["kind"] == "duplicate_designator").unwrap();
        assert!(duplicate["at"].is_null());
        let (target, at) = erc_target(&s.session.project, duplicate).expect("the duplicate references its components");
        let sheet_doc = &s.session.project.sheets[sheet];
        let item = sheet_doc.items.iter().find(|i| Some(i.id.0) == duplicate["items"][0]["id"].as_u64()).unwrap();
        assert_eq!(target, sheet_doc.id);
        assert_eq!(at, view::sheet_item_box(item).centre());

        let sch::Kind::Component(c) = &item.kind else { panic!("expected a resistor") };
        let pin = &c.symbol.pins[0];
        let pin_ref = json!({"items": [{"sheet": sheet, "id": item.id.0, "pin": format!("{}.{}", c.designator, pin.number)}]});
        assert_eq!(erc_target(&s.session.project, &pin_ref), Some((target, c.placement.apply(pin.hot()))));

        s.rebuild_docs();
        assert!(s.docs.iter().any(|d| d.kind == DocKind::Schematic && d.index == sheet));
        s.pn_close_doc(DocKind::Schematic, sheet);
        assert!(!s.docs.iter().any(|d| d.kind == DocKind::Schematic && d.index == sheet));
        s.go_to_sheet(target, at);
        let doc = &s.docs[s.active];
        assert_eq!((doc.kind, doc.index), (DocKind::Schematic, sheet));
        assert_eq!(doc.centre, pos2(at.x as f32 / view::NM_PER_MIL, at.y as f32 / view::NM_PER_MIL));
        assert!(doc.zoom >= 3.0 && doc.fit.is_none());
    }
}
