//! View > 3D Layout Mode: the board drawn as a real board with its parts (coppercraft-3d, on SolidCraft's
//! viewport camera and rasterizer). Altium's mouse: Shift+right-drag orbits about the point under
//! the cursor, right-drag pans, Ctrl+right-drag zooms, and the wheel zooms as it does in 2D.
//! Keys: 2 back to 2D, 3 into 3D, 0 the top view, V,B flips the board over.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use coppercraft_3d::{Board3d, Camera};
use egui::{Align2, Color32, FontId, Rect, Sense, TextureHandle, TextureOptions, Ui, pos2};

use super::{DocKind, Shell};
use coppercraft_engine::Sel;

mod gpu;

#[derive(Default)]
struct Board {
    cam: Option<Camera>,
    /// The scene and the edit count it was built at.
    built: Option<(u64, Arc<Board3d>)>,
    /// Counts the builds, so a scene built again draws again.
    rev: u64,
    /// The bodies of the last build: an edit builds only the parts it changed.
    cache: coppercraft_3d::BodyCache,
    /// The scene as drawn, with the selection lit, and the edits and selection it shows.
    shown: Option<(u64, Arc<Board3d>)>,
    tex: Option<TextureHandle>,
    /// What the texture shows: camera, size and edit count; a change draws again.
    drawn: Option<(String, bool)>,
    /// The orbit pivot of the drag in progress.
    pivot: Option<coppercraft_3d::Vec3>,
    /// Flip or top-view commands that came before the first frame made the camera.
    queued: Vec<&'static str>,
    /// The board's meshes on the GPU, when eframe draws with wgpu.
    gpu: Option<gpu::Gpu>,
    /// The models' generation the last build saw, and when it was made: models read since
    /// build the board again, at most once a second while more are coming.
    models_seen: u64,
    built_at: Option<std::time::Instant>,
    /// When the view opened, and whether every model has arrived since (timing runs).
    opened: Option<std::time::Instant>,
    framed: bool,
    ready: bool,
    /// The number of parts over the limits the Messages panel was last told of.
    told: usize,
}

/// STEP models for every 3D view, read in the background and kept simplified.
fn models() -> &'static coppercraft_models::background::Background {
    static BG: std::sync::OnceLock<coppercraft_models::background::Background> = std::sync::OnceLock::new();
    BG.get_or_init(|| coppercraft_models::background::Background::new(coppercraft_models::background::BUDGET))
}

/// Timing runs wait for the models before counting frames, so the frames timed show them.
pub(super) fn loading() -> bool {
    timing() && models().pending() > 0
}

#[derive(Default)]
struct State {
    /// Boards (by index) shown in 3D.
    on: HashMap<usize, Board>,
    /// The wgpu device eframe draws with; none means the CPU picture.
    rs: Option<eframe::egui_wgpu::RenderState>,
    /// COPPERCRAFT_3D_TIMING: frames timed so far.
    timed: usize,
}

thread_local! {
    // Per thread, so parallel tests with their own shells never see each other's 3D boards.
    static STATE: &'static Mutex<State> = Box::leak(Box::default());
}

fn st() -> MutexGuard<'static, State> {
    STATE.with(|s| *s).lock().unwrap_or_else(|e| e.into_inner())
}

fn camera_cmd(command: &str, cam: &mut Camera, b3: &Board3d) {
    if command == "view.flip_board" {
        coppercraft_3d::flip_board(cam);
    } else {
        coppercraft_3d::top_view(cam, b3, f64::from(cam_aspect()));
    }
}

impl Shell {
    fn v3_board(&self) -> Option<usize> {
        self.docs.get(self.active).filter(|d| d.kind == DocKind::Pcb).map(|d| d.index)
    }

    /// Whether the active board document is in 3D.
    #[cfg(test)]
    fn v3_on(&self) -> bool {
        self.v3_board().is_some_and(|b| st().on.contains_key(&b))
    }

    /// Takes the GPU eframe draws with, for the 3D view (once a frame, before the canvas).
    pub(super) fn v3_frame(&mut self, frame: &eframe::Frame) {
        let mut s = st();
        if s.rs.is_none() && std::env::var_os("COPPERCRAFT_3D_CPU").is_none() {
            s.rs = gpu::render_state(frame);
        }
        // COPPERCRAFT_FPS with COPPERCRAFT_3D_TIMING: time the 3D view instead of the 2D board.
        if timing() && self.dev.fps.is_some() && self.dev.frame >= 3
            && let Some(b) = self.v3_board()
            && s.timed == 0
        {
            s.on.entry(b).or_default();
        }
    }

    /// The 3D view's commands; false when `command` is not one of them.
    pub(super) fn v3_command(&mut self, command: &str) -> bool {
        let board = self.v3_board();
        match command {
            "view.3d_layout_mode" => match board {
                Some(b) => {
                    st().on.entry(b).or_default();
                }
                None => self.messages.push("3D Layout Mode: open a PCB document first".into()),
            },
            "view.2d_layout_mode" => {
                if let Some(b) = board {
                    st().on.remove(&b);
                }
            }
            "view.flip_board" | "view.3d_top_view" => {
                let mut s = st();
                match board.and_then(|b| s.on.get_mut(&b)) {
                    Some(v) => match (v.cam.as_mut(), v.built.as_ref()) {
                        (Some(cam), Some((_, b3))) => camera_cmd(command, cam, b3),
                        _ => v.queued.push(if command == "view.flip_board" { "view.flip_board" } else { "view.3d_top_view" }),
                    },
                    None => {
                        drop(s);
                        let what = if command == "view.flip_board" { "Flip Board" } else { "Top view" };
                        self.messages.push(format!("{what} works in the 3D view: press 3 (View > 3D Layout Mode) first"));
                    }
                }
            }
            _ => return false,
        }
        true
    }

    /// Draws the active board in 3D when it is in 3D mode; false otherwise.
    pub(super) fn v3_canvas(&mut self, ui: &mut Ui, wheel_over_panel: bool) -> bool {
        let Some(bi) = self.v3_board() else { return false };
        let mut s = st();
        if !s.on.contains_key(&bi) {
            return false;
        }
        let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        self.cursor_mils = None;
        let timing = timing();
        // Timing runs: rebuild every 30th frame as an edit would, and select another part and
        // pick at the centre every 10th, as a click does.
        let (rebuild, reselect) = (timing && s.timed % 30 == 29, timing && s.timed % 10 == 9);
        let fake_sel = s.timed / 10;
        // Every other timed rebuild starts from an empty cache, as every build did before it.
        let cold = rebuild && (s.timed / 30) % 2 == 0;
        let Some(v) = s.on.get_mut(&bi) else { return false };
        let edits = self.session.edits;
        let opened = *v.opened.get_or_insert_with(std::time::Instant::now);
        let (generation, pending) = (models().generation(), models().pending());
        if pending > 0 {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
        }
        let arrived = generation != v.models_seen && (pending == 0 || v.built_at.is_none_or(|t| t.elapsed().as_secs_f64() > 1.0));
        if rebuild || arrived || v.built.as_ref().is_none_or(|(e, _)| *e != edits) {
            let Some(board) = self.session.project.boards.get(bi) else { return false };
            if cold {
                v.cache = coppercraft_3d::BodyCache::default();
            }
            if arrived {
                v.cache.retry();
            }
            v.cache.limits = Some(coppercraft_3d::Limits::VIEW);
            v.models_seen = generation;
            let t = std::time::Instant::now();
            // Parts with a STEP model (embedded or a library path) show it once it has been read
            // in the background; until then, and past the view's limits, a generated body.
            let b3 = coppercraft_3d::build_cached(board, &models().models(&self.session.project), &mut v.cache);
            if b3.capped != v.told {
                if b3.capped > 0 {
                    self.messages.push(format!("3D: {} of {} parts show a plain body instead of their 3D model, to keep the 3D view within its memory limit", b3.capped, b3.bodies.len()));
                }
                v.told = b3.capped;
            }
            v.built = Some((edits, Arc::new(b3)));
            v.built_at = Some(std::time::Instant::now());
            v.rev += 1;
            if timing {
                eprintln!("3d-timing build{} {:.2} ms", if cold { " (all parts)" } else if rebuild { " (cached parts)" } else { "" }, t.elapsed().as_secs_f64() * 1000.0);
            }
        }
        // Read again: the build has just queued the models it wants.
        if timing && models().pending() == 0 && !v.ready {
            v.ready = true;
            eprintln!("3d-timing models ready {:.2} ms", opened.elapsed().as_secs_f64() * 1000.0);
        }
        let Some((_, b3)) = v.built.clone() else { return false };
        // The selected parts lit, keyed by the build and the selection.
        let comps = &self.session.project.boards[bi].components;
        let mut lit: Vec<usize> = comps.iter().enumerate().filter(|(_, c)| self.session.selection.contains(&Sel::Board { board: bi, id: c.id.0 })).map(|(i, _)| i).collect();
        if timing && !comps.is_empty() {
            lit = vec![fake_sel % comps.len()];
        }
        let scene = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (v.rev, &lit).hash(&mut h);
            h.finish()
        };
        // Fit to the part of the canvas no panel covers, centred there.
        let free = super::docking::uncovered().map(|f| f.intersect(rect)).filter(|f| f.width() > 80.0 && f.height() > 80.0).unwrap_or(rect);
        set_aspect(free.width() / free.height().max(1.0));
        let h = f64::from(rect.height().max(1.0));
        let cam = v.cam.get_or_insert_with(|| {
            let mut c = coppercraft_3d::camera(&b3, &std::env::var("COPPERCRAFT_3D_VIEW").unwrap_or_default(), f64::from(free.width() / free.height().max(1.0))).unwrap_or_default();
            let off = free.center() - rect.center();
            c.pan(f64::from(off.x), f64::from(off.y), h);
            c
        });
        for command in std::mem::take(&mut v.queued) {
            camera_cmd(command, cam, &b3);
        }
        // Altium's 3D mouse: Shift+right-drag orbits, Ctrl+right-drag zooms, right-drag pans.
        let (shift, ctrl) = ui.input(|i| (i.modifiers.shift, i.modifiers.ctrl || i.modifiers.command));
        let anchor = |cam: &Camera, at: egui::Pos2| -> coppercraft_3d::Vec3 {
            let (o, d) = cam.ray(f64::from(at.x - rect.min.x), f64::from(at.y - rect.min.y), f64::from(rect.width()), h);
            let z = b3.thickness;
            if d.z.abs() > 1e-9 {
                let t = (z - o.z) / d.z;
                if t.is_finite() {
                    return o + d * t;
                }
            }
            coppercraft_3d::centre(&b3)
        };
        if resp.drag_started_by(egui::PointerButton::Secondary) {
            v.pivot = resp.interact_pointer_pos().map(|p| anchor(cam, p));
        }
        let moving = resp.dragged_by(egui::PointerButton::Secondary);
        if moving {
            let d = resp.drag_delta();
            if shift {
                let pivot = v.pivot.unwrap_or_else(|| coppercraft_3d::centre(&b3));
                cam.orbit_about(f64::from(d.x), f64::from(d.y), pivot);
            } else if ctrl {
                cam.zoom_at((1.0 + f64::from(d.y) * 0.01).clamp(0.5, 2.0), v.pivot);
            } else {
                cam.pan(f64::from(d.x), f64::from(d.y), h);
            }
        }
        // A click picks the part under the cursor, as in 2D: Shift or Ctrl adds or removes it,
        // a click on nothing clears. The selection is the board's, so 2D and the schematic follow.
        let mut select: Option<Vec<Sel>> = None;
        if resp.clicked_by(egui::PointerButton::Primary)
            && let Some(at) = resp.interact_pointer_pos()
        {
            let (o, d) = cam.ray(f64::from(at.x - rect.min.x), f64::from(at.y - rect.min.y), f64::from(rect.width()), h);
            let hit = coppercraft_3d::pick(&b3, o, d).and_then(|i| comps.get(i)).map(|c| Sel::Board { board: bi, id: c.id.0 });
            let mut sel: Vec<Sel> = if shift || ctrl { self.session.selection.clone() } else { vec![] };
            match hit {
                Some(s) if (shift || ctrl) && sel.contains(&s) => sel.retain(|x| *x != s),
                Some(s) => sel.push(s),
                None => {}
            }
            select = Some(sel);
        }
        if reselect {
            let t = std::time::Instant::now();
            let (o, d) = cam.ray(f64::from(rect.width() / 2.0), f64::from(rect.height() / 2.0), f64::from(rect.width()), h);
            let hit = coppercraft_3d::pick(&b3, o, d);
            eprintln!("3d-timing pick {:.2} ms ({})", t.elapsed().as_secs_f64() * 1000.0, if hit.is_some() { "hit" } else { "miss" });
        }
        if !wheel_over_panel && let Some(hover) = resp.hover_pos() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                let a = anchor(cam, hover);
                cam.zoom_at((1.0 - f64::from(scroll) * 0.002).clamp(0.5, 2.0), Some(a));
            }
        }
        // COPPERCRAFT_3D_TIMING: turn the board a little every frame and log what drawing costs.
        if timing {
            cam.orbit(6.0, 0.0);
            ui.ctx().request_repaint();
        }
        let started = std::time::Instant::now();
        let p = ui.painter_at(rect);
        let ppp = ui.ctx().pixels_per_point();
        let key = format!("{:?} {:?} {scene}", (cam.target, cam.yaw, cam.pitch, cam.distance), rect.size());
        let rs = s.rs.clone();
        let Some(v) = s.on.get_mut(&bi) else { return false };
        let Some(cam) = v.cam.as_ref() else { return false };
        let path = if let Some(rs) = rs {
            // On the GPU: the meshes go up once per build; a new camera or selection only redraws.
            let t = std::time::Instant::now();
            let fresh = v.gpu.as_ref().is_none_or(|g| g.scene != v.rev);
            let g = v.gpu.get_or_insert_with(|| gpu::Gpu::new(&rs, &b3, v.rev));
            g.set_scene(&b3, v.rev);
            if timing && fresh {
                eprintln!("3d-timing upload {:.2} ms", t.elapsed().as_secs_f64() * 1000.0);
            }
            let t = std::time::Instant::now();
            g.set_lit(&lit);
            if timing && reselect {
                eprintln!("3d-timing highlight {:.3} ms", t.elapsed().as_secs_f64() * 1000.0);
            }
            let (w, hh) = ((rect.width() * ppp).round() as u32, (rect.height() * ppp).round() as u32);
            backdrop(&p, rect);
            // Drawn every frame: the texture is the GPU's own and a redraw costs microseconds.
            let id = g.draw(&b3, cam, w, hh, timing);
            p.image(id, rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            "gpu"
        } else {
            // Without wgpu, the CPU picture: at half resolution while it moves, sharp once it stops.
            let rough = moving || (!wheel_over_panel && ui.input(|i| i.smooth_scroll_delta != egui::Vec2::ZERO));
            let scale = if rough { 0.5 } else { ppp.min(2.0) };
            let (w, hh) = ((rect.width() * scale).round().max(1.0) as usize, (rect.height() * scale).round().max(1.0) as usize);
            if v.drawn.as_ref().is_none_or(|(k, r)| *k != key || (*r && !rough)) || v.tex.is_none() {
                if v.shown.as_ref().is_none_or(|(k, _)| *k != scene) {
                    v.shown = Some((scene, if lit.is_empty() { b3.clone() } else { Arc::new(coppercraft_3d::highlighted(&b3, &lit)) }));
                }
                let Some((_, shown)) = &v.shown else { return false };
                let canvas = coppercraft_3d::render(shown, cam, w, hh);
                let img = egui::ColorImage::from_rgba_unmultiplied([canvas.w, canvas.h], &canvas.rgba);
                match v.tex.as_mut() {
                    Some(t) => t.set(img, TextureOptions::LINEAR),
                    None => v.tex = Some(ui.ctx().load_texture("board-3d", img, TextureOptions::LINEAR)),
                }
                v.drawn = Some((key, rough));
                if rough {
                    ui.ctx().request_repaint();
                }
            }
            if let Some(t) = &v.tex {
                p.image(t.id(), rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            }
            "cpu"
        };
        if timing {
            let ms = started.elapsed().as_secs_f64() * 1000.0;
            let n = b3.pieces.iter().map(|p| p.mesh.triangles.len()).sum::<usize>();
            let gpu = s.on.get(&bi).and_then(|v| v.gpu.as_ref()).map_or(0, |g| g.bytes() >> 20);
            if let Some(v) = s.on.get_mut(&bi).filter(|v| !v.framed) {
                v.framed = true;
                eprintln!("3d-timing first frame {:.2} ms after the view opened", v.opened.map_or(0.0, |o| o.elapsed().as_secs_f64() * 1000.0));
            }
            if !loading() {
                eprintln!("3d-timing {path} frame {} {ms:.2} ms ({n} triangles, {gpu} MB on the GPU, {} capped, {:.0}x{:.0} pt)", s.timed, b3.capped, rect.width(), rect.height());
                s.timed += 1;
            }
        }
        let Some(cam) = s.on.get(&bi).and_then(|v| v.cam.as_ref()) else { return true };
        let flipped = cam.pitch < 0.0;
        let side = if flipped { "Bottom side up" } else { "Top side up" };
        let tip = format!("3D  {side}   Click selects, Shift+right-drag orbit, right-drag pan, wheel zoom, 0 top view, V,B flip, 2 for 2D");
        p.text(pos2(free.min.x + 10.0, free.max.y - 10.0), Align2::LEFT_BOTTOM, tip, FontId::proportional(11.0), Color32::from_gray(0xB8));
        drop(s);
        if let Some(items) = select {
            self.engine("edit.select", serde_json::json!({"items": items}));
        }
        true
    }
}

/// The 3D view's backdrop, the same dark gradient the CPU picture has.
fn backdrop(p: &egui::Painter, rect: Rect) {
    let (top, bottom) = (Color32::from_rgb(58, 64, 76), Color32::from_rgb(22, 24, 30));
    let mut m = egui::Mesh::default();
    for (pos, c) in [(rect.left_top(), top), (rect.right_top(), top), (rect.right_bottom(), bottom), (rect.left_bottom(), bottom)] {
        m.colored_vertex(pos, c);
    }
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    p.add(m);
}

/// COPPERCRAFT_3D_TIMING: log what each stage of the 3D view costs (with COPPERCRAFT_FPS, the
/// FPS run times the 3D view of its board).
fn timing() -> bool {
    std::env::var_os("COPPERCRAFT_3D_TIMING").is_some()
}

static ASPECT: Mutex<f32> = Mutex::new(1.5);

fn set_aspect(a: f32) {
    *ASPECT.lock().unwrap_or_else(|e| e.into_inner()) = a;
}

fn cam_aspect() -> f32 {
    *ASPECT.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 3 turns a board document to 3D and 2 back; flip and top view need 3D first.
    #[test]
    fn three_d_toggles_per_board() {
        let mut shell = Shell::new(&egui::Context::default(), None);
        shell.active = shell.docs.iter().position(|d| d.kind == DocKind::Pcb).expect("the new project has a board");
        assert!(!shell.v3_on());
        shell.dispatch("view.3d_layout_mode");
        assert!(shell.v3_on());
        shell.dispatch("view.2d_layout_mode");
        assert!(!shell.v3_on());
        shell.dispatch("view.flip_board");
        assert!(shell.messages.last().is_some_and(|m| m.contains("press 3")));
    }
}
