//! In-memory save baselines used by the editor's per-document markers.

use crate::Session;
use coppercraft_model::{Id, Project, Shared, pcb, sch};
use coppercraft_parts::Part;
use std::collections::HashMap;

#[derive(Default)]
pub(crate) struct Baseline {
    // Shared copies: taking a baseline copies nothing, and an unchanged document compares by pointer.
    sheets: HashMap<Id, Shared<sch::Sheet>>,
    boards: HashMap<Id, Shared<pcb::Board>>,
    parts: HashMap<String, Part>,
    revision: u64,
}

impl Baseline {
    fn capture(&mut self, project: Option<&Project>) {
        self.sheets = project.into_iter().flat_map(|project| &project.sheets)
            .map(|sheet| (sheet.id, sheet.clone())).collect();
        self.boards = project.into_iter().flat_map(|project| &project.boards)
            .map(|board| (board.id, board.clone())).collect();
        self.revision = self.revision.wrapping_add(1);
    }
}

#[derive(Default)]
pub struct DocumentChanges {
    pub sheets: Vec<bool>,
    pub boards: Vec<bool>,
    /// (symbol, footprint) flags in open part order.
    pub parts: Vec<(bool, bool)>,
}

impl Session {
    /// Compare subsequent edits against the documents loaded into this editor.
    pub fn track_document_saves(&mut self) {
        self.document_baseline.get_or_insert_with(Baseline::default);
        self.record_saved_documents();
        for part in &self.editing {
            if let Some(base) = &mut self.document_baseline {
                base.parts.insert(part.id.clone(), part.clone());
            }
        }
    }

    pub(crate) fn record_saved_documents(&mut self) {
        if let Some(base) = &mut self.document_baseline {
            base.capture(Some(&self.project));
        }
    }

    pub(crate) fn restore_document_baseline(&mut self, saved: Option<&Project>) {
        if let Some(base) = &mut self.document_baseline {
            base.capture(saved);
        }
    }

    pub(crate) fn record_saved_part(&mut self, part: &Part) {
        if let Some(base) = &mut self.document_baseline {
            base.parts.insert(part.id.clone(), part.clone());
            base.revision = base.revision.wrapping_add(1);
        }
    }

    /// Change the saved copy an open part is compared with, as when another save changed its footprint.
    pub(crate) fn update_saved_part(&mut self, id: &str, change: impl FnOnce(&mut Part)) {
        if let Some(base) = &mut self.document_baseline
            && let Some(mut part) = base.parts.remove(id)
        {
            change(&mut part);
            base.parts.insert(part.id.clone(), part);
            base.revision = base.revision.wrapping_add(1);
        }
    }

    /// Stable until a model edit, successful save, or replacement changes a marker.
    pub fn document_change_revision(&self) -> (u64, u64) {
        (self.edits, self.document_baseline.as_ref().map_or(0, |base| base.revision))
    }

    pub fn document_changes(&self) -> DocumentChanges {
        let Some(base) = &self.document_baseline else { return DocumentChanges::default() };
        let sheets = self.project.sheets.iter().map(|sheet| base.sheets.get(&sheet.id) != Some(sheet)).collect();
        let boards = self.project.boards.iter().map(|board| base.boards.get(&board.id) != Some(board)).collect();
        let parts = self.editing.iter().map(|part| match base.parts.get(&part.id) {
            Some(saved) if saved == part => (false, false),
            Some(saved) => {
                let symbol = saved.symbol != part.symbol || saved.units != part.units;
                let footprint = saved.footprint != part.footprint;
                if symbol || footprint { (symbol, footprint) } else { (true, true) }
            }
            None => (true, true),
        }).collect();
        DocumentChanges { sheets, boards, parts }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn saving_a_shared_footprint_marks_an_older_open_copy() {
        let dir = std::env::temp_dir().join(format!("cc-shared-markers-{}", std::process::id()));
        let path = dir.join("parts.cclib");
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = Session::default();
        let mut a = s.library.get("RES-0603").unwrap().clone();
        a.id = "A".into();
        let mut b = a.clone();
        b.id = "B".into();
        coppercraft_parts::cclib::merge_into(&path, [a, b]).unwrap();
        s.track_document_saves();
        for part in ["A", "B"] {
            s.run("part.open", json!({"part": part, "path": path})).unwrap();
        }
        s.run("part.pad.set", json!({"part": "A", "pad": "1", "at": ["10mm", "2mm"]})).unwrap();
        assert_eq!(s.document_changes().parts, [(false, true), (false, false)]);
        s.run("part.save", json!({"part": "A"})).unwrap();
        assert_eq!(s.document_changes().parts, [(false, false), (false, true)]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn tab_close_saves_symbol_and_shared_footprint_edits_together() {
        let dir = std::env::temp_dir().join(format!("cc-shared-close-{}", std::process::id()));
        let path = dir.join("parts.cclib");
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = Session::default();
        let mut a = s.library.get("RES-0603").unwrap().clone();
        a.id = "A".into();
        let mut b = a.clone();
        b.id = "B".into();
        let mut c = b.clone();
        c.id = "C".into();
        c.verified = Some(Default::default());
        c.checked_against = "prior datasheet".into();
        coppercraft_parts::cclib::merge_into(&path, [a, b, c]).unwrap();
        s.track_document_saves();
        for part in ["A", "B", "C"] {
            s.run("part.open", json!({"part": part, "path": path})).unwrap();
        }
        s.run("part.pad.set", json!({"part": "A", "pad": "1", "at": ["10mm", "2mm"]})).unwrap();
        s.run("part.pin.set", json!({"part": "B", "pin": "1", "name": "IN"})).unwrap();
        let edited = s.editing[0].footprint.clone();
        crate::commands::part::save_for_tab_close(&mut s, &["A".into(), "B".into()].into_iter().collect()).unwrap();
        let saved = coppercraft_parts::cclib::load(&path).unwrap();
        assert!(saved.iter().all(|part| part.footprint == edited));
        assert_eq!(saved.iter().find(|part| part.id == "B").unwrap().symbol.pins[0].name, "IN");
        assert_eq!(s.document_changes().parts, [(false, false), (false, false), (false, false)]);
        assert!(s.editing[2].verified.is_none());
        assert!(s.editing[2].checked_against.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn markers_follow_individual_documents_and_only_clear_on_success() {
        let mut s = Session::default();
        s.run("sch.sheet.add", json!({"name": "Top"})).unwrap();
        s.run("sch.sheet.add", json!({"name": "Child"})).unwrap();
        s.run("pcb.board.add", json!({"name": "Board"})).unwrap();
        s.track_document_saves();
        s.run("sch.place.text", json!({"sheet": 1, "at": [0, 0], "text": "Edited"})).unwrap();

        let dir = std::env::temp_dir().join(format!("cc-document-markers-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let bad = dir.join("not-a-directory");
        std::fs::write(&bad, "file").unwrap();
        assert!(s.run("project.save", json!({"path": bad.join("p.ccprj")})).is_err());
        let changes = s.document_changes();
        assert_eq!(changes.sheets, [false, true]);
        assert_eq!(changes.boards, [false]);

        s.run("project.save", json!({"path": dir.join("p.ccprj")})).unwrap();
        assert_eq!(s.document_changes().sheets, [false, false]);
        s.undo();
        assert_eq!(s.document_changes().sheets, [false, true]);
        let _ = std::fs::remove_dir_all(dir);
    }
}
