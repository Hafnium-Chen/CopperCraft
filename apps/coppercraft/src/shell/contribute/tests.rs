use super::*;
use coppercraft_parts::{Part as LibPart, cclib};
use egui::{Event, Key, Rect, Shape};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

fn sh(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-C"]).arg(dir).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap().trim_end().to_string()
}

fn part(id: &str) -> LibPart {
    let mut p = coppercraft_parts::starter().iter().find(|p| p.id == "RES-0603").unwrap().clone();
    (p.id, p.mpn, p.datasheet, p.verified) = (id.into(), format!("{id}-9"), "https://example.com/ds.pdf".into(), None);
    p
}

/// A part of the library, drawn otherwise than those of the project.
fn team(id: &str) -> LibPart {
    let mut p = part(id);
    p.symbol.pins[0].name = "T".into();
    p.footprint.name = "R_TEAM".into();
    p
}

/// A saved project with AMP, REG and BARE (which has no footprint), and `team`, a git library
/// made for the test that has TEAM-R.
pub(in crate::shell) struct Bench { pub(in crate::shell) s: Shell, ctx: egui::Context, dir: PathBuf }

impl Drop for Bench {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.dir); }
}

impl Bench {
    pub(in crate::shell) fn new(name: &str, shared: bool) -> Bench {
        let dir = std::env::temp_dir().join(format!("coppercraft-contribwin-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let bare = dir.join("team.git");
        std::fs::create_dir_all(&bare).unwrap();
        sh(&bare, &["init", "-q", "--bare", "-b", "main"]);
        sh(&dir, &["clone", "-q", "team.git", "work"]);
        cclib::save(&dir.join("work/parts.cclib"), &[team("TEAM-R")]).unwrap();
        for args in [&["add", "."][..], &["commit", "-q", "-m", "start"], &["push", "-q", "origin", "HEAD:main"]] { sh(&dir.join("work"), args); }
        cclib::write(&dir.join("kestrel.cclib"), &[part("AMP"), part("REG"), LibPart { footprint: Default::default(), ..part("BARE") }], &[]).unwrap();
        let ctx = egui::Context::default();
        let mut s = Shell::new(&ctx, None);
        s.session.cache = dir.join("cache");
        s.session.run("sch.sheet.add", json!({"name": "Main"})).unwrap();
        s.session.run("project.save", json!({"path": dir.join("kestrel.ccprj")})).unwrap();
        if shared {
            s.session.run("library.add", json!({"name": "team", "url": bare, "path": "parts.cclib"})).unwrap();
            for (k, v) in [("user.name", "Test Sender"), ("user.email", "sender@example.com"), ("commit.gpgSign", "false")] { sh(&s.session.cache.join("team"), &["config", k, v]); }
        }
        Bench { s, ctx, dir }
    }

    fn frame(&mut self, events: Vec<Event>) -> Vec<String> {
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1500.0, 950.0))), focused: true, events, ..Default::default() };
        let mut out = self.ctx.clone().run_ui(input, |ui| {
            self.s.jobs_frame(ui.ctx());
            self.s.contribute_window(ui.ctx());
        });
        out.textures_delta.clear();
        out.shapes.iter().filter_map(|x| if let Shape::Text(t) = &x.shape { Some(t.galley.job.text.clone()) } else { None }).collect()
    }

    /// Frames until nothing works in the background, and the words on the last.
    fn settle(&mut self) -> Vec<String> {
        let began = Instant::now();
        let mut quiet = 0;
        loop {
            let texts = self.frame(vec![]);
            let busy = self.s.job_writing() || self.s.align.contribute.as_ref().is_some_and(|c| c.job.is_some());
            quiet = if busy { 0 } else { quiet + 1 };
            if quiet > 2 { return texts }
            assert!(began.elapsed() < Duration::from_secs(30), "it never ends");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn open(&mut self, ids: &[&str]) -> Vec<String> {
        self.s.contribute_open(ids.iter().map(ToString::to_string).collect());
        self.settle()
    }

    fn act(&mut self, act: Act) -> Vec<String> {
        self.s.contribute_act(act);
        self.settle()
    }

    fn ready(&self) -> bool {
        self.s.align.contribute.as_ref().expect("the window is open").ready()
    }

    fn enter(&mut self) -> Vec<String> {
        let key = |pressed| Event::Key { key: Key::Enter, physical_key: None, pressed, repeat: false, modifiers: Default::default() };
        self.frame(vec![key(true)]);
        self.frame(vec![key(false)]);
        self.settle()
    }

    /// Point `team` at a place nobody on this computer agreed to, which a project can do: it has
    /// what the library had.
    pub(in crate::shell) fn move_library(&mut self) -> String {
        let to = self.dir.join("elsewhere.git");
        std::fs::rename(self.dir.join("team.git"), &to).unwrap();
        let at = to.to_string_lossy().into_owned();
        self.s.session.project.libraries[0].url.clone_from(&at);
        at
    }

    pub(in crate::shell) fn log(&self) -> String {
        sh(&self.dir.join("team.git"), &["log", "--format=%an <%ae> %s", "main"])
    }
}

fn says(texts: &[String], what: &str) {
    assert!(texts.iter().any(|t| t.contains(what)), "no {what:?} in {texts:?}");
}

#[test]
fn a_finished_part_is_sent_with_enter() {
    let mut b = Bench::new("send", true);
    let texts = b.open(&["AMP"]);
    for what in ["CopperCraft parts", "Soon", "team", "2 pins", "every pin has a pad", "has a link", "not yet", "Check Now...", "no part with this number", "Sent as not verified", "Test Sender <sender@example.com>", "main", "Add AMP", "team.git", "AMP-9", "https://example.com/ds.pdf", "Name of a pad", "1   2"] {
        says(&texts, what);
    }
    assert!(b.ready());
    let project = serde_json::to_string(&b.s.session.project.libraries).unwrap();
    b.enter();
    assert!(b.s.align.contribute.is_none(), "it closes");
    assert_eq!(b.s.notice, "Sent AMP to team");
    assert!(b.log().starts_with("Test Sender <sender@example.com> Add AMP\n"), "{}", b.log());
    let sent = sh(&b.dir.join("team.git"), &["show", "main:parts.cclib"]);
    assert!(sent.contains("AMP-9") && !sent.to_lowercase().contains("kestrel"));
    assert_eq!(serde_json::to_string(&b.s.session.project.libraries).unwrap(), project);
    // Again: the library has it.
    says(&b.open(&["AMP"]), "nothing to send");
    assert!(!b.ready());
}

#[test]
fn the_preview_shows_the_texts_and_what_stays() {
    let mut b = Bench::new("preview", true);
    b.open(&["AMP", "REG"]);
    assert!(b.ready());
    let texts = b.act(Act::Preview);
    for what in ["AMP-9", "https://example.com/ds.pdf", "Text on its footprint", "with 2 pins and 2 pads"] { says(&texts, what) }
    says(&b.act(Act::Preview), "every pin has a pad");
}

#[test]
fn a_part_with_no_footprint_is_not_sent_and_offers_to_choose_one() {
    let mut b = Bench::new("bare", true);
    let before = b.log();
    says(&b.open(&["BARE"]), "none yet");
    assert!(!b.ready());
    b.enter();
    assert!(b.s.align.contribute.is_some());
    // The chooser takes the window's place, and the window is there again after it.
    b.act(Act::ChooseFootprint("BARE".into()));
    assert!(b.s.align.footprint.is_some());
    assert!(b.frame(vec![]).is_empty());
    b.s.align.footprint = None;
    says(&b.settle(), "none yet");
    // One of several stops them all, by name.
    let texts = b.open(&["AMP", "BARE"]);
    says(&texts, "BARE");
    says(&texts, "Choose Footprint...");
    assert!(!b.ready());
    assert_eq!(b.log(), before);
}

#[test]
fn a_send_that_fails_says_why_and_stays_open() {
    let mut b = Bench::new("offline", true);
    b.open(&["AMP"]);
    std::fs::rename(b.dir.join("team.git"), b.dir.join("away.git")).unwrap();
    says(&b.enter(), "nothing was sent");
    assert!(b.s.align.contribute.is_some() && !b.ready());
    says(&b.frame(vec![]), "cannot be reached");
    std::fs::rename(b.dir.join("away.git"), b.dir.join("team.git")).unwrap();
    says(&b.settle(), "Try Again");
    b.act(Act::Again);
    b.enter();
    assert!(b.s.align.contribute.is_none(), "and it can be sent again");
}

/// Enter sends what is on screen. When the library moved on since, it is shown anew first.
#[test]
fn only_what_the_window_shows_is_sent() {
    let mut b = Bench::new("shown", true);
    b.open(&["AMP"]);
    let work = b.dir.join("work");
    cclib::save(&work.join("parts.cclib"), &[team("TEAM-R"), team("TEAM-S")]).unwrap();
    for args in [&["add", "."][..], &["commit", "-q", "-m", "theirs"], &["push", "-q", "origin", "HEAD:main"]] { sh(&work, args); }
    says(&b.enter(), "check again");
    assert!(b.log().starts_with("t <t@example.com> theirs"));
    b.enter();
    assert!(b.log().contains("Add AMP") && b.s.align.contribute.is_none());
}

#[test]
fn a_project_with_no_git_library_offers_to_add_one() {
    let mut b = Bench::new("none", false);
    let texts = b.open(&["AMP"]);
    says(&texts, "no shared git library yet");
    says(&texts, "Add Git Library...");
    assert!(!b.ready());
}

/// The project names the address, so the first check of a new one waits for a yes.
#[test]
fn a_new_address_is_asked_about_in_the_window_before_anything_goes_there() {
    let mut b = Bench::new("address", true);
    let at = b.move_library();
    let texts = b.open(&["AMP"]);
    for what in ["Is this address right?", "Use This Address", at.as_str()] { says(&texts, what) }
    assert!(!b.ready() && !texts.iter().any(|t| t == "Preview" || t == "What is sent" || t == "Ready to share?"), "{texts:?}");
    b.enter();
    assert!(b.s.align.contribute.is_some(), "Enter does not say yes");
    says(&b.act(Act::Approve(at)), "Ready to share?");
    assert!(b.ready());
    // It is not asked again on this computer.
    says(&b.open(&["AMP"]), "Ready to share?");
}

/// Add/Remove Library asks the same before it fetches.
#[test]
fn a_new_address_is_asked_about_before_a_library_is_updated() {
    let mut b = Bench::new("updateaddress", true);
    let at = b.move_library();
    sh(&b.s.session.cache.join("team"), &["remote", "set-url", "origin", &at]);
    b.s.pn.libs_open = true;
    b.s.libs_run("library.update", json!({"name": "team"}));
    let known = |b: &Bench| address(&b.s.session, "team").unwrap().1;
    let mut window = |b: &mut Bench| {
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1500.0, 950.0))), ..Default::default() };
        let out = b.ctx.clone().run_ui(input, |ui| b.s.libs_window(ui.ctx()));
        out.shapes.iter().filter_map(|x| if let Shape::Text(t) = &x.shape { Some(t.galley.job.text.clone()) } else { None }).collect::<Vec<_>>()
    };
    window(&mut b);
    let texts = window(&mut b);
    for what in ["Is this address right?", "Use This Address", at.as_str()] { says(&texts, what) }
    assert!(!known(&b) && !texts.iter().any(|t| t.contains("up_to_date")), "{texts:?}");
    b.s.libs_run("library.update", json!({"name": "team", "approve_address": at}));
    let texts = window(&mut b);
    says(&texts, "up_to_date");
    assert!(known(&b) && !texts.iter().any(|t| t == "Is this address right?"), "{texts:?}");
}

#[test]
fn a_text_that_may_be_a_price_has_a_note_beside_it() {
    let mut b = Bench::new("doubt", true);
    b.s.session.library.parts.iter_mut().find(|p| p.id == "AMP").unwrap().description = "AUD 1 / AUD 2".into();
    says(&b.open(&["AMP"]), "\"AUD 1 / AUD 2\" may hold a price");
    assert!(b.ready());
}
