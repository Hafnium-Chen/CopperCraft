//! Updates on Windows (#841): check at start and every hour, download in the background, and install
//! after the window has closed, so after any question about unsaved work. Nothing is said when a check
//! fails unless the user asked for it.

use super::super::{Shell, jobs::Job, prefs};
use super::Kind;
use coppercraft_update::{Channel, Installer, State, fetch};
use egui::ViewportCommand;
use std::time::{Duration, Instant, SystemTime};

const EVERY: Duration = Duration::from_secs(3600);

#[derive(Default)]
pub struct Platform {
    job: Option<(Channel, Job<Result<Option<Installer>, String>>)>,
    checked: Option<Instant>,
    ready: Option<(Channel, Installer)>,
    asked: bool,
    /// What the last check came to, and when one last reached the feed.
    state: State,
    reached: Option<SystemTime>,
    /// Open the new version once it is installed.
    reopen: bool,
}

impl Shell {
    /// Help > Check for Updates.
    pub(in super::super) fn ask_for_updates(&mut self) {
        if channel().is_none() {
            return self.messages.push("this copy does not update itself: install CopperCraft with its installer".into());
        }
        self.updates.platform.asked = true;
        self.updates.platform.checked = None;
        self.messages.push("checking for updates".into());
    }

    /// Once a frame.
    pub(in super::super) fn updates_frame(&mut self, ctx: &egui::Context) {
        let Some(channel) = channel() else { return };
        let u = &mut self.updates.platform;
        // What another channel offered is no longer wanted.
        u.job.take_if(|(c, _)| *c != channel);
        if u.ready.take_if(|(c, _)| *c != channel).is_some() {
            u.checked = None;
        }
        if let Some(done) = u.job.as_mut().and_then(|(_, job)| job.poll_done()) {
            u.job = None;
            let found = done.and_then(|found| found);
            if found.is_ok() {
                u.reached = Some(SystemTime::now());
            }
            let news = match found {
                Ok(Some(installer)) => {
                    let news = format!("{} is ready and installs when you quit", installer.title());
                    u.asked |= u.ready.as_ref().is_none_or(|(_, had)| had.title() != installer.title());
                    u.state = State::Ready(installer.title().trim_start_matches("CopperCraft ").trim_start_matches("Beta ").into());
                    u.ready = Some((channel, installer));
                    news
                }
                Ok(None) => {
                    u.state = State::Current;
                    "this is the newest version".into()
                }
                Err(e) => {
                    u.state = State::Failed(if e.starts_with("could not connect") { "no connection".into() } else { e.clone() });
                    format!("could not check for updates: {e}")
                }
            };
            if std::mem::take(&mut u.asked) {
                self.messages.push(news);
            }
        }
        let u = &mut self.updates.platform;
        let wait = u.checked.map_or(Duration::ZERO, |t| EVERY.saturating_sub(t.elapsed()));
        if wait.is_zero() && u.job.is_none() {
            u.checked = Some(Instant::now());
            u.job = Some((channel, Job::start("Checking for updates", ctx, move |worker| fetch(channel, &|| worker.cancelled()))));
        }
        ctx.request_repaint_after(if wait.is_zero() { EVERY } else { wait });
    }

    pub(super) fn update_kind(&self) -> Kind {
        match Channel::built().zip(channel()) {
            Some((built, followed)) => Kind::Itself { built, followed },
            None => Kind::Never("This copy does not update itself. Install CopperCraft with its installer to get updates."),
        }
    }

    pub(super) fn update_state(&self) -> (State, Option<SystemTime>) {
        let u = &self.updates.platform;
        let state = if u.job.is_some() && u.ready.is_none() { State::Checking } else { u.state.clone() };
        (state, u.reached)
    }

    /// Check now; the state tells what came of it.
    pub(in super::super) fn look_for_updates(&mut self, _ctx: &egui::Context) {
        self.updates.platform.checked = None;
    }

    /// Another channel was chosen: what the old one said no longer counts, and the next frame asks the new one.
    pub(in super::super) fn update_channel_changed(&mut self) {
        let reopen = self.updates.platform.reopen;
        self.updates.platform = Platform { reopen, ..Default::default() };
    }

    /// Unsaved work has been dealt with: close, and let [`Self::install_update`] do the rest.
    pub(in super::super) fn restart_to_update(&mut self, ctx: &egui::Context) {
        self.updates.platform.reopen = true;
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    /// The window has closed for good.
    pub fn install_update(&mut self) {
        let u = &mut self.updates.platform;
        if let Some((_, installer)) = u.ready.take_if(|(c, _)| Some(*c) == channel())
            && let Err(e) = installer.run(u.reopen)
        {
            eprintln!("COPPERCRAFT: {e}");
            if u.reopen {
                let _ = std::env::current_exe().and_then(|exe| std::process::Command::new(exe).spawn());
            }
        }
    }
}

/// The channel this copy follows, if it updates itself at all.
fn channel() -> Option<Channel> {
    let quiet = super::super::recovery::automated() || crate::splash::headless() || !coppercraft_update::installed();
    if quiet { None } else { coppercraft_update::channel(prefs::get().update_channel) }
}
