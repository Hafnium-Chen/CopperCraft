//! Window > Tile and its companions: the open documents side by side instead of one at a time.
//! The active document's tile is the full editor; the others are drawn, and a click on one makes it
//! the active document. Cascade goes back to one document under the tabs.

use super::dialog::{Part, Popup, Size, button, main_button};
use super::{Doc, DocKey, DocKind, Fit, Layer, Shell, docking, panels, sheet_frame, sync_layers};
use crate::view;
use coppercraft_model::pcb;
use egui::{Color32, Pos2, Rect, Sense, Ui, UiBuilder, pos2, vec2};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum Layout {
    #[default]
    One,
    /// As near square as the count allows.
    Grid,
    /// One above another.
    Rows,
    /// Side by side.
    Columns,
}

/// More tiles than this are too small to read.
const MOST: usize = 9;
const TITLE: f32 = 22.0;
const GAP: f32 = 4.0;

#[derive(Default)]
struct Pane {
    sheet: view::SheetCache,
    board: view::BoardCache,
    layers: Vec<Layer>,
    layer: usize,
}

#[derive(Default)]
pub struct Tiles {
    layout: Layout,
    /// The documents tiled in the last frame: a change fits them to their new tiles.
    shown: Vec<DocKey>,
    panes: HashMap<DocKey, Pane>,
    /// Close Documents, while it asks: the documents ticked to close.
    closing: Option<HashSet<DocKey>>,
}

/// `n` tiles filling `area`, left to right and top to bottom.
fn places(layout: Layout, area: Rect, n: usize) -> Vec<Rect> {
    let cols = match layout {
        Layout::One | Layout::Rows => 1,
        Layout::Columns => n,
        Layout::Grid => (n as f32).sqrt().ceil() as usize,
    }.max(1);
    let rows = n.div_ceil(cols).max(1);
    (0..n).map(|i| {
        let row = i / cols;
        // The last row shares its width among the tiles it has.
        let across = if row + 1 == rows { n - row * cols } else { cols };
        let size = vec2((area.width() - GAP * (across - 1) as f32) / across as f32, (area.height() - GAP * (rows - 1) as f32) / rows as f32);
        Rect::from_min_size(area.min + vec2((i % cols) as f32 * (size.x + GAP), row as f32 * (size.y + GAP)), size)
    }).collect()
}

/// Fit a sheet or board to the part of its canvas `rect` that no panel covers.
pub(super) fn fit(doc: &mut Doc, project: &coppercraft_model::Project, rect: Rect, free: Rect, how: Fit) {
    let mil = |c: i64| c as f32 / view::NM_PER_MIL;
    let corners = |r: coppercraft_model::geom::Rect| (pos2(mil(r.min.x), mil(r.min.y)), pos2(mil(r.max.x), mil(r.max.y)));
    let (min, max) = match doc.kind {
        DocKind::Schematic => {
            let sheet = project.sheets.get(doc.index);
            let size = sheet.map_or(coppercraft_model::geom::pt(279_400_000, 215_900_000), |s| s.size);
            match sheet.map(|s| view::sheet_extent(s)).filter(|r| !r.is_empty() && how == Fit::Objects) {
                Some(r) => corners(r.inflate(12_700_000)),
                None => (pos2(0.0, 0.0), pos2(mil(size.x), mil(size.y))),
            }
        }
        DocKind::Pcb => {
            let outline = |b: &pcb::Board| -> coppercraft_model::geom::Rect { view::outline_points(b).into_iter().collect() };
            let board = project.boards.get(doc.index).map(|b| &**b);
            let shape = board.map(outline).filter(|r| how == Fit::Board && !r.is_empty());
            match shape.or_else(|| board.map(view::board_extent)).filter(|r| !r.is_empty()) {
                Some(r) => corners(r.inflate(2_540_000)),
                None => (pos2(0.0, 0.0), pos2(4000.0, 3000.0)),
            }
        }
    };
    // Fit into the part of the canvas no panel covers, and centre it there.
    let free = Some(free).filter(|f| f.width() > 100.0 && f.height() > 100.0).unwrap_or(rect);
    let extent = max - min;
    doc.zoom = (free.width() / extent.x).min(free.height() / extent.y) * 0.94;
    let off = (free.center() - rect.center()) / doc.zoom;
    doc.centre = min + extent / 2.0 + vec2(-off.x, off.y);
    doc.fit = None;
}

impl Shell {
    /// Window menu arrangements and Close Documents; false for anything else.
    pub(super) fn tiles_command(&mut self, command: &str) -> bool {
        let layout = match command {
            "window.tile" => Layout::Grid,
            "window.tile_horizontally" | "window.arrange_all_windows_horizontally" => Layout::Rows,
            "window.tile_vertically" | "window.arrange_all_windows_vertically" => Layout::Columns,
            "window.cascade" => Layout::One,
            "window.close_documents" => {
                if self.docs.is_empty() || self.pn_none_open() {
                    self.messages.push("Close Documents: no document is open".into());
                } else {
                    self.tiles.closing = Some(HashSet::new());
                }
                return true;
            }
            _ => return false,
        };
        self.home.active = false;
        if layout != Layout::One && self.docs.len() < 2 {
            self.messages.push("Tile: open a second document first (double-click it in the Projects panel)".into());
            return true;
        }
        if layout != Layout::One && self.docs.len() > MOST {
            self.messages.push(format!("Tile: showing {MOST} of the {} open documents; Window > Close Documents closes the ones not needed", self.docs.len()));
        }
        self.tiles.layout = layout;
        // Back under the tabs, the active document is fitted to the whole canvas again.
        self.tiles.shown.clear();
        if layout == Layout::One {
            self.fit_all();
        }
        true
    }

    fn fit_all(&mut self) {
        for d in &mut self.docs {
            d.fit = Some(if d.kind == DocKind::Pcb { Fit::Board } else { Fit::Objects });
        }
    }

    /// The documents that get a tile: all, or the run of [`MOST`] that holds the active one.
    fn tiled(&self) -> std::ops::Range<usize> {
        let n = self.docs.len();
        let from = (self.active + 1).saturating_sub(MOST);
        from..n.min(from + MOST)
    }

    /// Draw the document area: the active document, or every tile.
    pub(super) fn documents(&mut self, ui: &mut Ui, over_panel: bool) {
        let shown = self.tiled();
        if self.tiles.layout == Layout::One || shown.len() < 2 {
            return self.canvas(ui, over_panel);
        }
        let keys: Vec<DocKey> = self.docs[shown.clone()].iter().map(|d| d.key.clone()).collect();
        if self.tiles.shown != keys {
            self.fit_all();
            self.tiles.panes.retain(|k, _| keys.contains(k));
            self.tiles.shown = keys;
        }
        let t = solidcraft_theme::Tokens::get();
        let all = ui.available_rect_before_wrap();
        ui.painter().rect_filled(all, 0.0, t.file_background);
        let area = docking::uncovered().map_or(all, |f| f.intersect(all)).shrink(GAP);
        let mut show = None;
        let rects = places(self.tiles.layout, area, shown.len());
        for (i, rect) in shown.zip(rects) {
            let (title, body) = rect.split_top_bottom_at_y(rect.top() + TITLE);
            let on = i == self.active;
            let head = ui.interact(title, ui.scope_id().with(("tile-title", i)), Sense::click());
            ui.painter().rect_filled(title, 0.0, if on { t.accent_soft } else { t.panel_header });
            ui.painter().with_clip_rect(title).text(title.left_center() + vec2(8.0, 0.0), egui::Align2::LEFT_CENTER, &self.docs[i].name, egui::FontId::proportional(12.5), if on { t.text } else { t.text_dim });
            if on {
                ui.scope_builder(UiBuilder::new().id_salt("tile-active").max_rect(body), |ui| {
                    ui.set_clip_rect(body);
                    self.canvas(ui, over_panel);
                });
            } else {
                let resp = ui.interact(body, ui.scope_id().with(("tile", i)), Sense::click_and_drag());
                super::focus::take_keyboard(&resp);
                self.tile_picture(ui, body, i);
                if !over_panel && (head.clicked() || resp.is_pointer_button_down_on()) {
                    show = Some(i);
                }
            }
            ui.painter().rect_stroke(rect, 0.0, egui::Stroke::new(1.0, if on { t.accent } else { t.dialog_border }), egui::StrokeKind::Inside);
        }
        if let Some(i) = show {
            self.show_doc(i);
            ui.ctx().request_repaint();
        }
    }

    /// What a tile that is not being worked in shows: its sheet or board, as last left.
    fn tile_picture(&mut self, ui: &Ui, rect: Rect, i: usize) {
        let project = &self.session.project;
        let p = ui.painter_at(rect);
        let doc = &mut self.docs[i];
        let design = matches!(doc.key, DocKey::Design(..));
        if let Some(how) = doc.fit.filter(|_| design) {
            fit(doc, project, rect, rect, how);
        }
        let xf = view::Xf { screen: rect.center(), centre: doc.centre, zoom: doc.zoom };
        let pane = self.tiles.panes.entry(doc.key.clone()).or_default();
        let edits = self.session.edits;
        match doc.kind {
            DocKind::Schematic if design => {
                let Some(sheet) = project.sheets.get(doc.index) else { return };
                p.rect_filled(rect, 0.0, Color32::from_gray(0xD8));
                let at = |x: i64, y: i64| -> Pos2 { xf.p(coppercraft_model::geom::pt(x, y)) };
                p.rect_filled(Rect::from_two_pos(at(0, 0), at(sheet.size.x, sheet.size.y)), 0.0, view::rgb(coppercraft_model::frame::paper_color(sheet)));
                sheet_frame::paint(&p, &xf, project, doc.index);
                pane.sheet.update(Self::sheet_cache_key(edits, doc.index, sheet, None), project, doc.index, None);
                view::load_pictures(p.ctx(), &project.images);
                view::sheet_cached(&p, &xf, &pane.sheet, sheet);
            }
            DocKind::Pcb if design => {
                let Some(board) = project.boards.get(doc.index) else { return };
                p.rect_filled(rect, 0.0, Color32::from_gray(0x1C));
                let first = pane.layers.is_empty();
                if pane.board.update(edits, board) || first {
                    sync_layers(&mut pane.layers, &mut pane.layer, view::board_layers(board, &pane.board.used_layers()), board.stack.copper_count());
                }
                if let Some(o) = board.options.as_ref().filter(|_| first) {
                    super::hide_layers(&mut pane.layers, &o.hidden_layers);
                }
                let looks = panels::layer_looks(&pane.layers, pane.layer, &self.pn.show);
                view::board_cached(&p, &xf, &mut pane.board, board, &looks, pane.layers[pane.layer].id, None);
            }
            // Reports, part editors and the like draw themselves only while they are worked in.
            _ => {
                let t = solidcraft_theme::Tokens::get();
                p.rect_filled(rect, 0.0, t.file_background);
                p.text(rect.center(), egui::Align2::CENTER_CENTER, "Click to open here", egui::FontId::proportional(14.0), t.text_dim);
            }
        }
    }

    /// Window > Close Documents: tick the ones to close.
    pub(super) fn close_documents_window(&mut self, ctx: &egui::Context) {
        let Some(mut ticked) = self.tiles.closing.take() else { return };
        let names: Vec<(DocKey, String)> = self.docs.iter().map(|d| (d.key.clone(), d.name.clone())).collect();
        ticked.retain(|k| names.iter().any(|n| n.0 == *k));
        let (mut close, mut cancel) = (false, false);
        let shown = Popup { id: "close_documents", title: "Close Documents", subtitle: "They stay in the project", size: Size::Small }.show_modal(ctx, |ui, part| match part {
            Part::Body => {
                let mut all = ticked.len() == names.len();
                if ui.checkbox(&mut all, "All documents").changed() {
                    ticked = if all { names.iter().map(|n| n.0.clone()).collect() } else { HashSet::new() };
                }
                ui.separator();
                for (key, name) in &names {
                    let mut on = ticked.contains(key);
                    if ui.checkbox(&mut on, name).changed() {
                        if on { ticked.insert(key.clone()) } else { ticked.remove(key) };
                    }
                }
            }
            Part::Buttons => {
                close |= main_button(ui, &format!("Close {}", ticked.len()), !ticked.is_empty()).clicked();
                cancel |= button(ui, "Cancel").clicked();
            }
            Part::Status => {}
        });
        if close || shown.enter && !ticked.is_empty() {
            self.dt_close_docs(ticked.into_iter().collect());
        } else if !cancel && !shown.close {
            self.tiles.closing = Some(ticked);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn tiles_fill_the_area_without_overlapping() {
        let area = Rect::from_min_size(pos2(10.0, 20.0), vec2(1000.0, 600.0));
        for (layout, n, first) in [(Layout::Grid, 5, vec2(330.6, 298.0)), (Layout::Rows, 3, vec2(1000.0, 197.3)), (Layout::Columns, 4, vec2(247.0, 600.0))] {
            let r = places(layout, area, n);
            assert_eq!(r.len(), n);
            assert!((r[0].size() - first).length() < 1.0, "{layout:?}: {:?}", r[0].size());
            assert!(r.iter().all(|a| area.expand(0.01).contains_rect(*a)), "{layout:?}");
            assert!(r.iter().enumerate().all(|(i, a)| r[i + 1..].iter().all(|b| !a.shrink(0.1).intersects(*b))), "{layout:?}");
            assert!((r[n - 1].max - area.max).length() < 0.1, "{layout:?} reaches the corner");
        }
    }

    #[test]
    fn window_commands_arrange_and_close_documents() {
        let mut shell = Shell::new(&egui::Context::default(), None);
        shell.engine("sch.sheet.add", json!({"name": "Second"})).unwrap();
        shell.rebuild_docs();
        for (command, layout) in [
            ("window.tile", Layout::Grid), ("window.tile_horizontally", Layout::Rows), ("window.tile_vertically", Layout::Columns),
            ("window.arrange_all_windows_horizontally", Layout::Rows), ("window.arrange_all_windows_vertically", Layout::Columns), ("window.cascade", Layout::One),
        ] {
            shell.dispatch(command);
            assert_eq!(shell.tiles.layout, layout, "{command}");
        }
        shell.dispatch("window.close_documents");
        assert!(shell.tiles.closing.as_ref().is_some_and(HashSet::is_empty), "nothing is ticked at first");
        let (open, key) = (shell.docs.len(), shell.docs[0].key.clone());
        shell.dt_close_docs(vec![key.clone()]);
        assert_eq!(shell.docs.len(), open - 1);
        assert!(shell.docs.iter().all(|d| d.key != key));
        while shell.docs.len() > 1 {
            let key = shell.docs[0].key.clone();
            shell.dt_close_docs(vec![key]);
        }
        shell.dispatch("window.tile");
        assert_eq!(shell.tiles.layout, Layout::One, "one document has nothing to tile with");
    }
}
