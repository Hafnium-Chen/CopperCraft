//! Undo snapshots and drag previews share every document an edit leaves alone (#107).

use coppercraft_engine::Session;
use coppercraft_model::Shared;
use serde_json::json;

fn two_sheets_and_a_board() -> Session {
    let mut s = Session::default();
    s.run("sch.sheet.add", json!({"name": "A"})).unwrap();
    s.run("sch.sheet.add", json!({"name": "B"})).unwrap();
    s.run("pcb.board.add", json!({"name": "Main"})).unwrap();
    s
}

#[test]
fn an_edit_copies_only_what_it_changes_and_undo_restores_the_shared_original() {
    let mut s = two_sheets_and_a_board();
    let before = s.project.clone();
    s.run("sch.place.wire", json!({"sheet": 0, "points": [["1000mil", "1000mil"], ["1500mil", "1000mil"]]})).unwrap();
    assert!(!Shared::same(&before.sheets[0], &s.project.sheets[0]));
    assert!(Shared::same(&before.sheets[1], &s.project.sheets[1]));
    assert!(Shared::same(&before.boards[0], &s.project.boards[0]));
    s.undo().unwrap();
    assert!(Shared::same(&before.sheets[0], &s.project.sheets[0]), "the undo snapshot is the original sheet, not a copy");

    // Within a sheet, the objects an edit leaves alone stay shared too.
    s.run("sch.place.wire", json!({"sheet": 0, "points": [["0mil", "0mil"], ["500mil", "0mil"]]})).unwrap();
    let before = s.project.clone();
    s.run("sch.place.wire", json!({"sheet": 0, "points": [["0mil", "500mil"], ["500mil", "500mil"]]})).unwrap();
    let (was, now) = (&before.sheets[0].items, &s.project.sheets[0].items);
    assert_eq!(now.len(), was.len() + 1);
    assert!(was.iter().all(|w| now.iter().any(|n| Shared::same(w, n))));

    let before = s.project.clone();
    s.run("pcb.place.line", json!({"board": 0, "layer": 0, "points": [["1000mil", "1000mil"], ["1500mil", "1000mil"]], "width": "10mil"})).unwrap();
    assert!(Shared::same(&before.sheets[0], &s.project.sheets[0]) && Shared::same(&before.sheets[1], &s.project.sheets[1]));
    let (was, now) = (&before.boards[0].items, &s.project.boards[0].items);
    assert_eq!(now.len(), was.len() + 1);
    assert!(was.iter().all(|w| now.iter().any(|n| Shared::same(w, n))));
}

#[test]
fn a_preview_returns_the_edited_copy_and_leaves_the_session_alone() {
    let mut s = two_sheets_and_a_board();
    let (before, edits) = (s.project.clone(), s.edits);
    let p = s.preview("sch.place.wire", json!({"sheet": 1, "points": [["0mil", "0mil"], ["500mil", "0mil"]]})).unwrap();
    assert_eq!(p.sheets[1].items.len(), before.sheets[1].items.len() + 1);
    assert!(Shared::same(&p.sheets[0], &before.sheets[0]) && Shared::same(&p.boards[0], &before.boards[0]));
    assert!(Shared::same(&s.project.sheets[1], &before.sheets[1]));
    assert_eq!(s.edits, edits);
    assert_eq!(s.undo().as_deref(), Some("Add Board"), "a preview adds no undo step");
    assert!(s.preview("sch.place.wire", json!({"sheet": 9, "points": [["0mil", "0mil"], ["1mil", "0mil"]]})).is_err());
}

/// Only drags and placements preview: undo, save and the like are refused and change nothing.
#[test]
fn a_preview_refuses_commands_with_other_effects() {
    let mut s = two_sheets_and_a_board();
    let dir = std::env::temp_dir().join(format!("cc-preview-{}", std::process::id()));
    let path = dir.join("p.ccprj");
    for (id, params) in [("edit.undo", json!({})), ("edit.redo", json!({})), ("project.save", json!({"path": path.to_string_lossy()}))] {
        let e = s.preview(id, params).unwrap_err().to_string();
        assert!(e.contains("cannot be previewed"), "{id}: {e}");
    }
    assert!(!path.exists(), "nothing written");
    assert_eq!(s.undo().as_deref(), Some("Add Board"), "the history is as it was");
}
