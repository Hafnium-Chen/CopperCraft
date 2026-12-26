//! Taking a sheet or board out of the project: Remove from Project keeps its file, Delete File
//! moves it to the Trash at the next save, after a question that names it.

use super::recovery::Confirm;
use super::{DocKind, Shell};
use coppercraft_model::file::DocFile;
use serde_json::json;

/// A file as a question names it: in full when it is not in the project's own folder.
fn shown_name(file: &DocFile) -> String {
    if file.outside { file.path.display().to_string() } else { file.path.file_name().unwrap_or_default().to_string_lossy().into_owned() }
}

/// The command that takes a sheet or board out of the project, and deletes `file` if given.
fn remove_command(kind: DocKind, i: usize, file: Option<&std::path::Path>) -> (&'static str, serde_json::Value) {
    let delete = file.map_or(json!(false), |f| json!(f));
    match kind {
        DocKind::Schematic => ("sch.sheet.remove", json!({"sheet": i, "delete_file": delete})),
        DocKind::Pcb => ("pcb.board.remove", json!({"board": i, "delete_file": delete})),
    }
}

impl Shell {
    /// The sheet or board in front, for the menu command `what` that takes it out of the project.
    fn vw_leaving(&mut self, what: &str) -> Option<(DocKind, usize)> {
        let Some((kind, i, name)) = self.docs.get(self.active).filter(|d| d.index < super::panels::PART_DOC).map(|d| (d.kind, d.index, d.name.clone())) else {
            self.messages.push(format!("{what}: open the sheet or board first"));
            return None;
        };
        let p = &self.session.project;
        if p.sheets.len() + p.boards.len() <= 1 {
            self.messages.push(format!("{what}: {name} is the project's only document"));
            return None;
        }
        Some((kind, i))
    }

    pub(super) fn vw_remove_document(&mut self) {
        let Some((kind, i)) = self.vw_leaving("Remove from Project") else { return };
        let file = self.doc_file(kind, i).map(|f| format!(" Its file, {}, stays on disk: Add Existing to Project adds it back.", shown_name(&f)));
        self.confirm(Confirm {
            title: "Remove from Project",
            text: format!("Remove {} and everything on it from the project?{}", self.name_of(kind, i), file.unwrap_or_default()),
            yes: "Remove",
            run: remove_command(kind, i, None),
            reload: None,
        });
    }

    pub(super) fn vw_delete_file(&mut self) {
        let Some((kind, i)) = self.vw_leaving("Delete File") else { return };
        self.ask_delete_file(kind, i);
    }

    /// The file of a sheet or board, when it has one on disk.
    pub(super) fn doc_file(&self, kind: DocKind, i: usize) -> Option<DocFile> {
        let p = &self.session.project;
        let id = match kind {
            DocKind::Schematic => p.sheets.get(i)?.id,
            DocKind::Pcb => p.boards.get(i)?.id,
        };
        coppercraft_model::file::doc_file(p, self.session.path.as_deref()?, id).filter(|f| f.path.is_file())
    }

    /// Ask whether to delete the file of a sheet or board, naming it, in full when it is not in
    /// the project's own folder.
    pub(super) fn ask_delete_file(&mut self, kind: DocKind, i: usize) {
        let name = self.name_of(kind, i);
        let Some(file) = self.doc_file(kind, i) else {
            return self.messages.push(format!("Delete File: {name} has no file on disk. Remove from Project takes it out"));
        };
        if let Some(other) = &file.shared {
            return self.messages.push(format!("Delete File: {other} has the same file, {}. Remove from Project takes {name} out and keeps it", file.path.display()));
        }
        let trash = if cfg!(windows) { "Recycle Bin" } else { "Trash" };
        let outside = if file.outside { "\n\nThis file is outside the project's folder, so something else may use it." } else { "" };
        self.confirm(Confirm {
            title: "Delete File",
            text: format!("Delete the file {}?{outside}\n\n{name} is taken out of the project now, and the file moves to the {trash} at the next save. Undo brings {name} back.", shown_name(&file)),
            yes: "Delete File",
            run: remove_command(kind, i, Some(&file.path)),
            reload: None,
        });
    }

    pub(super) fn name_of(&self, kind: DocKind, i: usize) -> String {
        let p = &self.session.project;
        match kind {
            DocKind::Schematic => p.sheets.get(i).map(|d| d.name.clone()),
            DocKind::Pcb => p.boards.get(i).map(|d| d.name.clone()),
        }
        .unwrap_or_default()
    }
}
