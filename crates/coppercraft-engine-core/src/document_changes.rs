//! In-memory save baselines used by the editor's per-document markers.

use crate::Session;
use coppercraft_model::{Id, Project, Shared, pcb, sch};
use coppercraft_parts::Part;
use std::collections::HashMap;

#[derive(Clone, Default)]
pub struct Baseline {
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

    /// Whether `track_document_saves` was called, as the editor does.
    pub fn tracks_document_saves(&self) -> bool {
        self.document_baseline.is_some()
    }

    pub fn record_saved_documents(&mut self) {
        if let Some(base) = &mut self.document_baseline {
            base.capture(Some(&self.project));
        }
    }

    pub fn restore_document_baseline(&mut self, saved: Option<&Project>) {
        if let Some(base) = &mut self.document_baseline {
            base.capture(saved);
        }
    }

    pub fn record_saved_part(&mut self, part: &Part) {
        if let Some(base) = &mut self.document_baseline {
            base.parts.insert(part.id.clone(), part.clone());
            base.revision = base.revision.wrapping_add(1);
        }
    }

    /// Change the saved copy an open part is compared with, as when another save changed its footprint.
    pub fn update_saved_part(&mut self, id: &str, change: impl FnOnce(&mut Part)) {
        if let Some(base) = &mut self.document_baseline
            && let Some(mut part) = base.parts.remove(id)
        {
            change(&mut part);
            base.parts.insert(part.id.clone(), part);
            base.revision = base.revision.wrapping_add(1);
        }
    }

    /// The copy an open part is compared with: what it was when opened or last saved.
    pub fn saved_part(&self, id: &str) -> Option<&Part> {
        self.document_baseline.as_ref()?.parts.get(id)
    }

    /// The open parts with edits that no library file has yet. A session that does not track
    /// saves (`track_document_saves`) cannot tell, so every open part counts.
    pub fn edited_parts(&self) -> Vec<&Part> {
        let Some(base) = &self.document_baseline else { return self.editing.iter().collect() };
        self.editing.iter().filter(|part| base.parts.get(&part.id) != Some(part)).collect()
    }

    /// Did `was`, the open parts of before, get an edit no library file has? Opening a part
    /// or a footprint and closing it again are none.
    pub(crate) fn part_edited_since(&self, was: &[Part]) -> bool {
        self.editing != was && if self.tracks_document_saves() { self.edited_parts().into_iter().any(|p| !was.contains(p)) } else { true }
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
