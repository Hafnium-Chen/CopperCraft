//! Footprints that belong to a library and parts that link to them (#649).

use coppercraft_engine::Session;
use coppercraft_model::pcb;
use coppercraft_parts::cclib;
use serde_json::{Value, json};
use std::path::PathBuf;

fn run(s: &mut Session, id: &str, v: Value) -> Value {
    s.run(id, v.clone()).unwrap_or_else(|e| panic!("{id} {v}: {e}"))
}

fn refused(s: &mut Session, id: &str, v: Value) -> String {
    s.run(id, v).unwrap_err().to_string()
}

fn has(text: &str, words: &[&str]) {
    for w in words { assert!(text.contains(w), "`{w}` is not in: {text}") }
}

fn pads(f: &pcb::Footprint) -> usize {
    f.items.iter().filter(|i| matches!(i.kind, pcb::Kind::Pad(_))).count()
}

struct Bench { s: Session, dir: PathBuf }

impl Drop for Bench {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.dir); }
}

impl Bench {
    /// A saved project with a sheet and a board.
    fn new(name: &str) -> Bench {
        let dir = std::env::temp_dir().join(format!("coppercraft-footprints-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = coppercraft_engine::session();
        run(&mut s, "sch.sheet.add", json!({"name": "Main"}));
        run(&mut s, "pcb.board.add", json!({"name": "PCB1"}));
        run(&mut s, "project.save", json!({"path": dir.join("t.ccprj")}));
        Bench { s, dir }
    }
    fn lib(&self) -> cclib::Contents {
        cclib::read(&self.dir.join("t.cclib")).unwrap()
    }
    /// The project saved and opened again.
    fn reopened(&mut self) -> Session {
        run(&mut self.s, "project.save", json!({}));
        let mut s = coppercraft_engine::session();
        run(&mut s, "project.open", json!({"path": self.dir.join("t.ccprj")}));
        s
    }
    /// A saved two-pad footprint that no part uses.
    fn footprint(&mut self, name: &str) {
        run(&mut self.s, "footprint.new", json!({"name": name}));
        let id = format!("footprint:{name}");
        for x in ["-1mm", "1mm"] {
            run(&mut self.s, "part.pad.add", json!({"part": id, "at": [x, 0], "size": ["1mm", "1mm"]}));
        }
        run(&mut self.s, "footprint.save", json!({"footprint": name}));
        run(&mut self.s, "part.close", json!({"part": id}));
    }
    /// A saved and closed two-pin part linked to `footprint`.
    fn part(&mut self, id: &str, footprint: &str) {
        run(&mut self.s, "part.new", json!({"id": id, "prefix": "U"}));
        for (x, side) in [("-300mil", "left"), ("300mil", "right")] {
            run(&mut self.s, "part.pin.add", json!({"part": id, "at": [x, 0], "side": side}));
        }
        run(&mut self.s, "part.footprint.use", json!({"part": id, "from": footprint}));
        run(&mut self.s, "part.save", json!({"part": id}));
        run(&mut self.s, "part.close", json!({"part": id}));
    }
    fn place(&mut self, part: &str, designator: &str, x: &str) {
        run(&mut self.s, "sch.place.part", json!({"sheet": 0, "part": part, "at": [x, "2000mil"], "designator": designator}));
    }
}

#[test]
fn a_footprint_needs_no_part_and_stays_in_the_library() {
    let mut b = Bench::new("alone");
    b.footprint("LAND");
    let lib = b.lib();
    assert!(lib.parts.is_empty());
    assert_eq!((lib.footprints[0].name.as_str(), pads(&lib.footprints[0])), ("LAND", 2));
    let listed = run(&mut b.s, "footprint.list", json!({"query": "land", "library": "Project"}));
    assert_eq!((&listed["count"], &listed["footprints"][0]["parts"]), (&json!(1), &json!([])), "{listed}");
    // A part that has nothing to do with it is saved into the same file.
    b.part("OTHER", "RES-0603");
    b.place("OTHER", "U1", "2000mil");
    let mut s = b.reopened();
    assert_eq!(b.lib().footprints.len(), 1);
    assert_eq!(run(&mut s, "footprint.list", json!({"query": "land"}))["count"], 1);
    // And goes along with Save As.
    let copy = b.dir.join("copy");
    run(&mut b.s, "project.save_as", json!({"path": copy.join("c.ccprj")}));
    assert_eq!(cclib::read(&copy.join("c.cclib")).unwrap().footprints.len(), 1);
}

#[test]
fn saving_a_footprint_changes_every_part_that_links_to_it() {
    let mut b = Bench::new("link");
    b.footprint("LAND");
    b.part("A", "LAND");
    b.part("B", "LAND");
    b.part("C", "RES-0603");
    let other = b.s.library.get("C").unwrap().footprint.clone();
    assert!(b.lib().footprints.is_empty(), "linked, so not on its own");
    b.place("A", "U1", "2000mil");
    run(&mut b.s, "pcb.update_from_schematic", json!({}));
    // B is open, unchanged: it follows too.
    run(&mut b.s, "part.open", json!({"part": "B"}));
    let open = run(&mut b.s, "footprint.open", json!({"footprint": "LAND"}));
    assert_eq!(open["parts"], json!(["A", "B"]), "{open}");
    run(&mut b.s, "part.pad.add", json!({"part": "footprint:LAND", "at": [0, "2mm"], "size": ["1mm", "1mm"]}));
    let saved = run(&mut b.s, "footprint.save", json!({"footprint": "LAND"}));
    assert_eq!(saved["parts_updated"], json!(["A", "B"]), "{saved}");
    assert_eq!(saved["placed"], json!([{"board": 0, "designator": "U1"}]), "{saved}");
    for id in ["A", "B"] { assert_eq!(pads(&b.s.library.get(id).unwrap().footprint), 3, "{id}") }
    assert_eq!(b.s.library.get("C").unwrap().footprint, other);
    let b_open = b.s.editing.iter().find(|p| p.id == "B").unwrap();
    assert_eq!(pads(&b_open.footprint), 3);
    assert!(b.lib().parts.iter().filter(|p| p.id != "C").all(|p| pads(&p.footprint) == 3));
}

#[test]
fn a_copy_for_one_part_leaves_the_others() {
    let mut b = Bench::new("copy");
    b.footprint("LAND");
    b.part("A", "LAND");
    b.part("B", "LAND");
    run(&mut b.s, "part.open", json!({"part": "A"}));
    let copy = run(&mut b.s, "part.footprint.copy", json!({"part": "A"}));
    assert_eq!((&copy["footprint"], &copy["copy_of"]), (&json!("LAND-A"), &json!("LAND")), "{copy}");
    run(&mut b.s, "part.pad.add", json!({"part": "A", "at": [0, "2mm"], "size": ["1mm", "1mm"]}));
    let saved = run(&mut b.s, "part.save", json!({"part": "A"}));
    assert!(saved.get("shared_updated").is_none(), "{saved}");
    assert_eq!((pads(&b.s.library.get("A").unwrap().footprint), pads(&b.s.library.get("B").unwrap().footprint)), (3, 2));
    // The last part to leave a footprint leaves it in the library.
    run(&mut b.s, "part.open", json!({"part": "B"}));
    run(&mut b.s, "part.footprint.use", json!({"part": "B", "from": "A"}));
    let saved = run(&mut b.s, "part.save", json!({"part": "B"}));
    assert_eq!(saved["left_in_library"], "LAND", "{saved}");
    assert_eq!(b.lib().footprints.len(), 1);
}

#[test]
fn renaming_keeps_the_links_and_what_is_placed() {
    let mut b = Bench::new("rename");
    b.footprint("LAND");
    b.part("A", "LAND");
    b.place("A", "U1", "2000mil");
    run(&mut b.s, "pcb.update_from_schematic", json!({}));
    let out = run(&mut b.s, "footprint.rename", json!({"footprint": "LAND", "to": "PAD2"}));
    assert_eq!((&out["parts"], &out["placed"]), (&json!(["A"]), &json!(["U1"])), "{out}");
    assert_eq!(b.s.library.get("A").unwrap().footprint.name, "PAD2");
    assert_eq!(b.s.project.boards[0].components[0].footprint.name, "PAD2");
    let used = run(&mut b.s, "library.where_used", json!({"footprint": "PAD2"}));
    assert_eq!((used["schematic"].as_array().unwrap().len(), &used["out_of_date"]), (1, &json!(0)), "{used}");
    // An open footprint is renamed with its edits, and saves under the new name.
    run(&mut b.s, "footprint.open", json!({"footprint": "PAD2"}));
    run(&mut b.s, "part.pad.add", json!({"part": "footprint:PAD2", "at": [0, "2mm"], "size": ["1mm", "1mm"]}));
    run(&mut b.s, "footprint.rename", json!({"footprint": "PAD2", "to": "PAD3"}));
    let saved = run(&mut b.s, "part.save", json!({"part": "footprint:PAD3"}));
    assert_eq!(saved["parts_updated"], json!(["A"]), "{saved}");
    assert_eq!(b.lib().all_footprints().count(), 1);
    has(&refused(&mut b.s, "footprint.rename", json!({"footprint": "PAD3", "to": "R_0603_1608Metric"})), &["already", "Built-in"]);
}

#[test]
fn a_footprint_in_use_is_not_deleted() {
    let mut b = Bench::new("delete");
    b.footprint("LAND");
    b.footprint("SPARE");
    b.part("A", "LAND");
    has(&refused(&mut b.s, "footprint.delete", json!({"footprint": "LAND"})), &["LAND", "used by A", "part.footprint.use"]);
    // One given to a placed component only is in use too, reaches the board and is kept on save.
    b.place("A", "U1", "2000mil");
    run(&mut b.s, "sch.tools.footprint_manager.set", json!({"designators": ["U1"], "footprint": "SPARE"}));
    run(&mut b.s, "pcb.update_from_schematic", json!({}));
    assert_eq!(b.s.project.boards[0].components[0].footprint.name, "SPARE");
    has(&refused(&mut b.s, "footprint.delete", json!({"footprint": "SPARE"})), &["SPARE", "U1"]);
    let mut s = b.reopened();
    has(&refused(&mut s, "footprint.delete", json!({"footprint": "SPARE"})), &["U1"]);
    assert!(!run(&mut s, "design.check", json!({})).to_string().contains("which is not in the library"));
    run(&mut b.s, "sch.tools.footprint_manager.set", json!({"designators": ["U1"], "footprint": "LAND"}));
    run(&mut b.s, "footprint.delete", json!({"footprint": "SPARE"}));
    assert!(b.lib().footprints.is_empty());
    has(&refused(&mut b.s, "footprint.delete", json!({"footprint": "SPARE"})), &["no library has"]);
    has(&refused(&mut b.s, "footprint.delete", json!({"footprint": "R_0603_1608Metric"})), &["built in"]);
}

#[test]
fn a_name_with_two_meanings_is_never_guessed() {
    let mut b = Bench::new("twins");
    b.footprint("LAND");
    b.part("A", "LAND");
    // Another library with other pads under that name.
    let mut twin = b.s.library.get("A").unwrap().clone();
    twin.id = "TWIN".into();
    twin.footprint.items.pop();
    let team = b.dir.join("team.cclib");
    cclib::save(&team, &[twin]).unwrap();
    run(&mut b.s, "library.add", json!({"path": team}));
    let e = refused(&mut b.s, "footprint.open", json!({"footprint": "LAND"}));
    has(&e, &["2 footprints", "Project", "team", "TWIN"]);
    assert_eq!(run(&mut b.s, "footprint.open", json!({"footprint": "LAND", "part": "TWIN"}))["pads"], 1);
    // Linking to it from a project part would replace the project's own.
    run(&mut b.s, "part.new", json!({"id": "NEW"}));
    has(&refused(&mut b.s, "part.footprint.use", json!({"part": "NEW", "from": "TWIN"})), &["LAND", "used by A", "footprint.rename"]);
    assert!(b.s.editing.iter().find(|p| p.id == "NEW").unwrap().symbol_only());
}

#[test]
fn a_built_in_opens_as_a_copy_and_part_commands_refuse_a_footprint() {
    let mut b = Bench::new("builtin");
    let name = b.s.library.get("RES-0603").unwrap().footprint.name.clone();
    let open = run(&mut b.s, "footprint.open", json!({"footprint": name}));
    let id = open["part"].as_str().unwrap().to_string();
    assert_eq!(id, format!("footprint:{name}-EDIT"), "{open}");
    for (cmd, v) in [("part.pin.add", json!({"part": id, "at": [0, 0], "side": "left"})), ("part.set", json!({"part": id, "value": "1"})), ("part.footprint.use", json!({"part": id, "from": "RES-0805"}))] {
        has(&refused(&mut b.s, cmd, v), &["footprint open on its own"]);
    }
    run(&mut b.s, "part.save", json!({"part": id}));
    run(&mut b.s, "part.close", json!({"part": id}));
    let again = run(&mut b.s, "footprint.open", json!({"footprint": name}));
    assert!(again["part"] == json!(id) && again["note"].as_str().unwrap().contains("built in"), "{again}");
}

#[test]
fn a_library_copy_that_changed_since_is_not_saved_over() {
    let mut b = Bench::new("stale");
    b.footprint("LAND");
    b.part("A", "LAND");
    run(&mut b.s, "footprint.open", json!({"footprint": "LAND"}));
    run(&mut b.s, "part.open", json!({"part": "A"}));
    run(&mut b.s, "part.pad.add", json!({"part": "A", "at": [0, "2mm"], "size": ["1mm", "1mm"]}));
    run(&mut b.s, "part.save", json!({"part": "A"}));
    has(&refused(&mut b.s, "footprint.save", json!({"footprint": "LAND"})), &["changed", "replace"]);
    assert_eq!(pads(&b.lib().parts[0].footprint), 3);
    run(&mut b.s, "footprint.save", json!({"footprint": "LAND", "replace": true}));
    assert_eq!(pads(&b.lib().parts[0].footprint), 2);
}
