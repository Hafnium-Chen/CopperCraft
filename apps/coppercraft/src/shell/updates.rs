//! Updates on Windows (#841): check at start and every hour, download in the background, and install
//! after the window has closed, so after any question about unsaved work. Nothing is said when a check
//! fails unless the user asked for it. On a Mac Sparkle does this, on Linux the system's updater.

use super::Shell;
use super::jobs::Job;
use coppercraft_update::{Channel, Installer, fetch};
use std::time::{Duration, Instant};

const EVERY: Duration = Duration::from_secs(3600);

#[derive(Default)]
pub struct Updates {
    job: Option<(Channel, Job<Result<Option<Installer>, String>>)>,
    checked: Option<Instant>,
    ready: Option<(Channel, Installer)>,
    asked: bool,
}

impl Shell {
    /// Help > Check for Updates.
    pub(super) fn ask_for_updates(&mut self) {
        if channel().is_none() {
            return self.messages.push("this copy does not update itself: install CopperCraft with its installer".into());
        }
        self.updates.asked = true;
        self.updates.checked = None;
        self.messages.push("checking for updates".into());
    }

    /// Once a frame.
    pub(super) fn updates_frame(&mut self, ctx: &egui::Context) {
        let Some(channel) = channel() else { return };
        let u = &mut self.updates;
        // What another channel offered is no longer wanted.
        u.job.take_if(|(c, _)| *c != channel);
        if u.ready.take_if(|(c, _)| *c != channel).is_some() {
            u.checked = None;
        }
        if let Some(done) = u.job.as_mut().and_then(|(_, job)| job.poll_done()) {
            u.job = None;
            let news = match done.and_then(|found| found) {
                Ok(Some(installer)) => {
                    let news = format!("{} is ready and installs when you quit", installer.title());
                    u.asked |= u.ready.as_ref().is_none_or(|(_, had)| had.title() != installer.title());
                    u.ready = Some((channel, installer));
                    news
                }
                Ok(None) => "this is the newest version".into(),
                Err(e) => format!("could not check for updates: {e}"),
            };
            if std::mem::take(&mut u.asked) {
                self.messages.push(news);
            }
        }
        let u = &mut self.updates;
        let wait = u.checked.map_or(Duration::ZERO, |t| EVERY.saturating_sub(t.elapsed()));
        if wait.is_zero() && u.job.is_none() {
            u.checked = Some(Instant::now());
            u.job = Some((channel, Job::start("Checking for updates", ctx, move |worker| fetch(channel, &|| worker.cancelled()))));
        }
        ctx.request_repaint_after(if wait.is_zero() { EVERY } else { wait });
    }

    /// The window has closed for good.
    pub fn install_update(&mut self) {
        if let Some((_, installer)) = self.updates.ready.take_if(|(c, _)| Some(*c) == channel())
            && let Err(e) = installer.run()
        {
            eprintln!("COPPERCRAFT: {e}");
        }
    }
}

/// The channel this copy follows, if it updates itself at all.
fn channel() -> Option<Channel> {
    let quiet = super::recovery::automated() || crate::splash::headless() || !coppercraft_update::installed();
    if quiet { None } else { coppercraft_update::channel(super::prefs::get().update_channel) }
}
