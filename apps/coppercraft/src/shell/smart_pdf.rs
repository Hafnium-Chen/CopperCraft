//! File > Smart PDF: the schematic, assembly drawing and fabrication drawing as PDFs.

use super::Shell;
use serde_json::json;

impl Shell {
    /// Writes the PDFs into "Project Outputs" beside the saved project, or a folder you pick
    /// if it is not saved: the schematic when there are sheets, the drawings when there is a board.
    pub(super) fn smart_pdf(&mut self, board: usize) {
        let dir = match &self.session.path {
            Some(p) => if p.is_dir() { p.clone() } else { p.parent().map(|d| d.to_path_buf()).unwrap_or_default() }.join("Project Outputs"),
            None => match rfd::FileDialog::new().set_title("Folder for the PDFs (save the project to use Project Outputs)").pick_folder() {
                Some(d) => d,
                None => return,
            },
        };
        let project = &self.session.project;
        let mut ids = vec![];
        if !project.sheets.is_empty() {
            ids.push("export.pdf.schematic");
        }
        if board < project.boards.len() {
            ids.extend(["export.pdf.assembly", "export.pdf.fab_drawing"]);
        }
        if ids.is_empty() {
            self.messages.push("Smart PDF: nothing to print yet (add a schematic sheet or a board first)".into());
        }
        for id in ids {
            if let Some(v) = self.engine(id, json!({"board": board, "path": dir})) {
                for w in v["warnings"].as_array().into_iter().flatten() {
                    self.messages.push(format!("  warning: {}", w.as_str().unwrap_or("")));
                }
            }
        }
    }
}
