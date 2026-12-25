use super::super::super::recovery::After;
use super::super::tests::{bench, pads};
use super::*;

/// `bench` with A placed as U1 and B as U2, and LAND open from A.
fn open(name: &str) -> (Shell, std::path::PathBuf) {
    let (mut s, dir) = bench(name);
    for (part, d, x) in [("A", "U1", "0mil"), ("B", "U2", "2000mil")] {
        s.session.run("sch.place.part", json!({"sheet": 0, "part": part, "at": [x, 0], "designator": d})).unwrap();
    }
    s.session.run("pcb.update_from_schematic", json!({"board": 0})).unwrap();
    s.lib_edit_footprint("A");
    (s, dir)
}

fn add_pad(s: &mut Shell, id: &str, x: &str) {
    s.session.run("part.pad.add", json!({"part": id, "at": [x, 0], "size": ["1mm", "1mm"]})).unwrap();
}

/// The footprint a library part has, and its number of pads.
fn of(s: &Shell, id: &str) -> (String, usize) {
    let f = &s.session.library.get(id).unwrap().footprint;
    (f.name.clone(), pads(f))
}

fn answer(s: &mut Shell, a: Answer) {
    s.fp_save_answer(&egui::Context::default(), a);
}

const LAND: &str = "footprint:LAND";

#[test]
fn save_for_all_asks_once_and_undo_takes_back_the_edit() {
    let (mut s, dir) = open("save-all");
    // Unchanged: nothing to ask.
    s.dispatch("app.save");
    assert!(s.pn.fp_save.is_none());
    add_pad(&mut s, LAND, "3mm");
    s.dispatch("app.save");
    let q = s.pn.fp_save.as_ref().expect("two parts link to it");
    assert_eq!(q.saving.parts.iter().map(|u| u.part.as_str()).collect::<Vec<_>>(), ["A", "B"]);
    assert_eq!((q.name.as_str(), q.copy_for.as_deref(), &q.placed[..]), ("LAND", Some("A"), &["U1".to_string(), "U2".into()][..]));
    assert!(q.saving.changes.iter().any(|c| c.what.starts_with("Pad")));
    assert_eq!(of(&s, "A").1, 1, "nothing is saved until the answer");
    answer(&mut s, Answer::ForAll);
    assert!(s.pn.fp_save.is_none());
    assert_eq!((of(&s, "A"), of(&s, "B")), (("LAND".into(), 2), ("LAND".into(), 2)));
    // The second save asks nothing.
    add_pad(&mut s, LAND, "6mm");
    s.dispatch("app.save");
    assert!(s.pn.fp_save.is_none());
    assert_eq!(of(&s, "B").1, 3);
    // Undo takes back the edit in the open footprint; the library keeps what was saved.
    s.session.undo();
    assert_eq!((pads(&s.pe_active().unwrap().0.footprint), of(&s, "B").1), (2, 3));
    // Closed and opened again, it asks again.
    s.session.run("part.close", json!({"part": LAND})).unwrap();
    s.lib_edit_footprint("A");
    add_pad(&mut s, LAND, "9mm");
    s.dispatch("app.save");
    assert!(s.pn.fp_save.is_some());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_copy_leaves_the_other_parts_and_is_one_undo_step() {
    let (mut s, dir) = open("save-copy");
    add_pad(&mut s, LAND, "3mm");
    s.dispatch("app.save");
    answer(&mut s, Answer::Copy);
    assert!(s.pn.fp_save.is_none());
    assert_eq!((of(&s, "A"), of(&s, "B")), (("LAND-A".into(), 2), ("LAND".into(), 1)));
    assert_eq!(s.pe_active().unwrap().0.id, "A");
    assert!(!s.session.editing.iter().any(|p| p.id == LAND));
    // One part uses the copy: no question.
    add_pad(&mut s, "A", "6mm");
    s.dispatch("app.save");
    assert!(s.pn.fp_save.is_none());
    assert_eq!(of(&s, "A").1, 3);
    // One undo for that pad, and one for the copy: the shared one is open again with its edit.
    s.session.undo();
    s.session.undo();
    let open: Vec<(&str, usize)> = s.session.editing.iter().map(|p| (p.id.as_str(), pads(&p.footprint))).collect();
    assert_eq!(open, [(LAND, 2)]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn cancel_changes_nothing_and_the_next_save_asks_again() {
    let (mut s, dir) = open("save-cancel");
    add_pad(&mut s, LAND, "3mm");
    s.dispatch("app.save");
    let before = s.session.editing.clone();
    answer(&mut s, Answer::Cancel);
    assert!(s.pn.fp_save.is_none());
    assert_eq!((of(&s, "A").1, of(&s, "B").1), (1, 1));
    assert!(s.session.editing == before && s.session.document_changes().parts.iter().any(|c| c.1));
    s.dispatch("app.save");
    assert!(s.pn.fp_save.is_some());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn one_user_or_a_change_to_the_symbol_alone_asks_nothing() {
    let (mut s, dir) = bench("save-one");
    s.session.run("part.open", json!({"part": "A"})).unwrap();
    s.session.run("part.pin.add", json!({"part": "A", "at": [0, "100mil"], "side": "left", "number": "2"})).unwrap();
    s.lib_show("A", DocKind::Pcb);
    s.dispatch("app.save");
    assert!(s.pn.fp_save.is_none());
    s.session.run("part.close", json!({"part": "A"})).unwrap();
    s.lib_edit_footprint("A");
    s.fp_copy_for("A");
    s.dispatch("app.save");
    // B alone is left on LAND.
    s.lib_edit_footprint("B");
    add_pad(&mut s, LAND, "3mm");
    s.dispatch("app.save");
    assert!(s.pn.fp_save.is_none());
    assert_eq!((of(&s, "A").1, of(&s, "B").1), (1, 2));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_parts_own_tab_asks_too() {
    let (mut s, dir) = bench("save-own");
    s.session.run("part.open", json!({"part": "B"})).unwrap();
    add_pad(&mut s, "B", "3mm");
    s.lib_show("B", DocKind::Pcb);
    s.dispatch("app.save");
    assert_eq!(s.pn.fp_save.as_ref().unwrap().copy_for.as_deref(), Some("B"));
    answer(&mut s, Answer::Copy);
    assert_eq!((of(&s, "A"), of(&s, "B")), (("LAND".into(), 1), ("LAND-B".into(), 2)));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn closing_the_tab_asks_and_then_closes() {
    for a in [Answer::ForAll, Answer::Copy, Answer::Cancel] {
        let (mut s, dir) = open(&format!("save-close-{a:?}"));
        add_pad(&mut s, LAND, "3mm");
        let key = s.docs[s.active].key.clone();
        s.guard(After::Tabs(vec![key.clone()]));
        s.guard_save(&egui::Context::default());
        assert!(s.pn.fp_save.is_some() && s.quit_or_replace_waiting());
        answer(&mut s, a);
        assert!(s.pn.fp_save.is_none() && !s.quit_or_replace_waiting());
        assert_eq!(s.docs.iter().any(|d| d.key == key), a == Answer::Cancel);
        assert_eq!(s.session.editing.len(), usize::from(a == Answer::Cancel), "{a:?}");
        let want = match a {
            Answer::ForAll => [("LAND", 2), ("LAND", 2)],
            Answer::Copy => [("LAND-A", 2), ("LAND", 1)],
            Answer::Cancel => [("LAND", 1), ("LAND", 1)],
        };
        assert_eq!([of(&s, "A"), of(&s, "B")], want.map(|(n, p)| (n.to_string(), p)), "{a:?}");
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn save_all_waits_for_the_answer() {
    let (mut s, dir) = open("save-everything");
    add_pad(&mut s, LAND, "3mm");
    assert!(!s.save_all_now());
    assert!(s.session.dirty);
    answer(&mut s, Answer::ForAll);
    assert!(!s.session.dirty);
    assert_eq!(of(&s, "B").1, 2);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn counts_read_as_words() {
    assert_eq!([parts_count(2), parts_count(9), parts_count(10)], ["Two parts", "Nine parts", "10 parts"]);
}
