//! Storage Manager > Remote: where the shared copy lives, and Push / Pull. A pull that cannot
//! merge lists each object that changed on both sides, with Keep Mine / Take Theirs. Releases
//! (shell/release.rs) sit below it.

use super::Shell;
use eframe::egui;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct State {
    /// The folder the address below was read for.
    dir: Option<PathBuf>,
    /// The remote address as set, and as being typed.
    url: String,
    typed: String,
    /// The last pull that stopped on conflicts: (file, objects).
    conflicts: Vec<(String, Vec<String>)>,
    /// A button pressed by the screenshot hook (`remote:push`, `remote:pull`, `remote:ours`, `remote:theirs`).
    pub press: Option<String>,
    /// Put the cursor in the address field next frame (Project > Version Control > Set Remote).
    focus: bool,
}

impl Shell {
    /// Project > Version Control: each item opens Storage Manager, where the revision box, the
    /// history, the Remote row and Releases live; Push and Pull also press their buttons.
    /// Project > Release Project goes to Releases too.
    pub(super) fn vc_command(&mut self, command: &str) -> bool {
        let item = if command == "project.release_project" { "release" } else { command.strip_prefix("project.version_control.").unwrap_or("") };
        if !matches!(item, "commit" | "show_history" | "push" | "pull" | "set_remote" | "release") {
            return false;
        }
        self.show_panel("view.panel.storage_manager");
        if self.session.path.is_none() {
            self.messages.push("save the project first (File > Save): revisions and the remote belong to its folder".into());
            return true;
        }
        match item {
            "push" | "pull" => self.fm.remote.press = Some(item.into()),
            "set_remote" => self.fm.remote.focus = true,
            "release" => self.fm.release.focus = true,
            _ => {}
        }
        true
    }

    /// The Remote row of Storage Manager, and the releases under it.
    pub(super) fn remote_row(&mut self, ui: &mut egui::Ui, dir: &Path) {
        if self.fm.remote.dir.as_deref() != Some(dir) {
            let url = self.session.run("vcs.remote.set", json!({})).ok().and_then(|v| v["url"].as_str().map(String::from)).unwrap_or_default();
            let (press, focus) = (self.fm.remote.press.take(), self.fm.remote.focus);
            self.fm.remote = State { dir: Some(dir.to_path_buf()), typed: url.clone(), url, conflicts: vec![], press, focus };
        }
        let mut act: Option<(&'static str, Value)> = match self.fm.remote.press.take().as_deref() {
            Some("push") => Some(("vcs.push", json!({}))),
            Some("pull") => Some(("vcs.pull", json!({}))),
            Some(p @ ("ours" | "theirs")) => Some(("vcs.pull", json!({"prefer": p}))),
            _ => None,
        };
        ui.horizontal(|ui| {
            ui.label("Remote");
            let st = &mut self.fm.remote;
            let r = ui.add(egui::TextEdit::singleline(&mut st.typed).hint_text("git@server:team/board.git, https://... or a folder").desired_width(260.0));
            if std::mem::take(&mut st.focus) {
                r.request_focus();
            }
            let changed = st.typed.trim() != st.url;
            if changed && (ui.small_button("Set").on_hover_text("Use this address for Push and Pull (empty removes it)").clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))) {
                act = Some(("vcs.remote.set", json!({"url": st.typed.trim()})));
            }
            let ready = !st.url.is_empty() && !changed;
            if ui.add_enabled(ready, egui::Button::new("Push")).on_hover_text("Send your revisions to the remote. Commit first: only revisions go.").clicked() {
                act = Some(("vcs.push", json!({})));
            }
            if ui.add_enabled(ready, egui::Button::new("Pull")).on_hover_text("Get the remote's revisions and merge them, part by part").clicked() {
                act = Some(("vcs.pull", json!({})));
            }
        });
        if !self.fm.remote.conflicts.is_empty() {
            let warn = ui.visuals().warn_fg_color;
            ui.colored_label(warn, "Pull stopped: these changed on both sides. Nothing was changed here.");
            for (file, objects) in &self.fm.remote.conflicts {
                ui.label(egui::RichText::new(file).strong());
                for o in objects {
                    ui.label(format!("    {o}"));
                }
            }
            ui.horizontal(|ui| {
                if ui.button("Keep Mine").on_hover_text("Pull again, keeping your version of each object above").clicked() {
                    act = Some(("vcs.pull", json!({"prefer": "ours"})));
                }
                if ui.button("Take Theirs").on_hover_text("Pull again, taking the remote's version of each object above").clicked() {
                    act = Some(("vcs.pull", json!({"prefer": "theirs"})));
                }
                if ui.small_button("Dismiss").clicked() {
                    self.fm.remote.conflicts.clear();
                }
            });
        }
        ui.add_space(4.0);
        self.release_rows(ui, dir);
        let Some((id, params)) = act else { return };
        let dir = dir.to_path_buf();
        self.engine_job(id, params, move |shell, v| {
            if let Some(v) = v {
                shell.remote_done(id, &v, dir);
            }
        });
    }

    /// Show what `id` said, and read the history of `dir` again after a push or pull.
    fn remote_done(&mut self, id: &str, v: &Value, dir: PathBuf) {
        match id {
            "vcs.remote.set" => {
                let url = v["url"].as_str().unwrap_or_default().to_string();
                (self.fm.remote.url, self.fm.remote.typed) = (url.clone(), url);
                return;
            }
            "vcs.pull" => {
                self.fm.remote.conflicts = v["conflicts"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|c| (c["path"].as_str().unwrap_or("?").to_string(), c["objects"].as_array().into_iter().flatten().filter_map(|o| o.as_str().map(String::from)).collect()))
                    .collect();
            }
            _ => {}
        }
        self.pn_read_vcs(dir);
    }
}

#[cfg(test)]
mod tests {
    use super::super::Shell;
    use serde_json::json;
    use std::path::{Path, PathBuf};

    struct Folders(PathBuf);

    impl Drop for Folders {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn git(dir: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git").current_dir(dir).args(args).output().unwrap();
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    fn finish(ctx: &egui::Context, shell: &mut Shell) {
        let start = std::time::Instant::now();
        while shell.job_running() {
            assert!(start.elapsed().as_secs() < 60, "the command never finished");
            ctx.run_ui(egui::RawInput::default(), |ui| shell.jobs_frame(ui.ctx())).textures_delta.clear();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    /// A remote can take as long as its network, so the window must not wait for it (#652).
    #[test]
    fn push_and_pull_run_off_the_windows_thread() {
        let root = std::env::temp_dir().join(format!("cc-remote-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (dir, hub) = (root.join("led"), root.join("hub.git"));
        std::fs::create_dir_all(&dir).unwrap();
        let _tidy = Folders(root.clone());
        let ctx = egui::Context::default();
        let mut shell = Shell::new(&ctx, None);
        for (id, params) in [("sch.sheet.add", json!({"name": "Main"})), ("project.save", json!({"path": dir.join("Led.ccprj")})), ("vcs.init", json!({}))] {
            shell.session.run(id, params).unwrap();
        }
        git(&dir, &["config", "user.name", "Test"]);
        git(&dir, &["config", "user.email", "test@example.com"]);
        shell.session.run("vcs.commit", json!({"message": "First"})).unwrap();
        git(&root, &["init", "-q", "--bare", &hub.display().to_string()]);
        shell.session.run("vcs.remote.set", json!({"url": hub})).unwrap();

        shell.jobs.wait_not_at_all();
        for press in ["push", "pull"] {
            shell.fm.remote.press = Some(press.into());
            ctx.run_ui(egui::RawInput::default(), |ui| shell.remote_row(ui, &dir)).textures_delta.clear();
            assert!(shell.job_running(), "{press}: the window waited for it");
            finish(&ctx, &mut shell);
            assert!(!shell.messages.items.iter().any(|m| m.sev == super::super::msgs::Sev::Error), "{press}: {:?}", shell.messages.last());
        }
        assert_eq!(git(&root, &["--git-dir", &hub.display().to_string(), "rev-list", "--all", "--count"]), git(&dir, &["rev-list", "--all", "--count"]));
    }
}
