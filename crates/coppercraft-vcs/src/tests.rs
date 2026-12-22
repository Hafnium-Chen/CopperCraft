use super::*;

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("coppercraft-vcs-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d.canonicalize().unwrap()
}

fn status(r: &Repo) -> Vec<(String, FileStatus)> {
    r.status().unwrap().into_iter().map(|c| (c.path, c.status)).collect()
}

#[test]
fn discard_stays_in_the_project_folder() {
    let d = scratch("shared");
    let mut r = init(&d).unwrap();
    let files = ["firmware/main.c", "hw/board/a.ccsch", "hw/board/gone.ccpcb", "hw/board2/a.ccsch"];
    for f in files {
        std::fs::create_dir_all(d.join(f).parent().unwrap()).unwrap();
        std::fs::write(d.join(f), "one\n").unwrap();
    }
    r.commit_all("first").unwrap();
    for f in files {
        std::fs::write(d.join(f), "two\n").unwrap();
    }
    std::fs::remove_file(d.join("hw/board/gone.ccpcb")).unwrap();
    let restored: Vec<String> = r.discard(&d.join("hw/board")).unwrap().into_iter().map(|c| c.path).collect();
    assert_eq!(restored, ["hw/board/a.ccsch", "hw/board/gone.ccpcb"]);
    let read = |f: &str| std::fs::read(d.join(f)).unwrap();
    assert_eq!((read(files[1]), read(files[2])), (b"one\n".to_vec(), b"one\n".to_vec()));
    assert_eq!((read(files[0]), read(files[3])), (b"two\n".to_vec(), b"two\n".to_vec()));
    // A project at the root still restores everything.
    assert_eq!(r.discard(&d).unwrap().len(), 2);
    assert!(status(&r).is_empty());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn init_commit_status_log_read_discard_tag() {
    let d = scratch("ops");
    let mut r = init(&d).unwrap();
    assert_eq!(std::fs::read_to_string(d.join(".gitignore")).unwrap(), GITIGNORE);
    std::fs::write(d.join("a.ccsch"), "one\n").unwrap();
    std::fs::create_dir_all(d.join("models")).unwrap();
    std::fs::write(d.join("models/m.step"), "step").unwrap();
    std::fs::create_dir_all(d.join("Project Outputs")).unwrap();
    std::fs::write(d.join("Project Outputs/x.gbr"), "g").unwrap();
    assert_eq!(
        status(&r),
        vec![(".gitattributes".into(), FileStatus::Added), (".gitignore".into(), FileStatus::Added), ("a.ccsch".into(), FileStatus::Added), ("models/m.step".into(), FileStatus::Added)]
    );
    let first = r.commit_all("first").unwrap();
    assert_eq!(first.files.len(), 4);
    assert!(!first.author.is_empty());
    assert!(status(&r).is_empty());
    assert!(r.commit_all("again").unwrap_err().to_string().contains("nothing changed"));

    std::fs::write(d.join("a.ccsch"), "two\n").unwrap();
    std::fs::write(d.join("b.ccpcb"), "b\n").unwrap();
    std::fs::remove_file(d.join("models/m.step")).unwrap();
    assert_eq!(
        status(&r),
        vec![("a.ccsch".into(), FileStatus::Modified), ("b.ccpcb".into(), FileStatus::Added), ("models/m.step".into(), FileStatus::Deleted)]
    );
    let restored = r.discard(&d).unwrap();
    assert_eq!(restored.len(), 2);
    assert_eq!(std::fs::read_to_string(d.join("a.ccsch")).unwrap(), "one\n");
    assert!(d.join("models/m.step").exists() && d.join("b.ccpcb").exists(), "added files are kept");

    std::fs::write(d.join("a.ccsch"), "two\n").unwrap();
    let second = r.commit_all("second\n\nmore words").unwrap();
    assert_eq!(second.files, vec![
        FileChange { path: "a.ccsch".into(), status: FileStatus::Modified },
        FileChange { path: "b.ccpcb".into(), status: FileStatus::Added }
    ]);
    let log = r.log(10).unwrap();
    assert_eq!(log.iter().map(|c| c.message.as_str()).collect::<Vec<_>>(), ["second\n\nmore words", "first"]);
    assert_eq!(r.log(1).unwrap().len(), 1);
    assert_eq!(r.read_at("HEAD~1", "a.ccsch").unwrap(), b"one\n");
    assert_eq!(r.read_at(&first.short, "a.ccsch").unwrap(), b"one\n");
    assert!(r.read_at("HEAD", "nope").unwrap_err().to_string().contains("not in revision"));

    assert_eq!(r.tag("v1", None).unwrap(), second.id);
    assert_eq!(r.read_at("v1", "a.ccsch").unwrap(), b"two\n");
    assert!(r.tag("v1", None).is_err());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn opening_outside_a_repository_says_how_to_fix() {
    let d = scratch("none");
    let e = open(&d).err().unwrap().to_string();
    assert!(e.contains("vcs.init"), "{e}");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn millimetres_read_well() {
    assert_eq!(diff::mm(2_000_000.0), "2.0");
    assert_eq!(diff::mm(250_000.0), "0.25");
    assert_eq!(diff::mm(400_000.0), "0.4");
}

mod merging {
    use crate::merge::merge;

    const BASE: &str = "{\"format\":\"ccprj 1\",\"name\":\"P\",\"next_id\":10}
{\"component\":{\"id\":1,\"designator\":\"J1\",\"x\":0}}
{\"component\":{\"id\":2,\"designator\":\"C1\",\"x\":0}}
{\"component\":{\"id\":3,\"designator\":\"R1\",\"x\":0}}
";

    fn edit(text: &str, from: &str, to: &str) -> String {
        assert!(text.contains(from));
        text.replacen(from, to, 1)
    }

    #[test]
    fn neighbouring_objects_merge() {
        let ours = edit(BASE, "\"C1\",\"x\":0", "\"C1\",\"x\":5");
        let theirs = edit(BASE, "\"R1\",\"x\":0", "\"R1\",\"x\":7");
        let m = merge(BASE, &ours, &theirs);
        assert!(m.conflicts.is_empty(), "{:?}", m.conflicts);
        assert!(m.text.contains("\"C1\",\"x\":5") && m.text.contains("\"R1\",\"x\":7"), "{}", m.text);
    }

    #[test]
    fn same_object_changed_twice_conflicts_and_says_which() {
        let ours = edit(BASE, "\"R1\",\"x\":0", "\"R1\",\"x\":5");
        let theirs = edit(BASE, "\"R1\",\"x\":0", "\"R1\",\"x\":7");
        let m = merge(BASE, &ours, &theirs);
        assert_eq!(m.conflicts, ["component 3 (R1) was changed differently on both sides"]);
        assert!(m.text.contains("<<<<<<< ours\n") && m.text.contains(">>>>>>> theirs\n"));
    }

    #[test]
    fn both_sides_adding_keeps_both_with_fresh_ids_and_the_larger_next_id() {
        let ours = edit(BASE, "\"next_id\":10", "\"next_id\":11") + "{\"component\":{\"id\":10,\"designator\":\"D1\",\"x\":0}}\n";
        let theirs = edit(BASE, "\"next_id\":10", "\"next_id\":12") + "{\"component\":{\"id\":10,\"designator\":\"D2\",\"x\":0}}\n";
        let m = merge(BASE, &ours, &theirs);
        assert!(m.conflicts.is_empty(), "{:?}", m.conflicts);
        assert!(m.text.contains("\"next_id\":12"));
        assert!(m.text.contains("{\"id\":10,\"designator\":\"D1\"") && m.text.contains("{\"id\":11,\"designator\":\"D2\""), "{}", m.text);
    }

    #[test]
    fn deleting_what_the_other_side_changed_conflicts() {
        let ours = BASE.replace("{\"component\":{\"id\":2,\"designator\":\"C1\",\"x\":0}}\n", "");
        let theirs = edit(BASE, "\"C1\",\"x\":0", "\"C1\",\"x\":1");
        let m = merge(BASE, &ours, &theirs);
        assert_eq!(m.conflicts, ["component 2 (C1) was deleted on our side and changed on theirs"]);
    }
}

/// A release commits its ignored outputs folder; later revisions keep those files, other
/// outputs stay ignored, and the release tags are listed newest first.
#[test]
fn release_outputs_are_committed_kept_and_tagged() {
    let d = scratch("release");
    let mut r = init(&d).unwrap();
    std::fs::write(d.join("a.ccsch"), "one\n").unwrap();
    r.commit_all("first").unwrap();
    std::fs::create_dir_all(d.join("Project Outputs/v1")).unwrap();
    std::fs::write(d.join("Project Outputs/v1/fab.zip"), "zip").unwrap();
    std::fs::write(d.join("Project Outputs/scratch.gbr"), "g").unwrap();
    assert!(status(&r).is_empty(), "outputs are ignored");
    let c = r.commit_including("Release v1", &["Project Outputs/v1"]).unwrap();
    assert_eq!(c.files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["Project Outputs/v1/fab.zip"]);
    r.tag("release/v1", None).unwrap();
    assert!(status(&r).is_empty());
    std::fs::write(d.join("a.ccsch"), "two\n").unwrap();
    let next = r.commit_all("second").unwrap();
    assert_eq!(next.files.len(), 1, "the release files stay in later revisions");
    assert_eq!(r.read_at("HEAD", "Project Outputs/v1/fab.zip").unwrap(), b"zip");
    r.tag("release/v2", None).unwrap();
    r.tag("other", None).unwrap();
    let tags: Vec<String> = r.tags("release/").unwrap().into_iter().map(|(n, _)| n).collect();
    assert_eq!(tags, ["release/v2", "release/v1"]);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_fill_that_only_turned_says_so() {
    use coppercraft_model::geom::pt;
    use coppercraft_model::pcb;
    let kind = pcb::Kind::Fill { layer: pcb::Layer::Copper(0), a: pt(0, 0), b: pt(2_000_000, 1_000_000), angle: 0.0 };
    let board = pcb::Board { items: vec![pcb::Item { id: coppercraft_model::Id(1), origin: None, net: None, kind }.into()].into(), ..Default::default() };
    let a = coppercraft_model::Project { boards: vec![board.into()], ..Default::default() };
    let mut b = a.clone();
    for i in b.boards[0].items.iter_mut() {
        if let pcb::Kind::Fill { angle, .. } = &mut i.kind {
            *angle = 45.0;
        }
    }
    let changes = diff(&a, &b);
    assert!(changes.len() == 1 && changes[0].summary.contains("rotated"), "{:?}", changes.iter().map(|c| &c.summary).collect::<Vec<_>>());
}
