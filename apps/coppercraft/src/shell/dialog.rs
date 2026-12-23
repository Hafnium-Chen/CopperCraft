//! Native file and message dialogs, and opening a file in another program, with a stand-in for
//! automated runs. Tests and headless runs (`recovery::automated`) must never pop a window or
//! launch a program, so there:
//! - a folder or save dialog answers with a fresh folder under the system temp folder,
//! - an open dialog answers "cancelled" (there is no file to pick),
//! - a question answers No, the safe choice,
//! - opening a file in another program is skipped,
//!
//! and each one is noted in a per-thread log (`take_log`) so tests can see what a command asked.
//! The builders mirror rfd's, so a call site only swaps `rfd::FileDialog` for `dialog::FileDialog`.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

pub use rfd::{MessageButtons, MessageDialogResult};

thread_local! {
    static LOG: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// No real dialogs or programs: a test, or a run driven by the COPPERCRAFT_* hooks.
pub fn automated() -> bool {
    cfg!(test) || super::recovery::automated()
}

fn note(line: String) {
    LOG.with(|l| l.borrow_mut().push(line));
}

/// What dialogs and launches this thread asked for since the last call, oldest first.
#[cfg_attr(not(test), allow(dead_code))]
pub fn take_log() -> Vec<String> {
    LOG.with(|l| std::mem::take(&mut *l.borrow_mut()))
}

/// A new empty folder for one automated answer.
fn scratch() -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!("coppercraft-auto-{}", std::process::id())).join(N.fetch_add(1, Ordering::Relaxed).to_string());
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub struct FileDialog {
    inner: rfd::FileDialog,
    title: String,
    name: Option<String>,
    ext: Option<String>,
}

impl FileDialog {
    pub fn new() -> Self {
        Self { inner: rfd::FileDialog::new(), title: String::new(), name: None, ext: None }
    }

    pub fn set_title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self.inner = self.inner.set_title(self.title.clone());
        self
    }

    pub fn add_filter(mut self, name: impl Into<String>, extensions: &[impl ToString]) -> Self {
        if self.ext.is_none() {
            self.ext = extensions.first().map(|e| e.to_string());
        }
        self.inner = self.inner.add_filter(name, extensions);
        self
    }

    pub fn set_file_name(mut self, name: impl Into<String>) -> Self {
        let name = name.into();
        self.name = Some(name.clone());
        self.inner = self.inner.set_file_name(name);
        self
    }

    pub fn set_directory<P: AsRef<Path>>(mut self, dir: P) -> Self {
        self.inner = self.inner.set_directory(dir);
        self
    }

    fn what(&self) -> &str {
        if self.title.is_empty() { "a file" } else { &self.title }
    }

    pub fn pick_file(self) -> Option<PathBuf> {
        if automated() {
            note(format!("open dialog cancelled: {}", self.what()));
            return None;
        }
        self.inner.pick_file()
    }

    pub fn pick_files(self) -> Option<Vec<PathBuf>> {
        if automated() {
            note(format!("open dialog cancelled: {}", self.what()));
            return None;
        }
        self.inner.pick_files()
    }

    pub fn pick_folder(self) -> Option<PathBuf> {
        if automated() {
            let dir = scratch();
            note(format!("folder: {} -> {}", self.what(), dir.display()));
            return Some(dir);
        }
        self.inner.pick_folder()
    }

    pub fn pick_folders(self) -> Option<Vec<PathBuf>> {
        self.pick_folder().map(|d| vec![d])
    }

    pub fn save_file(self) -> Option<PathBuf> {
        if automated() {
            let name = self.name.clone().unwrap_or_else(|| format!("untitled.{}", self.ext.as_deref().unwrap_or("txt")));
            let path = scratch().join(name);
            note(format!("save: {} -> {}", self.what(), path.display()));
            return Some(path);
        }
        self.inner.save_file()
    }
}

pub struct MessageDialog {
    inner: rfd::MessageDialog,
    title: String,
}

impl MessageDialog {
    pub fn new() -> Self {
        Self { inner: rfd::MessageDialog::new(), title: String::new() }
    }

    pub fn set_title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self.inner = self.inner.set_title(self.title.clone());
        self
    }

    pub fn set_description(mut self, text: impl Into<String>) -> Self {
        self.inner = self.inner.set_description(text);
        self
    }

    pub fn set_buttons(mut self, buttons: MessageButtons) -> Self {
        self.inner = self.inner.set_buttons(buttons);
        self
    }

    pub fn show(self) -> MessageDialogResult {
        if automated() {
            note(format!("question answered No: {}", self.title));
            return MessageDialogResult::No;
        }
        self.inner.show()
    }
}

/// Open a file or folder in the system's program for it (Finder, the PDF viewer).
pub fn launch(path: &Path) -> std::io::Result<()> {
    if automated() {
        note(format!("would open {}", path.display()));
        return Ok(());
    }
    let program = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    std::process::Command::new(program).arg(path).spawn().map(drop)
}

/// Standard dialog sizes. A dialog opens at its class's size, centred on the main window, and
/// never shrinks to its content: a short list leaves space rather than a tiny window. It stays
/// resizable, and egui keeps the size the user gives it per dialog for the session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    /// Confirmations and one-line prompts.
    Small,
    /// Properties and forms.
    Medium,
    /// Tables and lists: ECO, Footprint Manager, Rules, and the like.
    Large,
}

impl Size {
    /// The opening size, capped at 90% of the window.
    pub fn of(self, ctx: &egui::Context) -> egui::Vec2 {
        let (w, h): (f32, f32) = match self {
            Size::Small => (420.0, 200.0),
            Size::Medium => (640.0, 480.0),
            Size::Large => (1000.0, 680.0),
        };
        let r = ctx.content_rect();
        egui::vec2(w.min(r.width() * 0.9), h.min(r.height() * 0.9))
    }
}

/// A dialog window of a standard size class. Every dialog is built with this (a test checks), so
/// size, centring and resizing are the same everywhere. Dialogs sit on the Foreground layer, so the
/// canvas's floating Active Bar (also Foreground, but older) never paints over one.
pub fn window<'a>(ctx: &egui::Context, title: impl Into<egui::WidgetText>, size: Size) -> egui::Window<'a> {
    let s = size.of(ctx);
    egui::Window::new(title)
        .order(egui::Order::Foreground)
        .fade_in(false)
        .collapsible(false)
        .resizable(true)
        .default_size(s)
        .min_size(s * 0.5)
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center())
}

/// A modal dialog (backdrop and centred frame). Like [`window`] it appears at full opacity from its
/// first frame, so a click that lands while it opens hits the control under it.
pub fn modal(id: egui::Id) -> egui::Modal {
    egui::Modal::new(id).area(egui::Modal::default_area(id).fade_in(false))
}

#[cfg(test)]
mod size_tests {
    /// The only dialogs that may be modals, which shrink to their content: short prompts and
    /// forms, and About. Anything holding a list is a [`super::window`] with a size class.
    const MODALS: [&str; 3] = ["shell/recovery.rs", "shell/new_project.rs", "src/splash.rs"];

    /// Every dialog in the app declares a size class: none builds an egui::Window by hand, and
    /// only those in [`MODALS`] are modals.
    #[test]
    fn every_dialog_declares_a_size_class() {
        fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    out.push(p);
                }
            }
        }
        let mut files = vec![];
        walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
        let needle = ["Window", "::new("].concat();
        let modal = ["Modal", "::new("].concat();
        let ours = ["dialog::", "modal("].concat();
        let (mut bare, mut sized) = (vec![], 0);
        for f in &files {
            let text = std::fs::read_to_string(f).unwrap();
            sized += text.matches("dialog::window(").count();
            if f.ends_with("shell/dialog.rs") {
                continue;
            }
            for (i, line) in text.lines().enumerate() {
                if line.contains(&modal) && !line.trim_start().starts_with("//") {
                    bare.push(format!("{}:{} (use dialog::modal)", f.display(), i + 1));
                }
                if line.contains(&ours) && !line.trim_start().starts_with("//") && !MODALS.iter().any(|m| f.ends_with(m)) {
                    bare.push(format!("{}:{} (use dialog::window, or add it to MODALS)", f.display(), i + 1));
                }
                if line.contains(&needle) && !line.trim_start().starts_with("//") {
                    bare.push(format!("{}:{}", f.display(), i + 1));
                }
            }
        }
        assert!(bare.is_empty(), "dialogs without a size class (use dialog::window): {bare:#?}");
        assert!(sized >= 30, "only {sized} dialogs found; the walk missed the sources");
    }

    #[test]
    fn sizes_are_standard_and_capped_by_the_window() {
        use super::Size;
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(2000.0, 1400.0))), ..Default::default() }, |_| {});
        out.textures_delta.clear();
        assert_eq!(Size::Small.of(&ctx), egui::vec2(420.0, 200.0));
        assert_eq!(Size::Large.of(&ctx), egui::vec2(1000.0, 680.0));
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))), ..Default::default() }, |_| {});
        out.textures_delta.clear();
        assert_eq!(Size::Large.of(&ctx), egui::vec2(720.0, 540.0));
    }
}
