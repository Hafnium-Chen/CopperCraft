//! Design > Navigate Hierarchy and Synchronize Sheet Entries and Ports: go down from a sheet
//! symbol to its sheet, up from a sheet to the symbol that stands for it, and make the entries
//! and ports agree. Tools > Cross Probe: from the selected parts to their footprints on the board.

use super::super::{DocKind, Shell};
use crate::view;
use coppercraft_engine::Sel;
use coppercraft_model::geom::Point;
use coppercraft_model::{Project, sch};
use egui::pos2;
use serde_json::json;

/// The sheet symbol (sheet, id) on another sheet whose child is sheet `child`, preferring one on `near`.
pub fn parent_of(p: &Project, child: usize) -> Option<(usize, u64)> {
    p.sheets.iter().enumerate().flat_map(|(si, sh)| sh.items.iter().map(move |i| (si, i))).find_map(|(si, i)| match &i.kind {
        sch::Kind::SheetSymbol(ss) if si != child && coppercraft_connect::child_sheet(p, ss) == Some(child) => Some((si, i.id.0)),
        _ => None,
    })
}

/// The child sheet of the selected sheet symbol on `sheet`, or of its only one.
pub fn child_of(p: &Project, sheet: usize, sel: &[Sel]) -> Option<usize> {
    let sh = p.sheets.get(sheet)?;
    let symbols: Vec<&sch::Item> = sh.items.iter().filter(|i| matches!(i.kind, sch::Kind::SheetSymbol(_))).collect();
    let picked = symbols.iter().find(|i| sel.contains(&Sel::Sheet { sheet, id: i.id.0 })).or(if symbols.len() == 1 { symbols.first() } else { None })?;
    let sch::Kind::SheetSymbol(ss) = &picked.kind else { return None };
    coppercraft_connect::child_sheet(p, ss)
}

impl Shell {
    pub(in crate::shell) fn sch_nav_command(&mut self, command: &str) -> bool {
        // Edit > Parameter Manager and Tools > Parameter Manager open the panel.
        if command == "edit.parameter_manager" || command == "sch.tools.parameter_manager" {
            self.show_panel("view.panel.parameter_manager");
            return true;
        }
        let Some(sheet) = self.sheet_index() else { return false };
        match command {
            "sch.design.navigate_hierarchy.down_hierarchy" => self.nav_down(sheet),
            "sch.design.navigate_hierarchy.up_hierarchy" => self.nav_up(sheet),
            "sch.design.navigate_hierarchy.up_down_hierarchy" => {
                if child_of(&self.session.project, sheet, &self.session.selection).is_some() {
                    self.nav_down(sheet)
                } else {
                    self.nav_up(sheet)
                }
            }
            "sch.design.synchronize_sheet_entries_and_ports" => {
                if let Some(v) = self.engine("sch.design.synchronize_sheet_entries_and_ports", json!({})) {
                    let n = |k: &str| v[k].as_array().map_or(0, Vec::len);
                    self.messages.push(format!("Synchronize: {} sheet entries and {} ports added, {} left unmatched", n("entries_added"), n("ports_added"), n("unmatched")));
                    for u in v["unmatched"].as_array().into_iter().flatten() {
                        self.messages.push(format!("  {}: {}", u["symbol"].as_str().unwrap_or("?"), u["problem"].as_str().unwrap_or("")));
                    }
                }
            }
            "sch.tools.cross_probe" | "sch.tools.cross_probe_to_pcb" | "sch.tools.select_pcb_components" => self.nav_to_board(),
            _ => return false,
        }
        true
    }

    /// Select the footprints of the selected schematic parts and show them on their board.
    fn nav_to_board(&mut self) {
        let parts: Vec<Sel> = super::super::cross::counterparts(&self.session.project, &self.session.selection).into_iter().filter(|s| matches!(s, Sel::Board { .. })).collect();
        let Some(&Sel::Board { board, id }) = parts.first() else {
            self.messages.push("Cross Probe: select parts on the sheet first; their footprints are found on the board by designator (Update PCB if they are not there yet)".into());
            return;
        };
        self.engine("edit.select", json!({"items": parts}));
        let Some(d) = self.docs.iter().position(|d| d.kind == DocKind::Pcb && d.index == board) else {
            self.messages.push("Cross Probe: the board is closed; open it from the Projects panel".into());
            return;
        };
        self.active = d;
        if let Some(c) = self.session.project.boards[board].components.iter().find(|c| c.id.0 == id) {
            let at = c.placement.at;
            let doc = &mut self.docs[d];
            doc.centre = pos2(at.x as f32 / view::NM_PER_MIL, at.y as f32 / view::NM_PER_MIL);
            doc.fit = None;
        }
        self.messages.push(format!("Cross Probe: {} footprint{} selected on the board", parts.len(), if parts.len() == 1 { "" } else { "s" }));
    }

    fn nav_down(&mut self, sheet: usize) {
        match child_of(&self.session.project, sheet, &self.session.selection) {
            Some(c) => self.nav_show(c, None),
            None => self.messages.push("Down Hierarchy: select a sheet symbol first (its sheet opens)".into()),
        }
    }

    fn nav_up(&mut self, sheet: usize) {
        let Some((parent, id)) = parent_of(&self.session.project, sheet) else {
            self.messages.push(format!("Up Hierarchy: no sheet symbol stands for {} (it is a top sheet)", self.session.project.sheets[sheet].name));
            return;
        };
        let at = self.session.project.sheets[parent].items.iter().find(|i| i.id.0 == id).and_then(|i| match &i.kind {
            sch::Kind::SheetSymbol(ss) => Some(Point { x: ss.at.x + ss.size.x / 2, y: ss.at.y - ss.size.y / 2 }),
            _ => None,
        });
        self.engine("edit.select", json!({"items": [{"in": "sheet", "sheet": parent, "id": id}]}));
        self.nav_show(parent, at);
    }

    /// Make sheet `i` the active document, centred on `at` when given.
    fn nav_show(&mut self, i: usize, at: Option<Point>) {
        let Some(d) = self.docs.iter().position(|d| d.kind == DocKind::Schematic && d.index == i) else {
            let name = self.session.project.sheets.get(i).map_or("?", |s| s.name.as_str()).to_string();
            self.messages.push(format!("{name} is closed: open it from the Projects panel"));
            return;
        };
        self.active = d;
        if let Some(at) = at {
            let doc = &mut self.docs[d];
            doc.centre = pos2(at.x as f32 / view::NM_PER_MIL, at.y as f32 / view::NM_PER_MIL);
            doc.fit = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use coppercraft_engine::Session;

    #[test]
    fn up_and_down_find_each_other() {
        let mut s = Session::default();
        s.run("sch.sheet.add", json!({"name": "Main"})).unwrap();
        s.run("sch.sheet.add", json!({"name": "Power"})).unwrap();
        s.run("sch.place.port", json!({"sheet": 1, "at": ["500mil", "1000mil"], "name": "VIN"})).unwrap();
        let id = s.run("sch.place.sheet_symbol", json!({"sheet": 0, "at": ["1000mil", "3000mil"], "child_sheet": "Power"})).unwrap()["id"].as_u64().unwrap();
        assert_eq!(parent_of(&s.project, 1), Some((0, id)));
        assert_eq!(parent_of(&s.project, 0), None);
        assert_eq!(child_of(&s.project, 0, &[]), Some(1), "the only symbol needs no selection");
        assert_eq!(child_of(&s.project, 1, &[]), None);
    }
}
