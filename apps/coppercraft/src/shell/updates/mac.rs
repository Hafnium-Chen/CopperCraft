//! Updates on a Mac: Sparkle checks, downloads and installs. `native_menu` starts it with the menus.

use super::super::{Shell, dialog, prefs};
use super::Kind;
use coppercraft_update::{Channel, State};
use egui::ViewportCommand;
use std::time::{Duration, Instant, SystemTime};

/// Sparkle asks the app to quit within a second. If it never does, quit anyway: the update still installs.
const PATIENCE: Duration = Duration::from_secs(10);

#[derive(Default)]
pub struct Platform {
    restarting: Option<Instant>,
}

impl Shell {
    /// Before the menus start Sparkle.
    pub(super) fn platform_start(&mut self, ctx: &egui::Context) {
        let ctx = ctx.clone();
        coppercraft_update::on_change(move || ctx.request_repaint());
    }

    /// Once a frame.
    pub(super) fn platform_frame(&mut self, ctx: &egui::Context) {
        let Some(since) = self.updates.platform.restarting else { return };
        // The unsaved work was just dealt with, so nothing may change any more.
        dialog::block_input(ctx, "restart to update");
        let left = PATIENCE.saturating_sub(since.elapsed());
        if left.is_zero() {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        ctx.request_repaint_after(left);
    }

    pub(super) fn update_kind(&self) -> Kind {
        match Channel::built().zip(coppercraft_update::channel(prefs::get().update_channel)) {
            Some((built, followed)) if self.updating() => Kind::Itself { built, followed },
            _ => Kind::Never("This copy does not update itself. Get CopperCraft from its download page to have updates."),
        }
    }

    pub(super) fn update_state(&self) -> (State, Option<SystemTime>) {
        coppercraft_update::status()
    }

    /// Check now; the state tells what came of it.
    pub(in super::super) fn look_for_updates(&mut self, _ctx: &egui::Context) {
        coppercraft_update::look();
    }

    pub(in super::super) fn update_channel_changed(&mut self) {
        if self.updating() && coppercraft_update::channel(prefs::get().update_channel).is_some_and(coppercraft_update::start) {
            coppercraft_update::look();
        }
    }

    /// Unsaved work has been dealt with: Sparkle asks the app to quit, and opens the new version.
    pub(in super::super) fn restart_to_update(&mut self, ctx: &egui::Context) {
        if coppercraft_update::restart() {
            self.updates.platform.restarting = Some(Instant::now());
            ctx.request_repaint();
        } else {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }
}
