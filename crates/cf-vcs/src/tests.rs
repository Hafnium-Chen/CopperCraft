use super::*;

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("cf-vcs-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d.canonicalize().unwrap()
}

fn status(r: &Repo) -> Vec<(String, FileStatus)> {
    r.status().unwrap().into_iter().map(|c| (c.path, c.status)).collect()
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
        vec![(".gitignore".into(), FileStatus::Added), ("a.ccsch".into(), FileStatus::Added), ("models/m.step".into(), FileStatus::Added)]
    );
    let first = r.commit_all("first").unwrap();
    assert_eq!(first.files.len(), 3);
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
    let restored = r.discard().unwrap();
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
