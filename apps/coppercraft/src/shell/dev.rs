//! Dev hook for agents and CI: `COPPERCRAFT_SHOT=out.png` saves one screenshot after a few frames
//! and exits; `COPPERCRAFT_DOC=1` picks the document, `COPPERCRAFT_KEYS="P"` types keys first
//! (comma separated strokes, e.g. "P,W" or "Ctrl+Q"). `COPPERCRAFT_CLICKS` then drives the canvas,
//! `;` separated, in document mils (Y up): `x,y` left click, `r` right click, `d` double click,
//! `@x,y` moves the cursor only (for previews), `k:Esc` presses a key, `drag:x,y>x,y` drags with
//! the select tool and `hold:x,y>x,y` stops before the release (to show the live drag), `c:x,y`
//! Ctrl+clicks (net highlight), `view:x,y,zoom` centres the view (zoom in px per mil) and
//! `cmd:<id>` runs a menu command by id, `part:<id>` picks a part as the Components panel does, `doc:N` switches tab, `eco:validate` and `eco:execute` press the change order's buttons. `COPPERCRAFT_WIZARD=params.json` opens Design > Make Part
//! filled from library.create_part params (an array makes them in turn) and the click
//! `wizard:create` presses Create. The control channel replaces this later.

use super::Shell;
use super::tools::Click;
use cf_model::geom::{Point, mil};

#[derive(Default)]
pub struct Dev {
    shot: Option<String>,
    keys: Vec<String>,
    clicks: Vec<String>,
    /// A cursor the clicks set, used when the real pointer is not over the canvas.
    pub cursor: Option<Point>,
    pub frame: u32,
}

impl Dev {
    pub fn from_env() -> Self {
        let keys = std::env::var("COPPERCRAFT_KEYS").map(|k| k.split(',').map(str::to_string).collect()).unwrap_or_default();
        let clicks = std::env::var("COPPERCRAFT_CLICKS").map(|k| k.split(';').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()).unwrap_or_default();
        Self { shot: std::env::var("COPPERCRAFT_SHOT").ok(), keys, clicks, cursor: None, frame: 0 }
    }
}

impl Shell {
    fn dev_clicks(&mut self) {
        let zoom = self.docs.get(self.active).map(|d| d.zoom).unwrap_or(0.1);
        let tol = (8.0 / zoom * crate::view::NM_PER_MIL) as cf_model::geom::Coord;
        let point = |s: &str| {
            let (x, y) = s.split_once(',')?;
            Some(Point { x: mil(x.trim().parse().ok()?), y: mil(y.trim().parse().ok()?) })
        };
        for c in std::mem::take(&mut self.dev.clicks) {
            let at = self.dev.cursor.unwrap_or_default();
            if c == "wizard:create" {
                self.wizard_create();
            } else if let Some(k) = c.strip_prefix("k:") {
                if let Some(cmd) = self.keys.press_text(k, self.context()) {
                    self.dispatch(&cmd);
                }
            } else if let Some((how, rest)) = c.split_once(':').filter(|(h, _)| *h == "drag" || *h == "hold") {
                let Some((a, b)) = rest.split_once('>').and_then(|(a, b)| Some((point(a)?, point(b)?))) else { continue };
                self.drag_begin(a, tol);
                self.dev.cursor = Some(b);
                if how == "drag" {
                    self.drag_end(b);
                } else {
                    self.drag_preview(b);
                }
            } else if c == "r" || c == "d" {
                self.any_click(at, if c == "r" { Click::Right } else { Click::Double }, tol);
            } else if c == "eco:validate" {
                self.eco_validate();
            } else if c == "eco:execute" {
                self.eco_execute();
            } else if let Some(id) = c.strip_prefix("part:") {
                self.pick_part(id.trim().to_string());
            } else if let Some(n) = c.strip_prefix("doc:").and_then(|n| n.trim().parse::<usize>().ok()).filter(|n| *n < self.docs.len()) {
                self.active = n;
            } else if let Some(id) = c.strip_prefix("cmd:") {
                self.dispatch(id.trim());
            } else if let Some(v) = c.strip_prefix("view:") {
                let n: Vec<f32> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                if let ([x, y, z], Some(doc)) = (n.as_slice(), self.docs.get_mut(self.active)) {
                    (doc.centre, doc.zoom, doc.fit) = (egui::pos2(*x, *y), *z, None);
                }
            } else if let Some(q) = c.strip_prefix("c:").and_then(point) {
                self.dev.cursor = Some(q);
                self.any_click(q, Click::Ctrl, tol);
            } else if let Some(q) = c.strip_prefix('@').and_then(point) {
                self.dev.cursor = Some(q);
            } else if let Some(q) = point(&c) {
                self.dev.cursor = Some(q);
                self.any_click(q, Click::Left, tol);
            }
        }
    }

    pub(super) fn dev_frame(&mut self, ctx: &egui::Context) {
        if self.dev.shot.is_none() {
            return;
        }
        self.dev.frame += 1;
        ctx.request_repaint();
        if self.dev.frame == 5 {
            for k in std::mem::take(&mut self.dev.keys) {
                if let Some(c) = self.keys.press_text(&k, self.context()) {
                    self.dispatch(&c);
                }
            }
            self.pn_dev();
            self.dev_clicks();
        }
        if self.dev.frame == 10
            && let Some(path) = self.dev.shot.clone()
        {
            let ctx2 = ctx.clone();
            let save = move |img: std::sync::Arc<egui::ColorImage>| {
                let [w, h] = img.size;
                let bytes: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
                image::save_buffer(&path, &bytes, w as u32, h as u32, image::ColorType::Rgba8).expect("write screenshot");
                ctx2.send_viewport_cmd(egui::ViewportCommand::Close);
            };
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(save)));
        }
    }
}
