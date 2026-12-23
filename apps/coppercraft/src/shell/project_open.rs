//! Opening a project, or importing an Altium one, without freezing the window: the files are read
//! into a new session on a thread of their own while a popup says "Opening <name>…". The project
//! on screen stays as it is until the new one is ready, and Cancel keeps it. A project that is
//! read within [`PATIENCE`] opens in the same frame, with no popup.

use super::Shell;
use super::background::{Job, Poll};
use super::dialog::{Part, Popup, Size, button};
use coppercraft_engine::Session;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;

const PATIENCE: Duration = Duration::from_millis(60);

/// The session a file was read into and what the command that read it said.
pub(super) type Read = Result<(Session, Value), String>;

pub(super) struct ProjectOpen {
    now: Option<Opening>,
    patience: Duration,
}

struct Opening {
    path: PathBuf,
    /// Home > Import Altium Project, which says how it went on the Home page.
    import: bool,
    /// The edit count of the project on screen when the reading began.
    edits: u64,
    job: Job<Read>,
}

impl Default for ProjectOpen {
    fn default() -> Self {
        // Tests look at the opened project straight away, so they wait for it in place.
        Self { now: None, patience: if cfg!(test) { Duration::from_secs(120) } else { PATIENCE } }
    }
}

impl ProjectOpen {
    /// Whether a project is being read (the popup is up and the one on screen may not change).
    pub(super) fn busy(&self) -> bool {
        self.now.is_some()
    }
}

/// An Altium project or document, which is imported.
fn is_altium(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| ["prjpcb", "schdoc", "pcbdoc"].contains(&e.to_ascii_lowercase().as_str()))
}

/// Read a project, a lone document, an Altium design or a command script into a new session.
pub(super) fn read(path: &Path) -> Read {
    let mut s = coppercraft_engine::session();
    if path.extension().is_some_and(|e| e == "json") {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let script: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        s.run_script(&script).map_err(|e| e.to_string())?;
        s.reset_history();
        return Ok((s, Value::Null));
    }
    // File > Save Project As keeps an import.
    let command = if is_altium(path) { "project.import_altium" } else { "project.open" };
    let said = s.run(command, json!({"path": path})).map_err(|e| e.to_string())?;
    Ok((s, said))
}

impl Shell {
    /// Open, saying a failure on the Home page too.
    pub(super) fn open_reporting(&mut self, path: &Path) {
        // A library or a fab preview opens beside the project.
        if super::gerber_doc::is_fab(path) || path.extension().is_some_and(|e| e == coppercraft_parts::cclib::EXT) {
            self.open(path);
        } else {
            self.project_open_start(path, false);
        }
    }

    /// Home > Import Altium Project, once nothing unsaved would be lost.
    pub(super) fn home_import_now(&mut self, path: &Path) {
        self.project_open_start(path, true);
    }

    fn project_open_start(&mut self, path: &Path, import: bool) {
        let from = path.to_path_buf();
        let edits = self.session.edits;
        match Job::start("project-open", move || read(&from)) {
            Ok(job) => match job.wait(self.project_open.patience) {
                Poll::Running => self.project_open.now = Some(Opening { path: path.to_path_buf(), import, edits, job }),
                Poll::Done(read) => self.project_open_done(path, import, read),
                Poll::Died => self.project_open_done(path, import, Err(DIED.into())),
            },
            Err(_) => self.project_open_done(path, import, read(path)),
        }
    }

    /// Once a frame, last: the popup while a project is read, then the project.
    pub(super) fn project_open_frame(&mut self, ctx: &egui::Context) {
        let Some(o) = &self.project_open.now else { return };
        let read = match o.job.poll(ctx) {
            Poll::Running => {
                if popup(ctx, &o.path) {
                    self.project_open.now = None;
                    ctx.request_repaint();
                }
                return;
            }
            Poll::Done(read) => read,
            Poll::Died => Err(DIED.into()),
        };
        let Some(Opening { path, import, edits, .. }) = self.project_open.now.take() else { return };
        ctx.request_repaint();
        // An agent on the control channel can still edit the project on screen: keep its work.
        if read.is_ok() && self.session.dirty && self.session.edits != edits {
            return self.project_open_done(&path, import, Err("the open project was changed meanwhile; save it, then open this one again".into()));
        }
        self.project_open_done(&path, import, read);
    }

    fn project_open_done(&mut self, path: &Path, import: bool, read: Read) {
        if !import {
            self.project_read(path, read);
            if self.home.active {
                self.home.error = self.messages.last().filter(|m| m.starts_with("could not open")).cloned();
            }
            return;
        }
        match read {
            Ok((s, said)) => {
                self.np_use(s, format!("imported {} (File > Save Project As to keep it)", path.display()));
                self.transfer_warnings("Imported", "Import Altium Project", &said);
            }
            Err(e) => self.home.error = Some(format!("Could not import {}: {e}", path.display())),
        }
    }

    /// Show the project read from `path`, or say why it could not be read.
    pub(super) fn project_read(&mut self, path: &Path, read: Read) {
        match read {
            Ok((s, opened)) => {
                self.replace_project_session(s);
                // The document name, as the tab shows it: the .ccprj file, or the project a script builds.
                let name = self.session.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| self.session.project.name.clone());
                // A script that leaves parts open in the part editor names them too.
                let parts: Vec<&str> = self.session.editing.iter().map(|p| p.id.as_str()).collect();
                self.messages.push(if parts.is_empty() { format!("opened {name}") } else { format!("opened {name} with {} in the part editor", parts.join(", ")) });
                self.pn_opened();
                self.offer_recovery(Some(path));
                // A folder opens its .ccprj; Recent lists the file.
                self.home_opened(&coppercraft_model::file::locate(path).unwrap_or_else(|_| path.to_path_buf()));
                // project.open answers with `recovery`; an import does not.
                let (done, source) = if opened.get("recovery").is_some() { ("Opened", "Open Project") } else { ("Imported", "Import Altium Project") };
                self.transfer_warnings(done, source, &opened);
            }
            Err(e) => {
                self.messages.push(format!("could not open {}: {e}", path.display()));
                if self.docs.is_empty() {
                    self.new_project();
                }
                // Opening an Altium design is an import.
                if is_altium(path) {
                    self.transfer_failed("Import Altium Project", &e);
                }
            }
        }
    }
}

const DIED: &str = "reading it stopped unexpectedly";

/// "Opening <name>…" over the window, so nothing behind it can be used; true on Cancel.
fn popup(ctx: &egui::Context, path: &Path) -> bool {
    let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
    let (title, doing) = if is_altium(path) { ("Import Altium Project", "Importing") } else { ("Open Project", "Opening") };
    let mut cancel = false;
    let shown = Popup { id: "project_open", title, subtitle: "", size: Size::Small }.show_modal(ctx, |ui, part| match part {
        Part::Body => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.add(egui::Label::new(format!("{doing} {name}…")).wrap());
            });
        }
        Part::Buttons => cancel |= button(ui, "Cancel").clicked(),
        Part::Status => {}
    });
    // A click beside the popup is not an answer: only Cancel, Esc and the close button stop it.
    let beside = ctx.input(|i| i.pointer.any_click() && i.pointer.interact_pos().is_some_and(|p| !shown.rect.contains(p)));
    cancel || (shown.close && !beside)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shell() -> (egui::Context, Shell) {
        let ctx = egui::Context::default();
        let mut shell = Shell::new(&ctx, None);
        shell.project_open.patience = Duration::ZERO;
        (ctx, shell)
    }

    /// A script that builds a project called `name`, in a folder of its own.
    fn script(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cc-project-open-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("{name}.json"));
        std::fs::write(&path, json!([{"command": "project.new", "params": {"name": name}}, {"command": "sch.sheet.add", "params": {"name": "Main"}}]).to_string()).unwrap();
        path
    }

    /// Draw frames until nothing is being opened.
    fn finish(ctx: &egui::Context, shell: &mut Shell) {
        let start = std::time::Instant::now();
        while shell.project_open.busy() {
            assert!(start.elapsed().as_secs() < 60, "the project never opened");
            ctx.run_ui(egui::RawInput::default(), |ui| shell.project_open_frame(ui.ctx())).textures_delta.clear();
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn a_project_opens_in_the_background_and_the_old_one_stays_until_it_is_read() {
        let (ctx, mut shell) = shell();
        let before = shell.session.project.name.clone();
        shell.open_reporting(&script("Later"));
        // With no patience the reading is (nearly) always still going; either way nothing blocked.
        if shell.project_open.busy() {
            assert_eq!(shell.session.project.name, before);
            let sheets = shell.session.project.sheets.len();
            shell.dispatch("app.new.schematic");
            assert_eq!(shell.session.project.sheets.len(), sheets, "a shortcut cannot change the project that is going away");
        }
        finish(&ctx, &mut shell);
        assert_eq!(shell.session.project.name, "Later");
    }

    /// A job that has not answered, so the test decides what happens first.
    fn held(shell: &mut Shell, name: &str) -> std::sync::mpsc::Sender<()> {
        let (go, gate) = std::sync::mpsc::channel::<()>();
        let path = script(name);
        let from = path.clone();
        let job = Job::start("test", move || {
            let _ = gate.recv();
            read(&from)
        })
        .unwrap();
        shell.project_open.now = Some(Opening { path, import: false, edits: shell.session.edits, job });
        go
    }

    #[test]
    fn work_done_while_a_project_opens_is_not_lost() {
        let (ctx, mut shell) = shell();
        let before = shell.session.project.name.clone();
        let go = held(&mut shell, "Other");
        shell.session.run("sch.sheet.add", json!({"name": "FromAnAgent"})).unwrap();
        go.send(()).unwrap();
        finish(&ctx, &mut shell);
        assert_eq!(shell.session.project.name, before);
        assert!(shell.session.project.sheets.iter().any(|s| s.name == "FromAnAgent"));
        assert!(shell.messages.last().is_some_and(|m| m.contains("changed meanwhile")));
    }

    #[test]
    fn esc_keeps_the_open_project_and_a_click_beside_the_popup_does_nothing() {
        let (ctx, mut shell) = shell();
        let before = shell.session.project.name.clone();
        let _go = held(&mut shell, "Unwanted");
        let screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0)));
        let mut frame = |shell: &mut Shell, events: Vec<egui::Event>| {
            ctx.run_ui(egui::RawInput { screen_rect, events, ..Default::default() }, |ui| shell.project_open_frame(ui.ctx())).textures_delta.clear();
        };
        let pos = egui::pos2(5.0, 5.0);
        let press = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        frame(&mut shell, vec![]);
        frame(&mut shell, vec![egui::Event::PointerMoved(pos), press(true)]);
        frame(&mut shell, vec![press(false)]);
        frame(&mut shell, vec![]);
        assert!(shell.project_open.busy(), "a click beside the popup is not Cancel");
        let esc = egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() };
        frame(&mut shell, vec![esc]);
        assert!(!shell.project_open.busy());
        assert_eq!(shell.session.project.name, before);
    }

    #[test]
    fn a_file_that_is_not_there_is_refused_and_the_project_stays() {
        let (ctx, mut shell) = shell();
        let before = shell.session.project.name.clone();
        shell.open_reporting(Path::new("/nowhere/none.ccprj"));
        finish(&ctx, &mut shell);
        assert_eq!(shell.session.project.name, before);
        assert!(shell.messages.last().is_some_and(|m| m.starts_with("could not open")));
    }
}
