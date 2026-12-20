//! Board checks in the editor: the live ratsnest, Design Rule Check with markers, and the
//! fabrication outputs job.

use super::{DocKind, Shell};
use crate::view;
use cf_drc::Rat;
use cf_model::geom::Point;
use cf_model::pcb;
use egui::{Color32, Stroke, pos2};
use serde_json::json;

/// The ratsnest of `b`, worked out again only when the board differs from the cached one.
pub fn rats<'a>(cache: &'a mut Option<(pcb::Board, Vec<Rat>)>, b: &pcb::Board) -> &'a [Rat] {
    if cache.as_ref().is_none_or(|c| c.0 != *b) {
        *cache = Some((b.clone(), cf_drc::ratsnest(b)));
    }
    &cache.as_ref().unwrap().1
}

/// Thin lines for the unrouted connections.
pub fn draw_rats(p: &egui::Painter, xf: &view::Xf, rats: &[Rat]) {
    for r in rats {
        p.line_segment([xf.p(r.a), xf.p(r.b)], Stroke::new(1.0, Color32::from_rgb(0xE8, 0xE8, 0xB0)));
    }
}

/// A ring and cross on each DRC violation, the same size at every zoom.
pub fn draw_marks(p: &egui::Painter, xf: &view::Xf, marks: &[Point]) {
    let s = Stroke::new(2.0, Color32::from_rgb(0x30, 0xFF, 0x70));
    for m in marks {
        let c = xf.p(*m);
        p.circle_stroke(c, 9.0, s);
        p.line_segment([c + egui::vec2(-4.0, -4.0), c + egui::vec2(4.0, 4.0)], s);
        p.line_segment([c + egui::vec2(-4.0, 4.0), c + egui::vec2(4.0, -4.0)], s);
    }
}

impl Shell {
    /// Tools > Design Rule Check: every violation goes to Messages (click one to go there) and
    /// stays marked on the board until the next run.
    pub(super) fn run_drc(&mut self, board: usize) {
        let Some(v) = self.engine("pcb.drc", json!({"board": board})) else { return };
        let mut marks = vec![];
        for x in v["violations"].as_array().into_iter().flatten() {
            let at = Point { x: x["at"]["x"].as_i64().unwrap_or(0), y: x["at"]["y"].as_i64().unwrap_or(0) };
            self.msg_at.push((self.messages.len(), board, at));
            let warn = if x["severity"] == "warning" { " (warning)" } else { "" };
            self.messages.push(format!("  {}{warn}: {}", x["kind"].as_str().unwrap_or("?"), x["message"].as_str().unwrap_or("")));
            marks.push(at);
        }
        if marks.is_empty() {
            self.messages.push("  no violations".into());
        }
        self.drc = Some((board, marks));
    }

    /// Fix text from the engine with command ids turned into menu paths (or titles).
    fn for_people(&self, text: &str) -> String {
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
        let Some(v) = self.engine("design.check", json!({"board": board})) else { return };
        let checks: Vec<&serde_json::Value> = v["checks"].as_array().into_iter().flatten().collect();
        let failing: Vec<&&serde_json::Value> = checks.iter().filter(|c| c["ok"] != true).collect();
        let blocking = failing.iter().filter(|c| c["blocking"] == true).count();
        self.messages.push(if v["ready"] == true { "  ready to order: every blocking check passes".into() } else { format!("  not ready to order: {blocking} blocking check(s) fail") });
        for c in failing {
            let warn = if c["blocking"] == true { "" } else { " (warning)" };
            let fix = self.for_people(c["fix"].as_str().unwrap_or(""));
            self.messages.push(format!("  {}{warn}: {} problem(s); fix: {fix}", c["name"].as_str().unwrap_or("?"), c["count"]));
            let details: Vec<&serde_json::Value> = c["details"].as_array().into_iter().flatten().collect();
            for d in details.iter().take(10) {
                if let Some(x) = d["at"]["x"].as_i64() {
                    self.msg_at.push((self.messages.len(), board, Point { x, y: d["at"]["y"].as_i64().unwrap_or(0) }));
                }
                let fix = d["fix"].as_str().map(|f| format!("; fix: {}", self.for_people(f))).unwrap_or_default();
                self.messages.push(format!("    {}{fix}", d["message"].as_str().unwrap_or("")));
            }
            if details.len() > 10 {
                self.messages.push(format!("    and {} more", details.len() - 10));
            }
        }
    }

    /// Tools > ERC: every schematic violation goes to Messages, errors first.
    pub(super) fn run_erc(&mut self) {
        let Some(v) = self.engine("sch.erc", json!({})) else { return };
        let mut list: Vec<&serde_json::Value> = v["violations"].as_array().into_iter().flatten().collect();
        list.sort_by_key(|x| x["severity"] != "error");
        for x in &list {
            let fix = x["fix"].as_str().map(|f| format!("; fix: {}", self.for_people(f))).unwrap_or_default();
            self.messages.push(format!("  {} {}: {}{fix}", x["severity"].as_str().unwrap_or("?"), x["kind"].as_str().unwrap_or("?"), x["message"].as_str().unwrap_or("")));
        }
        if list.is_empty() {
            self.messages.push("  no violations".into());
        }
    }

    /// File > Fabrication Outputs: the default job (Gerbers, drill, job file, BOM, pick and place)
    /// into the output folder (Preferences > Outputs) of the saved project, or a folder you pick if it is not saved.
    pub(super) fn fab_outputs(&mut self, board: usize) {
        let dir = match &self.session.path {
            // The project is a folder, or a .ccprj inside one: outputs go in that folder.
            Some(p) => super::prefs::output_dir(p),
            None => match rfd::FileDialog::new().set_title("Folder for fabrication outputs (save the project to use Project Outputs)").pick_folder() {
                Some(d) => d,
                None => return,
            },
        };
        let Some(v) = self.engine("outjob.run", json!({"board": board, "dir": dir})) else { return };
        for o in v["outputs"].as_array().into_iter().flatten() {
            self.messages.push(format!("  {}: {}", o["output"].as_str().unwrap_or("?"), o["path"].as_str().unwrap_or("")));
            for f in o["files"].as_array().into_iter().flatten() {
                self.messages.push(format!("    {}", f.as_str().unwrap_or("")));
            }
        }
        for w in v["warnings"].as_array().into_iter().flatten() {
            self.messages.push(format!("  warning: {}", w.as_str().unwrap_or("")));
        }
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
