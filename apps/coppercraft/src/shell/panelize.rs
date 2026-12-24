//! The Panelize dialog, with a live preview. From a board (File > New > Panel..., or Place >
//! Embedded Board Array/Panelize on a plain board) it makes a new panel document with
//! pcb.panel.new; on a panel it lays that panel out again with pcb.panel.auto. The preview runs
//! the command on a scratch copy of the project, so what it shows is what OK makes, and a refusal
//! shows in the dialog before anything changes.

use super::dialog::{Part, Popup, Size, button, main_button};
use super::{DocKind, Shell};
use coppercraft_model::geom::{Point, Rect};
use coppercraft_model::panel::ring;
use coppercraft_model::pcb::{Board, Kind, Layer};
use egui::{Color32, Stroke, pos2, vec2};
use serde_json::{Value, json};

const SIDES: &[(&str, &str)] = &[("top_bottom", "Top and bottom"), ("left_right", "Left and right"), ("all", "All four sides"), ("none", "None")];
const SEPS: &[(&str, &str)] = &[("mousebite", "Mouse bites (routed, perforated tabs)"), ("tab", "Plain tabs (routed)"), ("vscore", "V-score (straight cuts, no gap)")];

/// The dialog's settings (kept between uses) and the last preview.
pub struct PanelDlg {
    pub open: bool,
    /// The board the panel holds copies of.
    board: usize,
    /// The panel being laid out again; none to make a new one.
    panel: Option<usize>,
    /// The Name box: the default name until the person types one of their own.
    name: String,
    typed: bool,
    rows: String,
    cols: String,
    gap: String,
    rail: String,
    sides: String,
    separation: String,
    preset: String,
    fiducials: bool,
    tooling: bool,
    /// None: the preset's own choice (JLCPCB asks for the marks).
    vcut_marks: Option<bool>,
    /// The params the preview was made from, and what the command made of them on a scratch copy.
    preview: Option<(Value, Result<(Board, Board, Value), String>)>,
}

impl Default for PanelDlg {
    fn default() -> Self {
        let s = String::new;
        Self { open: false, board: 0, panel: None, name: s(), typed: false, rows: "2".into(), cols: "3".into(), gap: s(), rail: s(), sides: "top_bottom".into(), separation: "mousebite".into(), preset: "JLCPCB".into(), fiducials: true, tooling: true, vcut_marks: None, preview: None }
    }
}

impl PanelDlg {
    fn command(&self) -> &'static str {
        if self.panel.is_some() { "pcb.panel.auto" } else { "pcb.panel.new" }
    }

    /// The new panel's default name for the rows and columns asked for.
    fn default_name(&self, project: &coppercraft_model::Project) -> String {
        let n = |s: &str| s.trim().parse::<u32>().unwrap_or(0);
        project.boards.get(self.board).map_or_else(String::new, |b| coppercraft_engine::commands::panel_name(project, &b.name, n(&self.rows).saturating_mul(n(&self.cols))))
    }

    /// The command's params; blank fields take the preset's numbers.
    fn params(&self) -> Value {
        let n = |s: &str| s.trim().parse::<u32>().unwrap_or(0);
        let mut rails = json!({"sides": self.sides});
        if !self.rail.trim().is_empty() {
            rails["width"] = json!(self.rail.trim());
        }
        let mut p = json!({"board": self.panel.unwrap_or(self.board), "rows": n(&self.rows), "cols": n(&self.cols), "rails": rails, "separation": self.separation, "preset": self.preset,
            "fiducials": self.fiducials, "tooling_holes": self.tooling});
        if self.panel.is_none() && self.typed && !self.name.trim().is_empty() {
            p["name"] = json!(self.name.trim());
        }
        if !self.gap.trim().is_empty() {
            p["gap"] = json!(self.gap.trim());
        }
        if let (Some(m), "vscore") = (self.vcut_marks, self.separation.as_str()) {
            p["vcut_marks"] = json!(m);
        }
        p
    }
}

impl Shell {
    /// Place > Embedded Board Array/Panelize and Design > Panelization (lay out the open panel,
    /// or panel the open board) and File > New > Panel... (always a new panel); false for anything else.
    pub(super) fn panelize_command(&mut self, command: &str) -> bool {
        let new = command == "app.new.panel";
        if !new && (!matches!(command, "pcb.place.embedded_board_array_panelize" | "pcb.design.panelization") || self.kind() != DocKind::Pcb) {
            return false;
        }
        let boards = &self.session.project.boards;
        let open = if self.kind() == DocKind::Pcb { self.board_index() } else { None };
        // The open panel's board, the open board, else the project's first plain board.
        let panel = open.filter(|b| !boards[*b].arrays.is_empty());
        let child = |p: usize| boards[p].arrays.first().and_then(|a| coppercraft_model::panel::child(&self.session.project, a).ok()).map(|x| x.0);
        let Some(b) = panel.and_then(child).or(open.filter(|_| panel.is_none())).or_else(|| boards.iter().position(|b| b.arrays.is_empty() && !b.outline.is_empty())) else {
            self.messages.push("Panelize: the project has no board with an outline to panel (Design > Board Shape first)".into());
            return true;
        };
        let d = &mut self.panel_dlg;
        d.board = b;
        d.panel = if new { None } else { panel };
        if let Some(a) = d.panel.and_then(|p| boards[p].arrays.first()) {
            (d.rows, d.cols) = (a.rows.to_string(), a.cols.to_string());
        }
        self.panel_dlg.typed = false;
        self.panel_dlg.preview = None;
        self.panel_dlg.open = true;
        true
    }

    /// Screenshot hooks: `panel:rows=N`, `panel:cols=N`, `panel:name=TEXT`, `panel:sep=vscore`, `panel:sides=all`,
    /// `panel:gap=LEN`, `panel:preset=PCBWay`, `panel:ok`.
    pub(super) fn panelize_dev(&mut self, c: &str) -> bool {
        let Some(c) = c.strip_prefix("panel:") else { return false };
        let d = &mut self.panel_dlg;
        match c.split_once('=') {
            Some(("rows", v)) => d.rows = v.into(),
            Some(("cols", v)) => d.cols = v.into(),
            Some(("name", v)) => (d.name, d.typed) = (v.into(), true),
            Some(("sep", v)) => d.separation = v.into(),
            Some(("sides", v)) => d.sides = v.into(),
            Some(("gap", v)) => d.gap = v.into(),
            Some(("preset", v)) => d.preset = v.into(),
            _ if c == "ok" => self.panelize_go(),
            _ => return false,
        }
        true
    }

    fn panelize_preview(&mut self) {
        if !self.panel_dlg.typed {
            self.panel_dlg.name = self.panel_dlg.default_name(&self.session.project);
        }
        let p = self.panel_dlg.params();
        if self.panel_dlg.preview.as_ref().is_some_and(|(k, _)| *k == p) {
            return;
        }
        let mut s = coppercraft_engine::session();
        s.project = self.session.project.clone();
        let made = s.run(self.panel_dlg.command(), p.clone()).map_err(|e| e.to_string()).and_then(|r| {
            let pi = r["board"].as_u64().unwrap_or(0) as usize;
            let panel = s.project.boards.get(pi).map(|b| (**b).clone()).ok_or("no panel made")?;
            let child = s.project.boards.get(self.panel_dlg.board).map(|b| (**b).clone()).ok_or("no board")?;
            Ok((panel, child, r))
        });
        self.panel_dlg.preview = Some((p, made));
    }

    pub(super) fn panelize_window(&mut self, ctx: &egui::Context) {
        if !self.panel_dlg.open {
            return;
        }
        if self.session.project.boards.get(self.panel_dlg.board).is_none() {
            self.panel_dlg.open = false;
            return;
        }
        self.panelize_preview();
        let boards = &self.session.project.boards;
        let title = match self.panel_dlg.panel.and_then(|p| boards.get(p)) {
            Some(p) => format!("Lay out {}", p.name),
            None => format!("Panelize {}", boards[self.panel_dlg.board].name),
        };
        let default_name = self.panel_dlg.default_name(&self.session.project);
        let (mut go, mut cancel) = (false, false);
        let d = &mut self.panel_dlg;
        let ready = matches!(d.preview, Some((_, Ok(_))));
        let shown = Popup { id: "panelize", title: &title, subtitle: "", size: Size::Large }.show(ctx, |ui, part| match part {
            Part::Body => {
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(250.0);
                        let combo = |ui: &mut egui::Ui, id: &str, v: &mut String, opts: &[(&str, &str)]| {
                            let shown = opts.iter().find(|o| o.0 == v.as_str()).map_or(v.as_str(), |o| o.1).to_string();
                            egui::ComboBox::from_id_salt(id).selected_text(shown).width(150.0).show_ui(ui, |ui| {
                                for (k, label) in opts {
                                    ui.selectable_value(v, k.to_string(), *label);
                                }
                            });
                        };
                        egui::Grid::new("panelize_grid").num_columns(2).spacing(vec2(8.0, 6.0)).show(ui, |ui| {
                            if d.panel.is_none() {
                                ui.label("Name");
                                d.typed |= ui.add(egui::TextEdit::singleline(&mut d.name).hint_text(default_name.as_str()).desired_width(150.0)).changed();
                                ui.end_row();
                            }
                            ui.label("Rows");
                            ui.add(egui::TextEdit::singleline(&mut d.rows).desired_width(50.0));
                            ui.end_row();
                            ui.label("Columns");
                            ui.add(egui::TextEdit::singleline(&mut d.cols).desired_width(50.0));
                            ui.end_row();
                            ui.label("Separation");
                            combo(ui, "panel_sep", &mut d.separation, SEPS);
                            ui.end_row();
                            ui.label("Gap");
                            ui.add_enabled(d.separation != "vscore", egui::TextEdit::singleline(&mut d.gap).hint_text("preset").desired_width(80.0));
                            ui.end_row();
                            ui.label("Rails");
                            combo(ui, "panel_sides", &mut d.sides, SIDES);
                            ui.end_row();
                            ui.label("Rail width");
                            ui.add_enabled(d.sides != "none", egui::TextEdit::singleline(&mut d.rail).hint_text("preset").desired_width(80.0));
                            ui.end_row();
                            ui.label("Preset");
                            combo(ui, "panel_preset", &mut d.preset, &[("JLCPCB", "JLCPCB"), ("PCBWay", "PCBWay")]);
                            ui.end_row();
                        });
                        ui.checkbox(&mut d.fiducials, "Fiducials on the rails");
                        ui.checkbox(&mut d.tooling, "Tooling holes on the rails");
                        if d.separation == "vscore" {
                            let mut on = d.vcut_marks.unwrap_or(d.preset == "JLCPCB");
                            if ui.checkbox(&mut on, "Mark V-CUT on the outline layer").changed() {
                                d.vcut_marks = Some(on);
                            }
                        }
                        ui.weak("Blank fields take the preset's numbers (templates/panels, each with its source page).");
                        if d.panel.is_some() {
                            ui.weak("Laying out again replaces the arrays, outline and what the last layout made; your own objects stay.");
                        }
                    });
                    ui.add_space(12.0);
                    ui.vertical(|ui| {
                        ui.set_max_width(440.0);
                        let (resp, p) = ui.allocate_painter(vec2(440.0, 300.0), egui::Sense::hover());
                        p.rect_filled(resp.rect, 2.0, Color32::from_gray(0x1C));
                        match d.preview.as_ref().map(|x| &x.1) {
                            Some(Ok((panel, child, r))) => {
                                draw(&p, resp.rect.shrink(10.0), panel, child);
                                let size = &r["size_mm"];
                                ui.label(format!("{} {}, {:.1} x {:.1} mm", r["copies"], if r["copies"] == 1 { "copy" } else { "copies" }, size[0].as_f64().unwrap_or(0.0), size[1].as_f64().unwrap_or(0.0)));
                                let parts: Vec<String> = [("tabs", "tabs"), ("mouse_bites", "mouse-bite holes"), ("vscores", "V-score lines"), ("fiducials", "fiducials"), ("tooling_holes", "tooling holes")]
                                    .iter()
                                    .filter_map(|(k, l)| r[*k].as_u64().filter(|n| *n > 0).map(|n| format!("{n} {l}")))
                                    .collect();
                                ui.weak(parts.join(", "));
                                egui::ScrollArea::vertical().id_salt("panelize_warnings").max_height(110.0).show(ui, |ui| {
                                    for w in r["warnings"].as_array().into_iter().flatten() {
                                        ui.colored_label(Color32::from_rgb(230, 180, 60), w.as_str().unwrap_or(""));
                                    }
                                });
                            }
                            Some(Err(e)) => {
                                p.text(resp.rect.center(), egui::Align2::CENTER_CENTER, "No panel", egui::FontId::proportional(14.0), Color32::GRAY);
                                ui.colored_label(Color32::from_rgb(235, 110, 100), e);
                            }
                            None => {}
                        }
                    });
                });
            }
            Part::Buttons => {
                go |= main_button(ui, "OK", ready).clicked();
                cancel |= button(ui, "Cancel").clicked();
            }
            Part::Status => {}
        });
        if shown.close || cancel {
            self.panel_dlg.open = false;
        }
        if go || shown.enter && ready {
            self.panelize_go();
        }
    }

    /// Make the panel and show it. The dialog stays open if the engine refuses.
    fn panelize_go(&mut self) {
        let p = self.panel_dlg.params();
        self.engine_job(self.panel_dlg.command(), p, |shell, r| {
            let Some(r) = r else { return };
            shell.panel_dlg.open = false;
            let pi = r["board"].as_u64().unwrap_or(0) as usize;
            if let Some(i) = shell.docs.iter().position(|d| d.kind == DocKind::Pcb && d.index == pi) {
                shell.active = i;
            }
        });
    }
}

/// The panel at a glance: outline and cutouts, each copy's outline, V-scores, holes and fiducials.
fn draw(p: &egui::Painter, area: egui::Rect, panel: &Board, child: &Board) {
    let outline = ring(&panel.outline);
    let bb: Rect = outline.iter().copied().collect();
    if bb.width() <= 0 || bb.height() <= 0 {
        return;
    }
    let s = (area.width() / bb.width() as f32).min(area.height() / bb.height() as f32);
    let off = vec2((area.width() - bb.width() as f32 * s) / 2.0, (area.height() - bb.height() as f32 * s) / 2.0);
    let xy = |q: Point| pos2(area.left() + off.x + (q.x - bb.min.x) as f32 * s, area.bottom() - off.y - (q.y - bb.min.y) as f32 * s);
    let poly = |pts: &[Point], c: Color32, w: f32| {
        let mut v: Vec<egui::Pos2> = pts.iter().map(|q| xy(*q)).collect();
        if let Some(f) = v.first().copied() {
            v.push(f);
        }
        p.add(egui::Shape::line(v, Stroke::new(w, c)));
    };
    let board_fill = Color32::from_rgb(0x1F, 0x4D, 0x2B);
    // Routed gaps (the panel's cutouts) are outlined; the boards are filled over the substrate.
    p.rect_filled(egui::Rect::from_two_pos(xy(bb.min), xy(bb.max)), 0.0, Color32::from_rgb(0x2A, 0x3A, 0x2E));
    let child_ring = ring(&child.outline);
    for a in &panel.arrays {
        for (n, xf) in coppercraft_model::panel::copies(a).iter().enumerate() {
            let r: Vec<Point> = child_ring.iter().map(|q| xf.apply(*q)).collect();
            let rb: Rect = r.iter().copied().collect();
            p.rect_filled(egui::Rect::from_two_pos(xy(rb.min), xy(rb.max)).shrink(1.0), 2.0, board_fill);
            poly(&r, Color32::from_rgb(0x7F, 0xC8, 0x8A), 1.2);
            p.text(xy(rb.centre()), egui::Align2::CENTER_CENTER, format!("{}", n + 1), egui::FontId::proportional(12.0), Color32::from_gray(0xD0));
        }
    }
    for c in &panel.cutouts {
        let r = ring(c);
        if r.len() > 2 {
            poly(&r, Color32::from_gray(0x90), 1.0);
        }
    }
    poly(&outline, Color32::WHITE, 1.5);
    for i in &panel.items {
        match &i.kind {
            Kind::Track { layer, a, b, .. } if *layer == Layer::VSCORE => {
                p.add(egui::Shape::dashed_line(&[xy(*a), xy(*b)], Stroke::new(1.2, Color32::from_rgb(0xE0, 0x50, 0x40)), 5.0, 4.0));
            }
            Kind::Pad(pad) if pad.name == "Fiducial" => {
                p.circle_filled(xy(pad.at), (pad.size.x as f32 * s / 2.0).max(2.0), Color32::from_rgb(0xD8, 0xB0, 0x40));
            }
            Kind::Pad(pad) if pad.hole.is_some() => {
                p.circle_stroke(xy(pad.at), (pad.size.x as f32 * s / 2.0).max(1.0), Stroke::new(1.0, Color32::from_gray(0xE0)));
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Name box follows Rows and Columns until a name is typed, and says what OK will make.
    #[test]
    fn the_name_follows_the_copies_until_one_is_typed() {
        let mut shell = Shell::new(&egui::Context::default(), None);
        shell.session.run("pcb.outline.rect", json!({"a": [0, 0], "b": ["30mm", "20mm"]})).unwrap();
        let board = shell.session.project.boards[0].name.clone();
        let made = |s: &Shell| s.panel_dlg.preview.as_ref().unwrap().1.as_ref().unwrap().0.name.clone();
        let named = |s: &mut Shell, set: &[&str]| {
            for c in set {
                assert!(s.panelize_dev(c));
            }
            s.panelize_preview();
            s.panel_dlg.name.clone()
        };
        assert!(shell.panelize_command("app.new.panel"));
        assert_eq!(named(&mut shell, &["panel:rows=3", "panel:cols=4"]), format!("{board}-x12"));
        assert_eq!(named(&mut shell, &["panel:cols=2"]), format!("{board}-x6"));
        assert_eq!(made(&shell), format!("{board}-x6"));
        assert_eq!(named(&mut shell, &["panel:name=Mine", "panel:cols=5"]), "Mine");
        assert_eq!(made(&shell), "Mine");
        // Taken by a panel already in the project.
        shell.session.run("pcb.panel.new", json!({"board": 0, "rows": 3, "cols": 5})).unwrap();
        assert!(shell.panelize_command("app.new.panel"));
        assert_eq!(named(&mut shell, &[]), format!("{board}-x15-2"));
        assert_eq!(made(&shell), format!("{board}-x15-2"));
    }
}
