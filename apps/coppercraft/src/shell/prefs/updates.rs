//! Preferences > General > Updates: the channel, this version, and what is known about a newer one
//! (docs/mockups/updates). The channel is a setting like the others, used from OK or Apply on.

use super::super::Shell;
use super::super::dialog::{button, either_or, main_button};
use super::super::recovery::After;
use super::super::updates::{Kind, View};
use super::Prefs;
use coppercraft_update::{Channel, State};
use egui::{Align, Label, Layout, RichText, vec2};
use std::time::{Duration, SystemTime};

/// The labels' column, on all of the page.
pub const LABELS: f32 = 116.0;
const UPGRADE: &str = "sudo apt update && sudo apt install coppercraft";
const SOURCE: &str = "/etc/apt/sources.list.d/coppercraft.sources";

/// What the user asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Check,
    Restart,
}

impl Shell {
    pub(super) fn updates_section(&mut self, ui: &mut egui::Ui, p: &mut Prefs) {
        let view = self.update_view();
        let act = section(ui, &view, &mut p.update_channel);
        // apt is only asked when somebody looks.
        if act == Some(Act::Check) || (view.state == State::Unchecked && matches!(view.kind, Kind::System(_))) {
            self.look_for_updates(ui.ctx());
        }
        if act == Some(Act::Restart) {
            self.guard(After::Restart);
        }
        // The updater does not say when something changed.
        ui.ctx().request_repaint_after(Duration::from_millis(500));
    }
}

fn section(ui: &mut egui::Ui, view: &View, chosen: &mut Option<Channel>) -> Option<Act> {
    let t = solidcraft_theme::Tokens::get();
    let beta = view.version.split('.').count() == 4;
    let version = if beta { format!("Beta {}", view.version) } else { view.version.clone() };
    ui.add_space(8.0);
    ui.separator();
    ui.add_space(4.0);
    ui.label(RichText::new("Updates").size(t.font_heading).strong());
    ui.add_space(4.0);
    // The channel looked at, and whether it is only chosen and not used yet.
    let (channel, waits) = match view.kind {
        Kind::Never(why) => {
            row(ui, "This version", |ui| {
                value(ui, &version);
                note(ui, why);
            });
            return None;
        }
        Kind::Itself { built, followed } => {
            let mut channel = chosen.unwrap_or(built);
            row(ui, "Channel", |ui| {
                if either_or(ui, &mut channel, &[(Channel::Staging, "Staging"), (Channel::Main, "Main")]) {
                    *chosen = Some(channel);
                }
                note(ui, about(channel, beta));
            });
            (channel, channel != followed)
        }
        Kind::System(Some(channel)) => {
            row(ui, "Channel", |ui| {
                value(ui, name(channel));
                note(ui, &format!("{} This follows the software source on this computer.", about(channel, beta)));
            });
            (channel, false)
        }
        Kind::System(None) => {
            row(ui, "Channel", |ui| {
                value(ui, "None");
                note(ui, "The CopperCraft software source is not on this computer, so your system finds no updates.");
                copy(ui, "Copy Command to Add It", format!("sudo cp /usr/share/coppercraft/apt.sources {SOURCE} && {UPGRADE}"));
            });
            row(ui, "This version", |ui| value(ui, &version));
            return None;
        }
    };
    row(ui, "This version", |ui| value(ui, &version));
    row(ui, "Status", |ui| {
        if waits {
            line(ui, t.form_dim, &format!("Looks for updates on {} after OK or Apply.", name(channel)), |_| None)
        } else {
            status(ui, view, channel, beta)
        }
    })
}

/// The status line, its button, and what happens next.
fn status(ui: &mut egui::Ui, view: &View, channel: Channel, beta: bool) -> Option<Act> {
    let t = solidcraft_theme::Tokens::get();
    let system = matches!(view.kind, Kind::System(_));
    let last = view.checked.map(|c| format!(" Last checked {}.", when(c, &jiff::ZonedDateTime::now()))).unwrap_or_default();
    let (colour, text) = match &view.state {
        State::Unchecked => (t.form_dim, "Not checked yet.".into()),
        State::Checking => (t.form_dim, "Checking for updates.".into()),
        State::Current if beta && channel == Channel::Main => (t.warning, "Waiting for the next release.".into()),
        State::Current => (t.form_success, format!("Up to date.{last}")),
        State::Ready(version) => (t.accent, format!("{version} is ready.")),
        State::Offered(version) => (t.accent, format!("{version} is available.")),
        State::Failed(why) => (t.form_dim, format!("Could not check: {}.{last}", why.trim_end_matches('.'))),
    };
    let act = line(ui, colour, &text, |ui| match view.state {
        State::Ready(_) => main_button(ui, "Restart to Update", true).clicked().then_some(Act::Restart),
        State::Checking => None,
        _ => button(ui, "Check Now").clicked().then_some(Act::Check),
    });
    match &view.state {
        State::Ready(_) => note(ui, "It installs when you quit. You are asked about unsaved work first."),
        State::Offered(_) if system => {
            note(ui, "Your system's software updater installs it with your other updates, or run:");
            ui.add(Label::new(RichText::new(UPGRADE).monospace().size(t.font_small).color(t.form_ink)).wrap());
        }
        _ if system => note(ui, "Your system looks for updates and installs them with your other updates."),
        _ => note(ui, "It checks when it starts and every hour."),
    }
    if system {
        let to = if channel == Channel::Main { Channel::Staging } else { Channel::Main };
        let command = format!("sudo sed -i 's,/apt/{}/,/apt/{}/,' {SOURCE} && {UPGRADE}", channel.id(), to.id());
        copy(ui, &format!("Copy Command to Switch to {}", name(to)), command);
    }
    act
}

fn name(channel: Channel) -> &'static str {
    match channel {
        Channel::Staging => "Staging",
        Channel::Main => "Main",
    }
}

fn about(channel: Channel, beta: bool) -> &'static str {
    match channel {
        Channel::Staging => "Every change, as soon as it lands. Expect rough edges.",
        Channel::Main if beta => "Finished releases only. You keep this beta until a newer release is out.",
        Channel::Main => "Finished releases only.",
    }
}

/// The height of a row's first line, which its label is centred on: that of the buttons.
const LINE: f32 = 30.0;

fn row<R>(ui: &mut egui::Ui, label: &str, content: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let shown = ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 16.0;
        ui.allocate_ui_with_layout(vec2(LABELS, LINE), Layout::left_to_right(Align::Center), |ui| {
            ui.set_min_size(vec2(LABELS, LINE));
            ui.label(label);
        });
        ui.vertical(|ui| {
            ui.set_max_width(ui.available_width().clamp(200.0, 460.0));
            content(ui)
        })
        .inner
    });
    ui.add_space(2.0);
    shown.inner
}

/// A text that is a row's first line.
fn value(ui: &mut egui::Ui, text: &str) {
    ui.allocate_ui_with_layout(vec2(ui.available_width(), LINE), Layout::left_to_right(Align::Center), |ui| {
        ui.set_min_height(LINE);
        ui.label(text);
    });
}

fn note(ui: &mut egui::Ui, text: &str) {
    ui.add(Label::new(RichText::new(text).color(solidcraft_theme::Tokens::get().form_dim).small()).wrap());
}

/// A coloured dot and a text, with an optional button at the right.
fn line(ui: &mut egui::Ui, colour: egui::Color32, text: &str, action: impl FnOnce(&mut egui::Ui) -> Option<Act>) -> Option<Act> {
    ui.allocate_ui_with_layout(vec2(ui.available_width(), LINE), Layout::right_to_left(Align::Center), |ui| {
        let act = action(ui);
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            let (dot, _) = ui.allocate_exact_size(vec2(8.0, 8.0), egui::Sense::hover());
            ui.painter().circle_filled(dot.center(), 4.0, colour);
            ui.add(Label::new(text).wrap());
        });
        act
    })
    .inner
}

fn copy(ui: &mut egui::Ui, label: &str, command: String) {
    ui.add_space(4.0);
    if button(ui, label).on_hover_text(&command).clicked() {
        ui.ctx().copy_text(command);
    }
}

/// "today at 14:05".
fn when(at: SystemTime, now: &jiff::ZonedDateTime) -> String {
    let Ok(at) = jiff::Timestamp::try_from(at) else { return "at an unknown time".into() };
    let at = at.to_zoned_datetime(now.time_zone().clone());
    let day = if at.date() == now.date() {
        "today".into()
    } else if now.date().yesterday().is_ok_and(|d| d == at.date()) {
        "yesterday".into()
    } else {
        at.strftime("on %-d %B").to_string()
    };
    format!("{day} at {}", at.strftime("%H:%M"))
}

#[cfg(test)]
mod tests;
