//! Tests of the session (coppercraft-engine-core) that need the commands.

mod turn {
    use crate::{Session, UNDO_LIMIT};
    use serde_json::json;

    fn add(s: &mut Session, name: &str) {
        s.run("pcb.board.add", json!({"name": name})).unwrap();
    }
    fn titles(s: &Session) -> Vec<String> {
        s.history().0.into_iter().map(String::from).collect()
    }

    #[test]
    fn a_turn_undoes_as_one_step_and_redoes_as_one() {
        let mut s = crate::session();
        add(&mut s, "Mine");
        let before = s.project.clone();
        s.begin_turn("Agent: two boards");
        s.in_turn(|s| add(s, "A"));
        s.in_turn(|s| add(s, "B"));
        assert_eq!((s.history().0.len(), s.turn_steps()), (3, (2, 0)));
        s.in_turn(|s| s.undo());
        assert_eq!(s.turn_steps(), (1, 1));
        s.in_turn(|s| s.redo());
        s.end_turn();
        let after = s.project.clone();
        assert_eq!(titles(&s)[1..], ["Agent: two boards"]);
        assert_eq!(s.undo().as_deref(), Some("Agent: two boards"));
        assert_eq!(s.project.boards, before.boards);
        s.redo();
        assert_eq!(s.project.boards, after.boards);
    }

    #[test]
    fn a_change_the_person_makes_stays_its_own_step() {
        let mut s = crate::session();
        s.begin_turn("Agent: x");
        s.in_turn(|s| add(s, "A"));
        add(&mut s, "Mine");
        assert_eq!(s.turn_steps(), (0, 0));
        s.in_turn(|s| add(s, "B"));
        s.in_turn(|s| add(s, "C"));
        s.end_turn();
        let t = titles(&s);
        assert_eq!((t.len(), &*t[0], &*t[2]), (3, "Agent: x", "Agent: x"));
        assert_ne!(t[1], "Agent: x");
    }

    #[test]
    fn a_turn_longer_than_the_history_still_undoes_to_its_start() {
        let mut s = crate::session();
        add(&mut s, "Mine");
        let before = s.project.boards.clone();
        s.begin_turn("Agent: many");
        for i in 0..UNDO_LIMIT + 5 {
            s.in_turn(|s| add(s, &format!("B{i}")));
        }
        assert_eq!(s.history().0.len(), UNDO_LIMIT);
        s.end_turn();
        s.undo();
        assert_eq!(s.project.boards, before);
    }
}

mod document_changes {
    
    use serde_json::json;

    #[test]
    fn saving_a_shared_footprint_brings_an_open_copy_along() {
        let dir = std::env::temp_dir().join(format!("cc-shared-markers-{}", std::process::id()));
        let path = dir.join("parts.cclib");
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = crate::session();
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
        assert_eq!(s.document_changes().parts, [(false, false), (false, false)]);
        assert_eq!(s.editing[0].footprint, s.editing[1].footprint);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn opening_a_part_or_footprint_leaves_the_project_saved() {
        let mut s = crate::session();
        s.track_document_saves();
        let open = [("part.open", json!({"part": "RES-0603"})), ("footprint.open", json!({"footprint": "R_0603_1608Metric", "as": "MINE"}))];
        s.run(open[0].0, open[0].1.clone()).unwrap();
        assert!(!s.dirty, "opened");
        s.undo().unwrap();
        s.redo().unwrap();
        s.run("part.close", json!({"part": "RES-0603-EDIT"})).unwrap();
        assert!(!s.dirty && s.can_undo().is_some(), "closed");
        // An edit, and a new footprint, are not saved yet.
        s.run(open[0].0, open[0].1.clone()).unwrap();
        s.run("part.pad.set", json!({"part": "RES-0603-EDIT", "pad": "1", "at": ["10mm", "2mm"]})).unwrap();
        assert!(s.dirty, "edited");
        s.dirty = false;
        s.run(open[1].0, open[1].1.clone()).unwrap();
        assert!(s.dirty, "a new copy");
    }

    #[test]
    fn tab_close_saves_symbol_and_shared_footprint_edits_together() {
        let dir = std::env::temp_dir().join(format!("cc-shared-close-{}", std::process::id()));
        let path = dir.join("parts.cclib");
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = crate::session();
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
        let mut s = crate::session();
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

mod messages {
    use serde_json::json;

    #[test]
    fn session_results_carry_the_message() {
        let mut s = crate::session_with(coppercraft_model::Project::new("t"));
        assert_eq!(s.run("edit.undo", json!({})).unwrap()["message"], "Nothing to undo");
    }
}
