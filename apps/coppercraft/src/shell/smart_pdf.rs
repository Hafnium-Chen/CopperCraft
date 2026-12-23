//! File > Smart PDF: the schematic, assembly drawing and fabrication drawing as PDFs.

use super::Shell;
use serde_json::{Value, json};

impl Shell {
    /// Writes the PDFs into the output folder (Preferences > Outputs) of the saved project, or a folder you pick
    /// if it is not saved: the schematic when there are sheets, the drawings when there is a board.
    pub(super) fn smart_pdf(&mut self, board: usize) {
        let dir = match &self.session.path {
            Some(p) => super::prefs::output_dir(p),
            None => match crate::shell::dialog::FileDialog::new().set_title("Folder for the PDFs (save the project to use Project Outputs)").pick_folder() {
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
        self.smart_pdf_next(ids.into_iter(), json!({"board": board, "path": dir}), None);
    }

    /// Write the next PDF of `ids`, and then the rest. One refused PDF keeps its status line
    /// (`failed`), though the others are written after it.
    fn smart_pdf_next(&mut self, mut ids: std::vec::IntoIter<&'static str>, params: Value, failed: Option<String>) {
        let Some(id) = ids.next() else {
            if let Some(line) = failed {
                self.notice = line;
            }
            return;
        };
        let p = if id == "export.pdf.schematic" { self.page_setup_params(params.clone()) } else { params.clone() };
        self.engine_job(id, p, move |shell, v| {
            let failed = if v.is_none() { Some(shell.notice.clone()) } else { failed };
            for w in v.iter().flat_map(|v| v["warnings"].as_array()).flatten() {
                shell.messages.push(format!("  warning: {}", w.as_str().unwrap_or("")));
            }
            shell.smart_pdf_next(ids, params, failed);
        });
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
            None => ("export.pdf.schematic", self.page_setup_params(json!({"path": dir}))),
        };
        self.engine_job(id, params, |shell, v| {
            if let Some(path) = v.and_then(|v| v["path"].as_str().map(std::path::PathBuf::from)) {
                shell.print_open(&path);
            }
        });
    }

    fn print_open(&mut self, path: &std::path::Path) {
        self.messages.push(format!("Print: {} written; print it from the PDF viewer", path.display()));
        // Automated runs (screenshots, scripts) write the PDF but open nothing.
        if std::env::var_os("COPPERCRAFT_NO_PROMPT").is_some() || std::env::var_os("COPPERCRAFT_SHOT").is_some() {
            return;
        }
        if let Err(e) = super::dialog::launch(path) {
            self.messages.push(format!("Print: could not open the PDF viewer ({e}); open {} yourself", path.display()));
        }
    }
}
