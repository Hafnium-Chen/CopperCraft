//! `--save` and `convert` never replace a project that was not opened, unless `--overwrite` says so.

use serde_json::json;
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

/// What the command says, with a home folder of the test's own.
fn cli_in(home: &Path, args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_coppercraft-cli")).args(args).env("HOME", home).env("APPDATA", home).env("XDG_DATA_HOME", home).output().unwrap();
    (out.status.success(), [out.stderr, out.stdout].map(|t| String::from_utf8_lossy(&t).into_owned()).concat())
}

fn files(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    std::fs::read_dir(dir).unwrap().flatten().filter(|e| e.path().is_file()).map(|e| (e.file_name().to_string_lossy().into_owned(), std::fs::read(e.path()).unwrap())).collect()
}

#[test]
fn another_project_is_replaced_only_with_overwrite() {
    let dir = std::env::temp_dir().join(format!("coppercraft-cli-overwrite-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let cli = |args: &[&str]| cli_in(&dir.join("home"), args);
    let path = |p: &str| dir.join(p).to_string_lossy().into_owned();
    let theirs = path("theirs/one.ccprj");
    let sheet = |name: &str| json!({"name": name}).to_string();
    let (ok, text) = cli(&["do", "sch.sheet.add", &sheet("Theirs"), "--save", &theirs]);
    assert!(ok, "{text}");
    let before = files(&dir.join("theirs"));

    // An Altium design to convert, written by the exporter.
    let altium = json!({"dir": path("altium")}).to_string();
    let mine = path("mine/mine.ccprj");
    let (ok, text) = cli(&["do", "sch.sheet.add", &sheet("Mine"), "--save", &mine]);
    assert!(ok, "{text}");
    let (ok, text) = cli(&["do", "export.altium", &altium, "--open", &mine]);
    assert!(ok, "{text}");
    let source = std::fs::read_dir(dir.join("altium")).unwrap().flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|x| x == "PrjPcb")).unwrap();
    let source = source.to_string_lossy();

    let folder = path("theirs");
    let add = sheet("New");
    let save: &[&str] = &["do", "sch.sheet.add", &add, "--save", &theirs];
    let save_folder: &[&str] = &["do", "sch.sheet.add", &add, "--save", &folder];
    let convert: &[&str] = &["convert", &source, &folder];
    for args in [save, save_folder, convert] {
        let (ok, text) = cli(args);
        assert!(!ok && text.contains("--overwrite"), "{args:?}: {text}");
        assert_eq!(files(&dir.join("theirs")), before, "{args:?}");
    }
    // Asked for, the other project's sheet goes and the new one keeps its own name.
    for (args, now) in [(save, "New.ccsch"), (convert, "Mine.ccsch")] {
        let (ok, text) = cli(&[args, &["--overwrite"]].concat());
        assert!(ok, "{args:?}: {text}");
        let sheets: Vec<String> = files(&dir.join("theirs")).into_keys().filter(|f| f.ends_with(".ccsch")).collect();
        assert_eq!(sheets, [now], "{args:?}");
    }
    // The converted project does not say where its Altium files are; this computer knows.
    assert!(!files(&dir.join("theirs")).values().any(|b| String::from_utf8_lossy(b).contains("coppercraft-cli-overwrite")));
    let converted = std::fs::read_dir(dir.join("theirs")).unwrap().flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|x| x == "ccprj")).unwrap();
    let (ok, text) = cli(&["do", "project.altium_changes", "--open", &converted.to_string_lossy()]);
    assert!(ok && text.contains(r#""state": "same""#), "{text}");
    // Saving back to the project that was opened needs no flag.
    let (ok, text) = cli(&["do", "sch.sheet.add", &sheet("More"), "--open", &theirs, "--save", &theirs]);
    assert!(ok, "{text}");
    std::fs::remove_dir_all(&dir).ok();
}

/// `delete_file` moves the sheet's file to the system's own Trash, here one in a home of the test's.
#[cfg(target_os = "linux")]
#[test]
fn a_deleted_sheet_file_is_in_the_trash() {
    let dir = std::env::temp_dir().join(format!("coppercraft-cli-trash-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("p/P.ccprj");
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_coppercraft-cli")).args(args).env("HOME", &dir).env("XDG_DATA_HOME", dir.join("data")).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    };
    let p = file.to_str().unwrap();
    run(&["do", "sch.sheet.add", &json!({"name": "Main"}).to_string(), "--save", p]);
    run(&["do", "sch.sheet.add", &json!({"name": "Power"}).to_string(), "--open", p, "--save", p]);
    let was = files(&dir.join("p"))["Power.ccsch"].clone();
    run(&["do", "sch.sheet.remove", &json!({"sheet": "Power", "delete_file": true}).to_string(), "--open", p, "--save", p]);
    let left = files(&dir.join("p"));
    assert!(left.contains_key("Main.ccsch") && !left.contains_key("Power.ccsch"), "{:?}", left.keys());
    assert_eq!(files(&dir.join("data/Trash/files"))["Power.ccsch"], was);
    std::fs::remove_dir_all(&dir).ok();
}
