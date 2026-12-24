//! Startup splash and Help > About. The app starts as a small borderless window showing a
//! raytraced board render with the logo, version and a status line; the shell loads behind it.
//! After at least three seconds the window gets its frame back, is maximised for the editor and
//! the splash card fades out over the shell. The shell runs behind the card from the moment it
//! exists, so its expensive first frames (font atlas, icons, layout) are done at splash size,
//! and the window is hidden while it grows and shown again only once a frame has been painted
//! at the new size: no stretched splash frame is ever on screen. `COPPERCRAFT_TIMING=1` logs
//! the load and frame times to stderr (and, unlike the other variables, keeps the splash). `COPPERCRAFT_NO_SPLASH=1` and the dev hooks (any other
//! `COPPERCRAFT_*` variable, e.g. `COPPERCRAFT_SHOT`) skip it; `COPPERCRAFT_SHOT_SPLASH=out.png`
//! saves a screenshot of the splash and exits. `COPPERCRAFT_ABOUT=1` opens About at start.
//! Art: assets/brand (logo SVGs, PNG sizes, the render and the scripts that make them).

use crate::shell::Shell;
use egui::text::{LayoutJob, TextFormat};
use egui::{Align2, Color32, FontId, Mesh, Pos2, Rect, Shape, TextureHandle, TextureOptions, Vec2, pos2, vec2};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const RENDER: &[u8] = include_bytes!("../assets/brand/splash_render.png");
const LOGO: &[u8] = include_bytes!("../assets/brand/png/logo-128.png");
const ICON: &[u8] = include_bytes!("../assets/brand/png/logo-256.png");

/// The splash window, the same 16:9 as the render.
const SPLASH: Vec2 = vec2(960.0, 540.0);
/// The editor window size when the splash is skipped, and before maximising.
const MAIN: Vec2 = vec2(1440.0, 900.0);
const MIN_SHOW: Duration = Duration::from_secs(3);
const FADE: f32 = 0.45;
const GOLD: Color32 = Color32::from_rgb(0xD6, 0xAF, 0x5F); // "Craft": the brand mark's gold mid-tone

static ABOUT: AtomicBool = AtomicBool::new(false);

/// Files macOS asks the app to open (Finder double-click, Open With, the Dock icon).
#[cfg(target_os = "macos")]
pub type Inbox = fmv_macos_events::Inbox;
#[cfg(not(target_os = "macos"))]
pub type Inbox = ();

/// Ask for the About box (Help > About); the next frame shows it.
pub fn request_about() {
    ABOUT.store(true, Ordering::Relaxed);
}

/// Whether to show the splash at startup.
pub fn enabled() -> bool {
    if std::env::var_os("COPPERCRAFT_SHOT_SPLASH").is_some() {
        return true;
    }
    // Dev and test hooks (COPPERCRAFT_SHOT, _KEYS, _DOC, ...) and COPPERCRAFT_NO_SPLASH skip it.
    !std::env::vars_os().any(|(k, v)| {
        let k = k.to_string_lossy();
        k.starts_with("COPPERCRAFT_") && k != "COPPERCRAFT_TIMING" && !(k == "COPPERCRAFT_NO_SPLASH" && (v.is_empty() || v == "0"))
    })
}

/// The window icon, from the logo.
pub fn icon() -> egui::IconData {
    let img = image::load_from_memory(ICON).expect("bundled logo").to_rgba8();
    let (width, height) = img.dimensions();
    egui::IconData { rgba: img.into_raw(), width, height }
}

/// The 128 px logo as a texture, for the Home page.
pub fn logo_texture(ctx: &egui::Context) -> TextureHandle {
    let img = image::load_from_memory(LOGO).expect("bundled logo").to_rgba8();
    let opts = TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..TextureOptions::LINEAR };
    ctx.load_texture("home-logo", egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw()), opts)
}

/// The window size of an automated run, the same on every machine so shots and `ui:x,y` clicks
/// line up.
const HEADLESS: Vec2 = vec2(1600.0, 1000.0);

/// `COPPERCRAFT_WINDOW=2560x1440` sets the size of an automated run (logical points), to check how a page lays out.
fn headless_size() -> Vec2 {
    std::env::var("COPPERCRAFT_WINDOW")
        .ok()
        .and_then(|v| v.split_once('x').and_then(|(w, h)| Some(vec2(w.trim().parse().ok()?, h.trim().parse().ok()?))))
        .unwrap_or(HEADLESS)
}

/// An automated run (COPPERCRAFT_SHOT, _SHOT_SPLASH, _CLICKS, _KEYS, _FPS, or COPPERCRAFT_NO_PROMPT
/// other than 0): the window must never be seen or take focus. It opens borderless where
/// [`headless_position`] puts it (a hidden window is never painted, so it could not take a
/// screenshot), does not activate, and on macOS the app is an accessory: no Dock icon, no menu
/// bar, never frontmost.
pub fn headless() -> bool {
    let set = |k: &str| std::env::var_os(k).is_some_and(|v| !v.is_empty());
    std::env::var("COPPERCRAFT_NO_PROMPT").is_ok_and(|v| !v.is_empty() && v != "0") || ["COPPERCRAFT_SHOT", "COPPERCRAFT_SHOT_SPLASH", "COPPERCRAFT_CLICKS", "COPPERCRAFT_KEYS", "COPPERCRAFT_FPS"].iter().any(|k| set(k))
}

/// Where an automated run's window goes on `os`: far off screen, except on Linux, where X11
/// never paints an off-screen window and these runs are on a virtual display.
fn headless_position(os: &str) -> [f32; 2] {
    if os == "linux" { [0.0, 0.0] } else { [-20_000.0, -20_000.0] }
}

/// Where eframe keeps the state of the automated run `pid`. Each run has its own: in one they
/// shared, what an earlier run had folded open was open in every later run of the same build.
fn headless_state(pid: u32) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("coppercraft-headless-{pid}")).join("state.ron")
}

/// Window options: a centred borderless splash, or the editor window straight away; an
/// automated run gets an invisible, non-activating window ([`headless`]).
pub fn native_options(splash: bool) -> eframe::NativeOptions {
    if headless() {
        let viewport = egui::ViewportBuilder::default()
            .with_title("CopperCraft")
            .with_inner_size(if splash { SPLASH } else { headless_size() })
            .with_position(headless_position(std::env::consts::OS))
            .with_decorations(false)
            .with_active(false)
            .with_taskbar(false);
        #[cfg(target_os = "macos")]
        let event_loop_builder: Option<eframe::EventLoopBuilderHook> = Some(Box::new(|b: &mut winit::event_loop::EventLoopBuilder<eframe::UserEvent>| {
            use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
            b.with_activation_policy(ActivationPolicy::Accessory).with_default_menu(false).with_activate_ignoring_other_apps(false);
        }));
        #[cfg(not(target_os = "macos"))]
        let event_loop_builder = None;
        // eframe restores window geometry from its storage even with `persist_window` off, and the
        // editor's storage holds the maximised window, which would put the run back on screen at
        // full size (and make every shot a slow 6000 px PNG). A file of its own never holds any.
        let persistence_path = Some(headless_state(std::process::id()));
        return eframe::NativeOptions { viewport, centered: false, persist_window: false, persistence_path, event_loop_builder, ..Default::default() };
    }
    let viewport = egui::ViewportBuilder::default().with_title("CopperCraft").with_icon(icon());
    let viewport = if splash {
        viewport.with_inner_size(SPLASH).with_decorations(false).with_resizable(false).with_window_level(egui::WindowLevel::AlwaysOnTop)
    } else {
        viewport.with_inner_size(MAIN).with_min_inner_size([800.0, 500.0])
    };
    // eframe restores the last window geometry from its storage even with `persist_window` off,
    // which would open the splash full size, so a splash start keeps its state in a folder of
    // its own that never holds window geometry (the editor is maximised after the splash).
    let persistence_path = if splash { eframe::storage_dir("Coppercraft").map(|d| d.join("session")) } else { None };
    eframe::NativeOptions { viewport, centered: splash, persist_window: !splash, persistence_path, ..Default::default() }
}

/// Textures for the splash card.
struct Art {
    render: TextureHandle,
    logo: TextureHandle,
}

impl Art {
    fn load(ctx: &egui::Context) -> Self {
        let tex = |name: &str, bytes: &[u8]| {
            let img = image::load_from_memory(bytes).expect("bundled art").to_rgba8();
            let size = [img.width() as usize, img.height() as usize];
            let opts = TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..TextureOptions::LINEAR };
            ctx.load_texture(name, egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()), opts)
        };
        Self { render: tex("splash-render", RENDER), logo: tex("splash-logo", LOGO) }
    }
}

/// What the card shows besides the art.
struct Card<'a> {
    status: &'a str,
    progress: Option<f32>,
}

/// A rectangle filled with a gradient from `a` to `b`, left to right or top to bottom.
fn gradient(rect: Rect, a: Color32, b: Color32, horizontal: bool) -> Shape {
    let mut m = Mesh::default();
    let (tl, tr, br, bl) = if horizontal { (a, b, b, a) } else { (a, a, b, b) };
    m.colored_vertex(rect.left_top(), tl);
    m.colored_vertex(rect.right_top(), tr);
    m.colored_vertex(rect.right_bottom(), br);
    m.colored_vertex(rect.left_bottom(), bl);
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    Shape::mesh(m)
}

/// Paint the splash card into `rect` (16:9) with `opacity`.
fn paint_card(painter: &egui::Painter, rect: Rect, art: &Art, card: &Card<'_>, opacity: f32) {
    let mut p = painter.clone();
    p.multiply_opacity(opacity);
    let s = rect.width() / SPLASH.x;
    let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
    p.rect_filled(rect, 0.0, Color32::from_rgb(8, 10, 13));
    p.image(art.render.id(), rect, uv, Color32::WHITE);
    // Darken the left for the type and the bottom for the status line.
    let shade = |a: u8| Color32::from_rgba_unmultiplied(6, 7, 10, a);
    let left = Rect::from_min_max(rect.min, pos2(rect.left() + rect.width() * 0.62, rect.bottom()));
    p.add(gradient(left, shade(235), shade(0), true));
    let top = Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + rect.height() * 0.4));
    p.add(gradient(top, shade(150), shade(0), false));
    let bottom = Rect::from_min_max(pos2(rect.left(), rect.bottom() - rect.height() * 0.28), rect.max);
    p.add(gradient(bottom, shade(0), shade(210), false));

    // Logo and wordmark.
    let pad = 44.0 * s;
    let logo = Rect::from_min_size(rect.min + vec2(pad, pad), Vec2::splat(64.0 * s));
    p.image(art.logo.id(), logo, uv, Color32::WHITE);
    let font = FontId::proportional(40.0 * s);
    let mut job = LayoutJob::default();
    job.append("Copper", 0.0, TextFormat::simple(font.clone(), Color32::from_rgb(0xEE, 0xF0, 0xF4)));
    job.append("Craft", 0.0, TextFormat::simple(font, GOLD));
    let word = p.layout_job(job);
    let word_at = pos2(logo.right() + 18.0 * s, logo.center().y - word.size().y / 2.0);
    p.galley(word_at, word, Color32::WHITE);
    let dim = Color32::from_rgb(0xA9, 0xB0, 0xBB);
    let x = logo.left();
    let mut y = logo.bottom() + 26.0 * s;
    p.text(pos2(x, y), Align2::LEFT_TOP, "Schematic capture and PCB design", FontId::proportional(17.0 * s), dim);
    y += 28.0 * s;
    p.text(pos2(x, y), Align2::LEFT_TOP, format!("Version {}", crate::version_label()), FontId::proportional(13.0 * s), dim.gamma_multiply(0.8));

    if let Some(built_at) = crate::build_time_label() {
        y += 20.0 * s;
        p.text(pos2(x, y), Align2::LEFT_TOP, built_at, FontId::proportional(13.0 * s), dim);
    }

    // Status and copyright along the bottom.
    let base = rect.bottom() - 30.0 * s;
    p.text(pos2(x, base), Align2::LEFT_BOTTOM, card.status, FontId::proportional(13.0 * s), Color32::from_rgb(0xD6, 0xDA, 0xE1));
    p.text(pos2(rect.right() - pad, base), Align2::RIGHT_BOTTOM, "\u{a9} CopperCraft contributors", FontId::proportional(11.5 * s), dim.gamma_multiply(0.75));
    if let Some(f) = card.progress {
        let track = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 3.0 * s), rect.max);
        p.rect_filled(track, 0.0, Color32::from_white_alpha(14));
        let done = Rect::from_min_max(track.min, pos2(track.left() + track.width() * f.clamp(0.0, 1.0), track.bottom()));
        p.add(gradient(done, Color32::from_rgb(0xB8, 0x5A, 0x2A), Color32::from_rgb(0xFF, 0xBE, 0x88), true));
    }
    p.rect_stroke(rect, 0.0, (1.0, Color32::from_white_alpha(20)), egui::StrokeKind::Inside);
}

/// `COPPERCRAFT_TIMING=1`: print startup timings to stderr.
fn timing() -> bool {
    std::env::var_os("COPPERCRAFT_TIMING").is_some_and(|v| !v.is_empty() && v != "0")
}

/// Give up waiting for the grown window's first frame after this long and show it anyway.
const GROW_TIMEOUT: Duration = Duration::from_millis(1500);

enum Phase {
    Splash,
    /// Hidden while it grows: since when, and how many frames the shell has painted at a size
    /// other than the splash's.
    Growing(Instant, u32),
    Fading(Instant),
    Done,
}

/// The app: the splash first, then the shell.
pub struct Boot {
    shell: Option<Shell>,
    open: Option<PathBuf>,
    art: Option<Art>,
    phase: Phase,
    start: Instant,
    status: String,
    frame: u32,
    /// Frames the shell has run (the first are the slow ones).
    shell_frames: u32,
    /// COPPERCRAFT_TIMING logs the first fading frame only.
    fade_log: bool,
    shot: Option<String>,
    about: bool,
    inbox: Inbox,
}

/// The shell with `open`, or at the Home page (scripted runs get an empty project to draw in).
fn start(ctx: &egui::Context, open: Option<PathBuf>) -> Shell {
    let home = open.is_none() && crate::shell::starts_at_home();
    let mut shell = Shell::new(ctx, open);
    if home {
        shell.start_at_home();
    }
    shell
}

impl Boot {
    pub fn new(ctx: &egui::Context, open: Option<PathBuf>, splash: bool, inbox: Inbox) -> Self {
        #[cfg(target_os = "macos")]
        {
            let ctx = ctx.clone();
            inbox.set_wake(move || ctx.request_repaint());
        }
        if headless() {
            // One invisible window: nothing may leave it (shell/popout.rs).
            ctx.set_embed_viewports(true);
        }
        let about = std::env::var_os("COPPERCRAFT_ABOUT").is_some();
        let mut boot = Self {
            shell: None,
            open,
            art: None,
            phase: Phase::Done,
            start: Instant::now(),
            status: "Loading menus, keymaps and libraries...".into(),
            frame: 0,
            shell_frames: 0,
            fade_log: true,
            shot: std::env::var("COPPERCRAFT_SHOT_SPLASH").ok(),
            about,
            inbox,
        };
        if splash {
            solidcraft_theme::apply(ctx);
            boot.art = Some(Art::load(ctx));
            boot.phase = Phase::Splash;
        } else {
            boot.shell = Some(start(ctx, boot.open.take()));
        }
        boot
    }

    /// Run the shell for one frame, timing it under COPPERCRAFT_TIMING.
    fn shell_frame(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame, what: &str) {
        let Some(shell) = &mut self.shell else { return };
        let t = Instant::now();
        eframe::App::ui(shell, ui, frame);
        self.shell_frames += 1;
        if timing() && (self.shell_frames <= 3 || what.ends_with("hidden") || (what == "fading" && std::mem::take(&mut self.fade_log))) {
            let size = ui.ctx().content_rect().size();
            eprintln!("COPPERCRAFT_TIMING: shell frame {} ({what}, {:.0}x{:.0}): {:.1} ms", self.shell_frames, size.x, size.y, t.elapsed().as_secs_f64() * 1e3);
        }
    }

    fn splash_frame(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.frame += 1;
        ctx.request_repaint();
        let elapsed = self.start.elapsed();
        // Warm the shell up behind the card, so its first frames are not paid after the grow.
        self.shell_frame(ui, frame, "warm-up");
        if let Some(art) = &self.art {
            let progress = (elapsed.as_secs_f32() / MIN_SHOW.as_secs_f32()).min(if self.shell.is_some() { 1.0 } else { 0.6 });
            let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("splash-card")));
            paint_card(&painter, ctx.content_rect(), art, &Card { status: &self.status, progress: Some(progress) }, 1.0);
        }
        // Build the shell once the first status line is on screen; it blocks this frame.
        if self.shell.is_none() && self.frame >= 3 {
            let what = match &self.open {
                Some(p) => format!("Opening {}...", p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
                None => "Starting...".into(),
            };
            let t = Instant::now();
            self.shell = Some(start(&ctx, self.open.take()));
            if timing() {
                eprintln!("COPPERCRAFT_TIMING: Shell::new {:.1} ms, {:.0} ms after start", t.elapsed().as_secs_f64() * 1e3, self.start.elapsed().as_secs_f64() * 1e3);
            }
            self.status = what;
        } else if self.shell.is_some() && elapsed + Duration::from_millis(600) >= MIN_SHOW {
            self.status = "Ready".into();
        }
        if self.frame == 12
            && let Some(path) = self.shot.take()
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
        if self.shell.is_some() && elapsed >= MIN_SHOW && self.shot.is_none() && self.frame > 12 {
            if headless() {
                // Stay borderless and off screen: no frame, no maximise, no focus, never hidden
                // (a hidden window would not paint the shots).
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(headless_size()));
                self.phase = Phase::Fading(Instant::now());
            } else {
                Self::grow(&ctx);
                self.phase = Phase::Growing(Instant::now(), 0);
            }
        }
    }

    /// Hide the window, give it its frame back and maximise it for the editor. It is shown
    /// again by [`Self::growing_frame`] once the shell has painted at the new size.
    fn grow(ctx: &egui::Context) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(egui::WindowLevel::Normal));
        ctx.send_viewport_cmd(egui::ViewportCommand::Decorations(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Resizable(true));
        // On X11 a window that opened with a fixed size keeps that size as its maximum when it becomes resizable.
        ctx.send_viewport_cmd(egui::ViewportCommand::MaxInnerSize(Vec2::INFINITY));
        ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(vec2(800.0, 500.0)));
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(MAIN));
        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
    }

    /// While hidden and growing: paint the shell, and once it has painted twice at the new size
    /// (maximised, or the size has settled) show the window. A frame already sits in the surface
    /// at that size, so the first thing on screen is the editor, never a stretched splash.
    fn growing_frame(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame, since: Instant, painted: u32) {
        let ctx = ui.ctx().clone();
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
        ctx.request_repaint();
        let size = ctx.content_rect().size();
        let grown = (size - SPLASH).length() > 2.0;
        self.shell_frame(ui, frame, if grown { "grown, hidden" } else { "growing, hidden" });
        let painted = painted + grown as u32;
        let maximised = ctx.input(|i| i.viewport().maximized) == Some(true);
        let settled = painted >= 2 && (maximised || since.elapsed() > Duration::from_millis(400));
        let late = since.elapsed() > GROW_TIMEOUT;
        if settled || late {
            if timing() {
                eprintln!("COPPERCRAFT_TIMING: hidden {:.0} ms while growing to {:.0}x{:.0} (maximised {maximised}, {})", since.elapsed().as_secs_f64() * 1e3, size.x, size.y, if late { "timed out" } else { "painted" });
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            if !maximised {
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            self.phase = Phase::Fading(Instant::now());
        } else {
            self.phase = Phase::Growing(since, painted);
        }
    }

    /// Open what Finder sent (before the shell exists, it opens with it), and quit when asked.
    #[cfg(target_os = "macos")]
    fn apple_events(&mut self, ctx: &egui::Context) {
        for event in self.inbox.drain() {
            match event {
                fmv_macos_events::Event::Open(paths) => {
                    for p in paths {
                        match &mut self.shell {
                            Some(shell) => shell.open_from_os(ctx, &p),
                            None => self.open = Some(p),
                        }
                    }
                }
                fmv_macos_events::Event::Quit => match &mut self.shell {
                    Some(shell) => shell.quit_from_os(ctx),
                    None => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                },
                _ => {}
            }
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn apple_events(&mut self, _ctx: &egui::Context) {}

    fn about_box(&mut self, ctx: &egui::Context) {
        if ABOUT.swap(false, Ordering::Relaxed) {
            self.about = true;
        }
        if !self.about {
            return;
        }
        let art = self.art.get_or_insert_with(|| Art::load(ctx));
        use crate::shell::dialog::{main_button, Part, Popup, Size};
        let mut ok = false;
        let shown = Popup { id: "about", title: "About CopperCraft", subtitle: "", size: Size::Medium }.show_modal(ctx, |ui, part| match part {
            Part::Body => {
                let w = ui.available_width().min(SPLASH.x);
                let (rect, _) = ui.allocate_exact_size(vec2(w, w * SPLASH.y / SPLASH.x), egui::Sense::hover());
                paint_card(ui.painter(), rect, art, &Card { status: "", progress: None }, 1.0);
            }
            Part::Buttons => ok = main_button(ui, "Close", true).clicked(),
            Part::Status => {
                ui.label("Free and open source, GPL-3.0-or-later.");
            }
        });
        if ok || shown.enter || shown.close {
            self.about = false;
        }
    }
}

impl eframe::App for Boot {
    fn persist_egui_memory(&self) -> bool {
        !headless()
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.apple_events(ctx);
        if let Phase::Growing(since, _) = self.phase {
            // Hidden while it grows: eframe runs only this unless asked to paint anyway.
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
            ctx.request_repaint();
            if since.elapsed() > GROW_TIMEOUT + Duration::from_millis(500) {
                // The hidden window never painted: show it anyway rather than stay invisible.
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                self.phase = Phase::Fading(Instant::now());
            }
        }
        if let Some(shell) = &mut self.shell {
            shell.dev_logic(ctx);
            shell.background(ctx);
        } else if headless() {
            // Still loading: keep a hidden headless window's ui running so the splash finishes.
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
            ctx.request_repaint();
        }
    }

    #[cfg(target_os = "windows")]
    fn on_exit(&mut self) {
        if let Some(shell) = &mut self.shell {
            shell.install_update();
        }
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        // The shell runs behind the splash card: clicks and keys there are not for it.
        if matches!(self.phase, Phase::Splash | Phase::Growing(..)) {
            raw.events.clear();
        }
        if let Some(shell) = &mut self.shell {
            shell.raw_input_hook(ctx, raw);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        match self.phase {
            Phase::Splash => return self.splash_frame(ui, frame),
            Phase::Growing(since, painted) => return self.growing_frame(ui, frame, since, painted),
            Phase::Fading(t) => {
                let f = t.elapsed().as_secs_f32() / FADE;
                if f >= 1.0 {
                    self.phase = Phase::Done;
                }
                self.shell_frame(ui, frame, "fading");
                let ctx = ui.ctx().clone();
                if let Some(art) = &self.art {
                    let rect = Rect::from_center_size(ctx.content_rect().center(), SPLASH);
                    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("splash-fade")));
                    let ease = 1.0 - (1.0 - f.min(1.0)).powi(2);
                    paint_card(&painter, rect, art, &Card { status: "Ready", progress: Some(1.0) }, 1.0 - ease);
                }
                ctx.request_repaint();
            }
            Phase::Done => {
                if self.shell_frames < 3 {
                    // A start without the splash: its first frames, for COPPERCRAFT_TIMING.
                    self.shell_frame(ui, frame, "first");
                } else if let Some(shell) = &mut self.shell {
                    shell.ui(ui, frame);
                }
            }
        }
        let ctx = ui.ctx().clone();
        self.about_box(&ctx);
    }
}

#[cfg(test)]
mod position_tests {
    use super::{headless_position, headless_state};

    #[test]
    fn automated_runs_do_not_share_what_is_folded_open() {
        assert_ne!(headless_state(1), headless_state(2));
    }

    #[test]
    fn automated_runs_stay_off_screen_except_on_linux() {
        assert_eq!(headless_position("linux"), [0.0, 0.0]);
        for os in ["macos", "windows"] {
            assert!(headless_position(os).iter().all(|v| *v <= -20_000.0), "{os}");
        }
    }
}
