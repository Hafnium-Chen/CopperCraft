//! Help > CopperCraft Help (F1): every working menu item of the editor in front, searchable, with
//! its keys and what it does. Read from the menus, the keymap and the commands themselves.

use super::dialog::{Part, Popup, Size, button, field};
use super::{Shell, outline, soon};
use coppercraft_keymap::Context;
use eframe::egui;

/// One menu item: its path, command, keys and what it does.
pub(super) struct Topic {
    path: String,
    pub(super) command: String,
    keys: String,
    what: String,
}

/// The working items under `nodes`, in menu order.
fn topics(nodes: &[outline::Node], context: Context, path: &str, out: &mut Vec<(String, String)>) {
    for n in nodes {
        let label = n.label.trim_end_matches("...");
        let at = if path.is_empty() { label.to_string() } else { format!("{path} > {label}") };
        match &n.command {
            Some(c) if soon::is_built_in(c, context) => out.push((at.clone(), c.clone())),
            _ => {}
        }
        topics(&n.children, context, &at, out);
    }
}

/// The first sentence of a command's help: the rest is about its parameters, for scripts.
fn first_sentence(help: &str) -> &str {
    help.find(". ").map_or(help, |i| &help[..=i])
}

impl Shell {
    pub(super) fn help_topics(&self, find: &str) -> Vec<Topic> {
        let set = self.menu_set();
        let mut items = vec![];
        topics(self.menus_of(set), set.context(), "", &mut items);
        let words: Vec<String> = find.to_lowercase().split_whitespace().map(str::to_string).collect();
        items.into_iter().map(|(path, command)| {
            let what = self.session.command(&command).map_or("", |c| first_sentence(c.help)).to_string();
            Topic { keys: self.keys.shortcut(&command, set.context()).unwrap_or_default(), path, command, what }
        }).filter(|t| {
            let text = format!("{} {} {}", t.path, t.what, t.keys).to_lowercase();
            words.iter().all(|w| text.contains(w))
        }).collect()
    }

    pub(super) fn help_command(&mut self, command: &str) -> bool {
        if command != "help.altium_help" {
            return false;
        }
        self.fm.help = match self.fm.help { None => Some(String::new()), Some(_) => None };
        true
    }

    pub(super) fn help_window(&mut self, ctx: &egui::Context) {
        let Some(mut find) = self.fm.help.take() else { return };
        let rows = self.help_topics(&find);
        let mut run: Option<String> = None;
        let mut close = false;
        let shown = Popup { id: "coppercraft_help", title: "CopperCraft Help", subtitle: "What each menu item does, and its keys", size: Size::Large }.show(ctx, |ui, at| match at {
            Part::Body => {
                ui.horizontal(|ui| {
                    ui.label("Find");
                    let r = field(ui, &mut find, 260.0);
                    if ui.ctx().memory(|m| m.focused().is_none()) {
                        r.request_focus();
                    }
                });
                ui.add_space(6.0);
                if rows.is_empty() {
                    ui.label("No menu item matches. Try one word, such as wire, label or export.");
                }
                for t in &rows {
                    ui.horizontal(|ui| {
                        if ui.link(egui::RichText::new(&t.path).strong()).on_hover_text("Run it now").clicked() {
                            run = Some(t.command.clone());
                        }
                        if !t.keys.is_empty() {
                            ui.weak(&t.keys);
                        }
                    });
                    if !t.what.is_empty() {
                        ui.label(&t.what);
                    }
                    ui.add_space(5.0);
                }
            }
            Part::Buttons => {
                close |= button(ui, "Close").clicked();
                for (label, command) in [("Keyboard Shortcuts", "help.keyboard_shortcuts"), ("Getting Started", "help.getting_started")] {
                    if button(ui, label).clicked() {
                        run = Some(command.into());
                    }
                }
            }
            Part::Status => {
                ui.weak(format!("{} item(s) in this editor", rows.len()));
            }
        });
        if !close && !shown.close && run.is_none() {
            self.fm.help = Some(find);
        }
        if let Some(c) = run {
            self.dispatch(&c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Shell;

    #[test]
    fn help_finds_menu_items_by_what_they_do_and_never_lists_an_unbuilt_one() {
        let mut shell = Shell::new(&egui::Context::default(), None);
        shell.dispatch("help.altium_help");
        assert!(shell.fm.help.is_some());
        let all = shell.help_topics("");
        assert!(all.len() > 100 && all.iter().all(|t| super::soon::is_built(&t.command)));
        let wire = shell.help_topics("place wire");
        let t = wire.iter().find(|t| t.command == "sch.place.wire").expect("Place > Wire");
        assert!(t.path == "Place > Wire" && !t.keys.is_empty() && !t.what.is_empty());
        assert!(shell.help_topics("zzzz").is_empty());
        shell.dispatch("help.altium_help");
        assert!(shell.fm.help.is_none(), "F1 again closes it");
    }
}
