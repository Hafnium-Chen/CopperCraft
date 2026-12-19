//! Dev hook for agents and CI: `COPPERFORGE_SHOT=out.png` saves one screenshot after a few frames
//! and exits; `COPPERFORGE_DOC=1` picks the document, `COPPERFORGE_KEYS="P"` types keys first
//! (comma separated strokes, e.g. "P,W" or "Ctrl+Q"). The control channel replaces this later.

use super::Shell;

#[derive(Default)]
pub struct Dev {
    shot: Option<String>,
    keys: Vec<String>,
    pub frame: u32,
}

impl Dev {
    pub fn from_env() -> Self {
        let keys = std::env::var("COPPERFORGE_KEYS").map(|k| k.split(',').map(str::to_string).collect()).unwrap_or_default();
        Self { shot: std::env::var("COPPERFORGE_SHOT").ok(), keys, frame: 0 }
    }
}

impl Shell {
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
