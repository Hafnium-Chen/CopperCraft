//! Output Job files as project documents, as in Altium's Projects tree (Settings > Output Job
//! Files): listed under the project, and opening one shows it in the Output Jobs panel with
//! Run All. Adding one from a template opens it the same way.

use super::Shell;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The job the Output Jobs panel should show next, set by a click in the tree or a new template.
static PICK: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Take the job asked for since the panel last drew, if any.
pub(super) fn take_pick() -> Option<PathBuf> {
    PICK.lock().ok()?.take()
}

/// The project's folder: beside its .ccprj (or the folder it was saved as).
pub(super) fn project_dir(path: Option<&Path>) -> Option<PathBuf> {
    path.map(|p| if p.is_dir() { p.to_path_buf() } else { p.parent().map(Path::to_path_buf).unwrap_or_default() })
}

/// The .ccoutjob files in the project's folder, sorted by name.
pub(super) fn list(dir: Option<&Path>) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = dir.and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "ccoutjob")).collect();
    files.sort();
    files
}

impl Shell {
    /// Show `job` in the Output Jobs panel, opening the panel if it is closed.
    pub(super) fn open_outjob(&mut self, job: PathBuf) {
        if let Ok(mut p) = PICK.lock() {
            *p = Some(job);
        }
        self.show_panel("view.panel.output_jobs");
    }

    /// After File > New > Output Job from Template: open the job that was added.
    pub(super) fn opened_template(&mut self, result: &serde_json::Value) {
        if let Some(job) = result["job"].as_str() {
            let dir = project_dir(self.session.path.as_deref()).unwrap_or_default();
            self.open_outjob(dir.join(job));
            self.messages.push(format!("  {job} is open in Output Jobs: press Run All to write the files to Project Outputs"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outjobs_are_listed_from_the_project_folder_and_picked_once() {
        let dir = std::env::temp_dir().join(format!("cc-outjob-list-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for f in ["B.ccoutjob", "A.ccoutjob", "Main.ccsch"] {
            std::fs::write(dir.join(f), "").unwrap();
        }
        let names: Vec<String> = list(project_dir(Some(&dir.join("P.ccprj"))).as_deref()).iter().map(|p| p.file_name().unwrap().to_string_lossy().into()).collect();
        assert_eq!(names, ["A.ccoutjob", "B.ccoutjob"]);
        std::fs::remove_dir_all(&dir).ok();
        *PICK.lock().unwrap() = Some(PathBuf::from("x.ccoutjob"));
        assert_eq!(take_pick(), Some(PathBuf::from("x.ccoutjob")));
        assert_eq!(take_pick(), None);
    }
}
