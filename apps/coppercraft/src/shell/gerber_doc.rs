//! The Gerber preview, as Altium's CAMtastic view: File > Open of a fab zip, a folder or a single
//! Gerber or drill file, or Preview beside an Output Job's results, opens a read-only document that
//! draws the files themselves (read back by `cf_gerber::read`, not the board they came from), with
//! a switch for each layer and a top and a bottom view. Nothing here changes the design.

use super::{DocKind, Shell, panels::PART_DOC};
use cf_gerber::read::{self, Kind, Layer};
use cf_render::gerber::{self as gr, Px};
use egui::{Color32, Rect, Sense, Ui, pos2, vec2};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Gerber preview tabs use indices from here up: above the part editor's, below the Output Job's.
pub(super) const GERBER_DOC: usize = PART_DOC + PART_DOC / 4;
const _: () = assert!(GERBER_DOC > PART_DOC && GERBER_DOC + 1_000_000 < super::outjob_doc::OUTJOB_DOC);

/// The picture last drawn: the view it was drawn for and the area of the files it covers.
struct Shot {
    key: (u32, u32, i64, i64, u64, bool, u64),
    world: cf_model::geom::Rect,
    tex: egui::TextureHandle,
}

/// One open preview.
struct Preview {
    path: PathBuf,
    layers: Vec<Layer>,
    shown: Vec<bool>,
    bottom: bool,
    shot: Option<Shot>,
}

struct State {
    open: Vec<Preview>,
    /// Files a Preview button asked for, opened on the next frame.
    pending: Vec<PathBuf>,
    /// Fab output folders and zips from the last Output Job run.
    offered: Vec<PathBuf>,
}

static STATE: Mutex<State> = Mutex::new(State { open: vec![], pending: vec![], offered: vec![] });

fn state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    f(&mut STATE.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Does File > Open hand this to the preview rather than open it as a project?
pub(super) fn is_fab(path: &Path) -> bool {
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) || read::is_fab_file(&name)
}

/// The file name extensions File > Open offers for the preview.
pub(super) const EXTENSIONS: [&str; 13] = ["zip", "gbr", "drl", "gtl", "gbl", "gts", "gbs", "gto", "gbo", "gtp", "gbp", "gko", "gm1"];

/// The tabs of the open previews.
pub(super) fn docs() -> Vec<(String, DocKind, usize)> {
    state(|s| s.open.iter().enumerate().map(|(i, p)| (format!("{} (Gerber)", p.path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()), DocKind::Pcb, GERBER_DOC + i)).collect())
}

/// Window > Close All Documents.
pub(super) fn close_all() {
    state(|s| s.open.clear());
}

/// Remember what an Output Job run wrote that the preview can show: zips, and folders holding
/// Gerbers.
pub(super) fn offer(run: &serde_json::Value) {
    let mut found: Vec<PathBuf> = vec![];
    for o in run.get("outputs").and_then(serde_json::Value::as_array).into_iter().flatten() {
        let Some(dir) = o.get("path").and_then(serde_json::Value::as_str).map(PathBuf::from) else { continue };
        let files: Vec<&str> = o.get("files").and_then(serde_json::Value::as_array).into_iter().flatten().filter_map(serde_json::Value::as_str).collect();
        let p = files.iter().any(|f| read::is_fab_file(f)).then_some(dir);
        if let Some(p) = p.filter(|p| !found.contains(p)) {
            found.push(p);
        }
    }
    state(|s| s.offered = found);
}

/// Preview buttons for what the last Output Job run wrote, under its results.
pub(super) fn preview_buttons(ui: &mut Ui) {
    let offered = state(|s| s.offered.clone());
    for p in offered {
        ui.horizontal(|ui| {
            if ui.button("Preview").on_hover_text("Open the files as the fab will read them, layer by layer").clicked() {
                state(|s| s.pending.push(p.clone()));
            }
            ui.weak(p.display().to_string());
        });
    }
}

impl Shell {
    /// Open `path` (a zip, a folder or one file) in a preview tab, or show its tab if it is open.
    pub(super) fn gv_open(&mut self, path: PathBuf) {
        let layers = match read::read_path(&path) {
            Ok(l) => l,
            Err(e) => return self.messages.push(format!("Gerber preview: {e}")),
        };
        let skipped: usize = layers.iter().map(|l| l.skipped).sum();
        self.messages.push(format!("Gerber preview of {}: {} files{}", path.display(), layers.len(), if skipped > 0 { format!(", {skipped} commands not drawn (step and repeat or unknown)") } else { String::new() }));
        let i = state(|s| {
            s.open.retain(|p| p.path != path);
            let shown = layers.iter().map(|l| !matches!(l.kind, Kind::Paste | Kind::Other)).collect();
            s.open.push(Preview { path, layers, shown, bottom: false, shot: None });
            s.open.len() - 1
        });
        self.rebuild_docs();
        if let Some(d) = self.docs.iter().position(|d| d.index == GERBER_DOC + i) {
            self.active = d;
            self.home.active = false;
            self.tool = super::tools::Tool::Select;
        }
    }

    /// Whether the tab at `i` is a Gerber preview.
    pub(super) fn gv_is(&self, i: usize) -> bool {
        self.docs.get(i).is_some_and(|d| d.index >= GERBER_DOC && d.index - GERBER_DOC < state(|s| s.open.len()))
    }

    /// Close the preview tab at `i`.
    pub(super) fn gv_close(&mut self, i: usize) {
        if let Some(k) = self.docs.get(i).and_then(|d| d.index.checked_sub(GERBER_DOC)) {
            state(|s| (k < s.open.len()).then(|| s.open.remove(k)));
            self.rebuild_docs();
        }
    }

    /// Open what a Preview button asked for.
    pub(super) fn gv_poll(&mut self) {
        for p in state(|s| std::mem::take(&mut s.pending)) {
            self.gv_open(p);
        }
    }

    /// The canvas of a preview tab (first opening what a Preview button asked for). False when the
    /// active tab is not one.
    pub(super) fn gv_canvas(&mut self, ui: &mut Ui) -> bool {
        self.gv_poll();
        if !self.gv_is(self.active) {
            return false;
        }
        let k = self.docs[self.active].index - GERBER_DOC;
        let full = ui.available_rect_before_wrap();
        // The layer list sits at the left of the area no panel covers, and Fit fills what is left of
        // it; before the panels are first laid out, wait a frame to fit.
        let free = super::docking::uncovered().map(|f| f.intersect(full)).filter(|f| f.width() > 80.0 && f.height() > 80.0);
        let room = free.unwrap_or(full);
        let side = Rect::from_min_size(pos2(room.min.x, full.min.y), vec2(220.0_f32.min(room.width() * 0.4), full.height()));
        let rect = Rect::from_min_max(pos2(side.max.x, full.min.y), full.max);
        let fit_to = Rect::from_min_max(pos2(side.max.x, room.min.y), room.max);
        let t = solidcraft_theme::Tokens::get();
        ui.painter().rect_filled(side, 0.0, t.file_background);
        let mut refit = false;
        ui.scope_builder(egui::UiBuilder::new().max_rect(side.shrink(6.0)), |ui| {
            state(|s| {
                let Some(p) = s.open.get_mut(k) else { return };
                ui.strong(p.path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
                ui.weak("Read back from the files: what the fab will see");
                ui.horizontal(|ui| {
                    if ui.selectable_label(!p.bottom, "Top").on_hover_text("Look from above").clicked() {
                        p.bottom = false;
                    }
                    if ui.selectable_label(p.bottom, "Bottom").on_hover_text("Look from below: mirrored, bottom layers in front").clicked() {
                        p.bottom = true;
                    }
                    if ui.button("Fit").clicked() {
                        refit = true;
                    }
                });
                ui.horizontal(|ui| {
                    if ui.small_button("All").clicked() {
                        p.shown.iter_mut().for_each(|v| *v = true);
                    }
                    if ui.small_button("None").clicked() {
                        p.shown.iter_mut().for_each(|v| *v = false);
                    }
                    let side = if p.bottom { read::Side::Bottom } else { read::Side::Top };
                    if ui.small_button("This side").on_hover_text("Only this side's layers, the holes and the outline").clicked() {
                        for (v, l) in p.shown.iter_mut().zip(&p.layers) {
                            *v = l.side == side || matches!(l.kind, Kind::Drill | Kind::Profile);
                        }
                    }
                });
                ui.separator();
                egui::ScrollArea::vertical().id_salt("gerber-layers").auto_shrink([false, false]).show(ui, |ui| {
                    for (i, l) in p.layers.iter().enumerate() {
                        ui.horizontal(|ui| {
                            let c = gr::colour(l);
                            let (r, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                            ui.painter().rect_filled(r, 2.0, Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8));
                            let label = l.name.rsplit_once('-').filter(|(a, _)| !a.is_empty()).map_or(l.name.as_str(), |(_, b)| b);
                            ui.checkbox(&mut p.shown[i], label).on_hover_text(format!("{}\n{}{} objects", l.name, if l.function.is_empty() { String::new() } else { format!("{}\n", l.function) }, l.objs.len()));
                        });
                    }
                });
            });
        });
        let resp = ui.allocate_rect(rect, Sense::click_and_drag());
        let ppp = ui.ctx().pixels_per_point();
        let Some((extent, bottom)) = state(|s| s.open.get(k).map(|p| (gr::extent(&p.layers), p.bottom))) else { return true };
        let doc = &mut self.docs[self.active];
        if free.is_none() && doc.fit.is_some() {
            ui.ctx().request_repaint();
        } else if (doc.fit.take().is_some() || refit) && !extent.is_empty() {
            let mil = |c: i64| c as f32 / crate::view::NM_PER_MIL;
            doc.zoom = (fit_to.width() / (mil(extent.width()) * 1.1)).min(fit_to.height() / (mil(extent.height()) * 1.1));
            // Centre the board in the free area, not in the whole canvas under the panels.
            let off = (fit_to.center() - rect.center()) / doc.zoom;
            let flip = if bottom { -1.0 } else { 1.0 };
            doc.centre = pos2(mil(extent.centre().x) - flip * off.x, mil(extent.centre().y) + off.y);
        }
        let flip = if bottom { -1.0 } else { 1.0 };
        let dragging = resp.dragged();
        if dragging {
            doc.centre -= vec2(flip * resp.drag_delta().x, -resp.drag_delta().y) / doc.zoom;
        }
        let px_of = |zoom: f32, centre: egui::Pos2| {
            let c = cf_model::geom::pt((centre.x * crate::view::NM_PER_MIL) as i64, (centre.y * crate::view::NM_PER_MIL) as i64);
            Px::centred(c, f64::from(zoom * ppp) / f64::from(crate::view::NM_PER_MIL), (rect.width() * ppp) as u32, (rect.height() * ppp) as u32, bottom)
        };
        let mut scrolling = false;
        if let Some(h) = resp.hover_pos() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                scrolling = true;
                let at = |zoom, centre| px_of(zoom, centre).point((h.x - rect.min.x) * ppp, (h.y - rect.min.y) * ppp);
                let before = at(doc.zoom, doc.centre);
                let zoom = (doc.zoom * (1.0 + scroll * 0.002)).clamp(0.002, 200.0);
                let after = at(zoom, doc.centre);
                doc.zoom = zoom;
                doc.centre += vec2((before.x - after.x) as f32, (before.y - after.y) as f32) / crate::view::NM_PER_MIL;
            }
        }
        let (zoom, centre) = (doc.zoom, doc.centre);
        let px = px_of(zoom, centre);
        let (w, h) = ((rect.width() * ppp) as u32, (rect.height() * ppp) as u32);
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, Color32::BLACK);
        let ctx = ui.ctx().clone();
        state(|s| {
            let Some(pv) = s.open.get_mut(k) else { return };
            let mask = pv.shown.iter().enumerate().fold(0u64, |m, (i, v)| if *v { m | 1 << (i % 64) } else { m });
            let key = (w, h, (zoom * 1000.0) as i64, ((centre.x * 1000.0) as i64) << 1 ^ (centre.y * 1000.0) as i64, mask, bottom, pv.layers.len() as u64);
            let stale = pv.shot.as_ref().is_none_or(|s| s.key != key);
            // Redraw once the view is still; while it moves, the last picture moves with it.
            let flipped = pv.shot.as_ref().is_some_and(|s| s.key.5 != bottom);
            if stale && (!(dragging || scrolling) || pv.shot.is_none() || flipped) && w > 0 && h > 0 {
                // Bottom first from above, top first from below; holes and outline last.
                let rank = |l: &Layer| match (l.kind, l.side, bottom) {
                    (Kind::Drill | Kind::Profile, ..) => 9,
                    (_, read::Side::Bottom, false) | (_, read::Side::Top, true) => 0,
                    (_, read::Side::Inner | read::Side::Both, _) => 1,
                    _ => 2,
                };
                // `read::order` lists the stack from the top down: from above, the far side's legend
                // is drawn first, so reverse it; from below, the top legend is the farthest.
                let mut order: Vec<(usize, &Layer)> = pv.layers.iter().enumerate().filter(|(i, _)| pv.shown[*i]).collect();
                if !bottom {
                    order.reverse();
                }
                order.sort_by_key(|(_, l)| rank(l));
                let list: Vec<(&Layer, u32, u8)> = order.iter().map(|(_, l)| (*l, gr::colour(l), gr::alpha(l))).collect();
                if let Some(pm) = gr::picture(&list, &px, w, h, 0x000000) {
                    let img = egui::ColorImage::from_rgba_premultiplied([w as usize, h as usize], pm.data());
                    let world = cf_model::geom::Rect::new(px.point(0.0, 0.0), px.point(w as f32, h as f32));
                    let world = cf_model::geom::Rect::new(cf_model::geom::pt(world.min.x.min(world.max.x), world.min.y.min(world.max.y)), cf_model::geom::pt(world.min.x.max(world.max.x), world.min.y.max(world.max.y)));
                    match &mut pv.shot {
                        Some(s) => {
                            s.tex.set(img, egui::TextureOptions::LINEAR);
                            (s.key, s.world) = (key, world);
                        }
                        None => pv.shot = Some(Shot { key, world, tex: ctx.load_texture(format!("gerber-{k}"), img, egui::TextureOptions::LINEAR) }),
                    }
                }
            } else if stale {
                ctx.request_repaint();
            }
            if let Some(s) = &pv.shot {
                // The picture's corners where the current view puts them.
                let to_screen = |q: cf_model::geom::Point| {
                    let (x, y) = px.xy(q);
                    pos2(rect.min.x + x / ppp, rect.min.y + y / ppp)
                };
                let (a, b) = (to_screen(s.world.min), to_screen(s.world.max));
                // The picture was drawn through the same mirror, so it needs no flip of its own.
                p.image(s.tex.id(), Rect::from_two_pos(a, b), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            }
        });
        if let Some(hp) = resp.hover_pos() {
            let q = px.point((hp.x - rect.min.x) * ppp, (hp.y - rect.min.y) * ppp);
            let txt = format!("X {:.3} mm  Y {:.3} mm{}", q.x as f64 / 1e6, q.y as f64 / 1e6, if bottom { "  (from below)" } else { "" });
            p.text(rect.left_bottom() + vec2(8.0, -8.0), egui::Align2::LEFT_BOTTOM, txt, egui::FontId::monospace(12.0), Color32::from_gray(0xC0));
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fab_files_and_zips_go_to_the_preview_and_projects_do_not() {
        for f in ["x/Board.zip", "Board-F_Cu.gbr", "Board-PTH.drl", "OLD.GTL", "a.gm1"] {
            assert!(is_fab(Path::new(f)), "{f}");
        }
        for f in ["Board.ccprj", "Board.ccpcb", "design.json", "Board.PcbDoc"] {
            assert!(!is_fab(Path::new(f)), "{f}");
        }
    }

    #[test]
    fn an_output_job_run_offers_its_gerber_zip_and_folders_but_not_a_bom() {
        let run = serde_json::json!({"outputs": [
            {"container": "Fabrication", "output": "Gerber", "path": "/p/Project Outputs/Fab.zip", "files": ["b-F_Cu.gbr"]},
            {"container": "Fabrication", "output": "Drill", "path": "/p/Project Outputs/Fab.zip", "files": ["b-PTH.drl"]},
            {"container": "Gerbers", "output": "Gerber", "path": "/p/out", "files": ["b-F_Cu.gbr", "b-B_Cu.gbr"]},
            {"container": "Assembly", "output": "BOM", "path": "/p/asm", "files": ["b-BOM.csv"]},
        ]});
        offer(&run);
        assert_eq!(state(|s| s.offered.clone()), [PathBuf::from("/p/Project Outputs/Fab.zip"), PathBuf::from("/p/out")]);
    }
}
