//! Updates on Linux: the system's updater installs the package with everything else, so this only reads
//! what apt already knows.

use super::super::{Shell, jobs::Job};
use super::Kind;
use coppercraft_update::{Channel, State, apt};
use egui::ViewportCommand;
use std::time::SystemTime;

#[derive(Default)]
pub struct Platform {
    job: Option<Job<Result<apt::Known, String>>>,
    known: Option<Result<apt::Known, String>>,
}

impl Shell {
    /// The card tells what the system has. It reads its lists by itself, so asking apt once will do.
    pub(super) fn platform_start(&mut self, ctx: &egui::Context) {
        if apt::packaged() {
            self.look_for_updates(ctx);
        }
    }

    /// Once a frame.
    pub(super) fn platform_frame(&mut self, _ctx: &egui::Context) {
        let u = &mut self.updates.platform;
        if let Some(done) = u.job.as_mut().and_then(Job::poll_done) {
            u.job = None;
            u.known = Some(done.and_then(|known| known));
        }
    }

    pub(super) fn update_kind(&self) -> Kind {
        if Channel::built().is_none() || !apt::packaged() {
            return Kind::Never("This copy does not update itself. Install the CopperCraft package to get updates.");
        }
        Kind::System(match &self.updates.platform.known {
            Some(Ok(known)) => known.channel,
            _ => apt::followed(),
        })
    }

    pub(super) fn update_state(&self) -> (State, Option<SystemTime>) {
        let u = &self.updates.platform;
        let state = match &u.known {
            _ if u.job.is_some() => State::Checking,
            None => State::Unchecked,
            Some(Ok(known)) => known.state.clone(),
            Some(Err(e)) => State::Failed(e.clone()),
        };
        (state, None)
    }

    /// Read again what apt knows; the state tells what came of it.
    pub(in super::super) fn look_for_updates(&mut self, ctx: &egui::Context) {
        if super::quiet() {
            return;
        }
        self.updates.platform.job.get_or_insert_with(|| Job::start("Checking for updates", ctx, |_| apt::look()));
    }

    /// The channel is in the apt source here, not in Preferences.
    pub(in super::super) fn update_channel_changed(&mut self) {}

    pub(in super::super) fn restart_to_update(&mut self, ctx: &egui::Context) {
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }
}
