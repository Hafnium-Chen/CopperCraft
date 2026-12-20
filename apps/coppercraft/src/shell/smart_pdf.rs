//! File > Smart PDF: the schematic, assembly drawing and fabrication drawing as PDFs.

use super::Shell;
use serde_json::json;

impl Shell {
    /// Writes the PDFs into the output folder (Preferences > Outputs) of the saved project, or a folder you pick
    /// if it is not saved: the schematic when there are sheets, the drawings when there is a board.
    pub(super) fn smart_pdf(&mut self, board: usize) {
        let dir = match &self.session.path {
            Some(p) => super::prefs::output_dir(p),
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

    /// File > Print and Print Preview: the open document as a PDF (every sheet, or the board's
    /// assembly drawing), opened in the system's PDF viewer to look at and print from there.
    pub(super) fn print_pdf(&mut self) {
        let dir = std::env::temp_dir().join("coppercraft-print");
        let (id, params) = match self.board_index() {
            Some(b) => ("export.pdf.assembly", json!({"board": b, "path": dir})),
            None if self.session.project.sheets.is_empty() => {
                self.messages.push("Print: nothing to print yet (add a schematic sheet or a board first)".into());
                return;
            }
            None => ("export.pdf.schematic", json!({"path": dir})),
        };
        let Some(v) = self.engine(id, params) else { return };
        let Some(path) = v["path"].as_str().map(std::path::PathBuf::from) else { return };
        self.messages.push(format!("Print: {} written; print it from the PDF viewer", path.display()));
        // Automated runs (screenshots, scripts) write the PDF but open nothing.
        if std::env::var_os("COPPERCRAFT_NO_PROMPT").is_some() || std::env::var_os("COPPERCRAFT_SHOT").is_some() {
            return;
        }
        let program = if cfg!(target_os = "macos") {
            "open"
        } else if cfg!(windows) {
            "explorer"
        } else {
            "xdg-open"
        };
        if let Err(e) = std::process::Command::new(program).arg(&path).spawn() {
            self.messages.push(format!("Print: could not open the PDF viewer ({e}); open {} yourself", path.display()));
        }
    }
}
