//! Sheets from files: Add Sheet From File, device sheets (reusable sheets kept in a folder) and
//! updating them, and port cross references.

use super::push_sch;
use crate::{Command, Error, Result, Session, params};
use coppercraft_model::geom::{Point, mil, pt};
use coppercraft_model::sch;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub fn all() -> Vec<&'static Command> {
    vec![&SCH_ADD_SHEET_FROM_FILE, &DEVICE_SHEET_FOLDERS, &SCH_DEVICE_SHEET, &SCH_UPDATE_DEVICE_SHEETS, &PORT_XREF_ADD, &PORT_XREF_REMOVE]
}

/// The sheet parameter that records the device sheet file a sheet came from.
const DEVICE: &str = "DeviceSheet";

fn run(s: &mut Session, id: &str, v: Value) -> Result<Value> {
    let c = s.command(id).ok_or_else(|| Error::Refused(format!("no command {id}")))?;
    (c.run)(s, v)
}

/// The folder of the open project's file, if it was saved.
fn project_dir(s: &Session) -> Option<PathBuf> {
    s.path.as_deref().and_then(|p| coppercraft_model::file::locate(p).ok()).and_then(|f| f.parent().map(Path::to_path_buf))
}

/// Add the sheets of `path` to the project and place a sheet symbol for the first on `sheet`.
fn place_from(s: &mut Session, sheet: usize, at: Value, path: &Path) -> Result<(Value, usize)> {
    let r = run(s, "project.add_existing_to_project", json!({"path": path}))?;
    let Some(child) = r["sheets"].get(0).and_then(Value::as_u64).map(|i| i as usize) else {
        return Err(Error::Refused(format!("{} has no schematic sheet; pick a .ccsch file", path.display())));
    };
    let sym = run(s, "sch.place.sheet_symbol", json!({"sheet": sheet, "at": at, "child_sheet": child}))?;
    Ok((sym, child))
}

cmd!(SCH_ADD_SHEET_FROM_FILE, "sch.place.add_sheet_from_file", "Add Sheet From File", "Copy the sheet saved in another file (`path`: a .ccsch, or a project whose first sheet is used) into this project and place a sheet symbol for it with its top left corner at `at`, with an entry for each port on that sheet. A relative path is read from the project's folder.", edits: true,
    example: json!({"sheet": 0, "at": ["1600mil", "1400mil"], "path": "Power.ccsch"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { sheet: usize, at: Value, path: PathBuf }
        let a: A = params("sch.place.add_sheet_from_file", v)?;
        let (sym, child) = place_from(s, a.sheet, a.at, &a.path)?;
        Ok(json!({"id": sym["id"], "entries": sym["entries"], "child_sheet": child, "name": s.project.sheets[child].name}))
    });

/// The folders searched for device sheets: `folder` if given, else `Device Sheets` beside the
/// project, the Device Sheets preference and, for scripts, the folders in
/// `COPPERCRAFT_DEVICE_SHEETS` (separated like PATH).
fn device_folders(s: &Session, folder: Option<PathBuf>) -> Vec<PathBuf> {
    if let Some(f) = folder {
        return vec![f];
    }
    let mut v: Vec<PathBuf> = project_dir(s).map(|d| d.join("Device Sheets")).into_iter().collect();
    v.extend(s.device_sheet_folders.iter().cloned());
    if let Some(env) = std::env::var_os("COPPERCRAFT_DEVICE_SHEETS") {
        v.extend(std::env::split_paths(&env));
    }
    v
}

/// Every `.ccsch` in `folders`, as (name, path), sorted by name.
fn device_sheets(folders: &[PathBuf]) -> Vec<(String, PathBuf)> {
    let mut v: Vec<(String, PathBuf)> = folders
        .iter()
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("ccsch")))
        .filter_map(|p| Some((p.file_stem()?.to_string_lossy().into_owned(), p)))
        .collect();
    v.sort();
    v
}

cmd!(DEVICE_SHEET_FOLDERS, "preferences.device_sheets", "Device Sheet Folders", "The folders Device Sheet Symbol looks in for ready-made sheets (.ccsch files), as in Preferences > Data Management > Device Sheets. Give `folders` to set the list; leave it out to read it. A Device Sheets folder beside the project is always searched too.", edits: false,
    example: json!({"folders": ["/path/to/Device Sheets"]}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { folders: Option<Vec<PathBuf>> }
        let a: A = params("preferences.device_sheets", v)?;
        if let Some(f) = a.folders {
            s.device_sheet_folders = f.into_iter().filter(|p| !p.as_os_str().is_empty()).collect();
        }
        let found = device_sheets(&device_folders(s, None));
        Ok(json!({"folders": s.device_sheet_folders, "device_sheets": found.iter().map(|(n, p)| json!({"name": n, "path": p})).collect::<Vec<_>>()}))
    });

cmd!(SCH_DEVICE_SHEET, "sch.place.device_sheet_symbol", "Device Sheet Symbol", "Place a sheet symbol for a device sheet: a ready-made sheet (`name`) kept in a shared folder so many designs can reuse it. The sheet is copied into the project and remembers its file, so Update Schematics in Sheet can refresh it later. Folders searched: `folder`, else `Device Sheets` beside the project and the folders set with preferences.device_sheets (Preferences > Data Management > Device Sheets). Without `name` the result lists the device sheets found.", edits: true,
    example: json!({"sheet": 0, "at": ["1600mil", "1400mil"], "name": "USB-C Power", "folder": "/path/to/Device Sheets"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { sheet: usize, at: Option<Value>, name: Option<String>, folder: Option<PathBuf> }
        let a: A = params("sch.place.device_sheet_symbol", v)?;
        let folders = device_folders(s, a.folder);
        let found = device_sheets(&folders);
        let Some(name) = a.name else {
            return Ok(json!({"device_sheets": found.iter().map(|(n, p)| json!({"name": n, "path": p})).collect::<Vec<_>>()}));
        };
        let Some((_, path)) = found.iter().find(|(n, _)| n.eq_ignore_ascii_case(&name)) else {
            let names: Vec<&str> = found.iter().map(|(n, _)| n.as_str()).collect();
            let dirs: Vec<String> = folders.iter().map(|d| d.display().to_string()).collect();
            return Err(Error::Refused(if names.is_empty() {
                format!("no device sheets found in {}; give `folder`, or put .ccsch files in a Device Sheets folder beside the project", if dirs.is_empty() { "any folder (save the project first)".into() } else { dirs.join(", ") })
            } else {
                format!("no device sheet named {name}; the device sheets are {}", names.join(", "))
            }));
        };
        let Some(at) = a.at else { return Err(Error::Refused("give `at`, the symbol's top left corner".into())) };
        let path = path.canonicalize().unwrap_or_else(|_| path.clone());
        let (sym, child) = place_from(s, a.sheet, at, &path)?;
        super::sheets::set_param(&mut s.project.sheets[child].params, DEVICE, path.display().to_string());
        Ok(json!({"id": sym["id"], "entries": sym["entries"], "child_sheet": child, "name": s.project.sheets[child].name, "path": path}))
    });

cmd!(SCH_UPDATE_DEVICE_SHEETS, "sch.design.update_schematics_in_sheet", "Update Schematics in Sheet", "Reload device sheets from their files, so changes made to a shared device sheet reach this design. With `sheet`, the device sheets placed on that sheet (and the sheet itself if it is one); without, every device sheet in the project. Each sheet's contents are replaced by the file's.", edits: true,
    example: json!({"sheet": 0}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { sheet: Option<usize> }
        let a: A = params("sch.design.update_schematics_in_sheet", v)?;
        let device = |sh: &sch::Sheet| sh.params.iter().find(|p| p.name.eq_ignore_ascii_case(DEVICE)).map(|p| p.value.clone());
        let mut targets: Vec<usize> = match a.sheet {
            Some(i) => {
                let sh = s.project.sheets.get(i).ok_or_else(|| Error::Refused(format!("no sheet {i}")))?;
                let mut t: Vec<usize> = sh.items.iter().filter_map(|it| if let sch::Kind::SheetSymbol(ss) = &it.kind { coppercraft_connect::child_sheet(&s.project, ss) } else { None }).collect();
                t.push(i);
                t
            }
            None => (0..s.project.sheets.len()).collect(),
        };
        targets.sort();
        targets.dedup();
        targets.retain(|&i| device(&s.project.sheets[i]).is_some());
        if targets.is_empty() {
            return Err(Error::Refused("no device sheets to update here (sch.place.device_sheet_symbol places one)".into()));
        }
        let (mut updated, mut missing) = (vec![], vec![]);
        for i in targets {
            let path = device(&s.project.sheets[i]).unwrap_or_default();
            let inc = match coppercraft_model::file::open(Path::new(&path)) {
                Ok(p) if !p.sheets.is_empty() => p,
                Ok(_) => { missing.push(json!({"sheet": i, "path": path, "problem": "the file has no sheet"})); continue }
                Err(e) => { missing.push(json!({"sheet": i, "path": path, "problem": e.to_string()})); continue }
            };
            let mut items = inc.sheets.into_iter().next().map(|x| x.items).unwrap_or_default();
            for it in &mut items {
                it.id = s.project.new_id();
            }
            let n = items.len();
            s.project.sheets[i].items = items;
            updated.push(json!({"sheet": i, "name": s.project.sheets[i].name, "items": n}));
        }
        Ok(json!({"updated": updated, "missing": missing}))
    });

// ---- port cross references

/// Where a port's cross reference goes: beside its end that no wire meets, as (at, justify).
fn xref_spots(p: &sch::Port) -> [(Point, sch::Justify); 2] {
    let gap = mil(50.0);
    [(pt(p.at.x + p.width + gap, p.at.y), sch::Justify::MiddleLeft), (pt(p.at.x - gap, p.at.y), sch::Justify::MiddleRight)]
}

fn is_xref(t: &sch::Text) -> bool {
    t.text.starts_with('[') && t.text.ends_with(']')
}

/// The sheets of `targets`: `sheet`, or every sheet.
fn xref_sheets(s: &Session, sheet: Option<usize>) -> Result<Vec<usize>> {
    match sheet {
        Some(i) if i < s.project.sheets.len() => Ok(vec![i]),
        Some(i) => Err(Error::Refused(format!("no sheet {i}"))),
        None => Ok((0..s.project.sheets.len()).collect()),
    }
}

/// Remove the cross references beside the ports of sheet `i`; returns how many.
fn remove_xrefs(s: &mut Session, i: usize) -> usize {
    let spots: Vec<Point> = s.project.sheets[i].items.iter().filter_map(|it| if let sch::Kind::Port(p) = &it.kind { Some(xref_spots(p).map(|x| x.0)) } else { None }).flatten().collect();
    let items = &mut s.project.sheets[i].items;
    let n = items.len();
    items.retain(|it| !matches!(&it.kind, sch::Kind::Text(t) if is_xref(t) && spots.contains(&t.at)));
    n - items.len()
}

/// `[Sheet 2B]` for every other place a port named `name` on sheet `i` reaches: ports of that
/// name on other sheets, and entries of that name on the symbols that stand for sheet `i`.
fn xref_text(project: &coppercraft_model::Project, i: usize, name: &str) -> Option<String> {
    let mut refs = vec![];
    for (k, sh) in project.sheets.iter().enumerate() {
        for it in &sh.items {
            let at = match &it.kind {
                sch::Kind::Port(p) if k != i && p.name == name => p.at,
                sch::Kind::SheetSymbol(ss) if coppercraft_connect::child_sheet(project, ss) == Some(i) && ss.entries.iter().any(|e| e.name == name) => ss.at,
                _ => continue,
            };
            let r = match coppercraft_model::frame::zone_at(project, k, at) {
                Some(z) => format!("{} {z}", sh.name),
                None => sh.name.clone(),
            };
            if !refs.contains(&r) {
                refs.push(r);
            }
        }
    }
    (!refs.is_empty()).then(|| format!("[{}]", refs.join(", ")))
}

cmd!(PORT_XREF_ADD, "reports.port_cross_reference.add_to_sheet", "Port Cross Reference: Add to Sheet", "Write beside each port the sheets and zones (like [Power 3B]) where the same signal continues: ports of that name on other sheets, and the sheet symbol entry above it. Give `sheet`, or leave it out for every sheet. Running it again replaces the old references.", edits: true,
    example: json!({"sheet": 0}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { sheet: Option<usize> }
        let a: A = params("reports.port_cross_reference.add_to_sheet", v)?;
        let mut added = vec![];
        for i in xref_sheets(s, a.sheet)? {
            remove_xrefs(s, i);
            let sh = &s.project.sheets[i];
            let wired: Vec<Point> = sh.items.iter().filter_map(|it| if let sch::Kind::Wire { points } = &it.kind { Some([points.first().copied(), points.last().copied()]) } else { None }).flatten().flatten().collect();
            let mut put = vec![];
            for it in &sh.items {
                let sch::Kind::Port(p) = &it.kind else { continue };
                let Some(text) = xref_text(&s.project, i, &p.name) else { continue };
                let [right, left] = xref_spots(p);
                // Write on the side away from the wire.
                let (at, justify) = if wired.contains(&pt(p.at.x + p.width, p.at.y)) { left } else { right };
                put.push((it.id, text, at, justify));
            }
            for (port, text, at, justify) in put {
                let r = push_sch(s, i, sch::Kind::Text(sch::Text { at, text: text.clone(), size: mil(80.0), angle: 0.0, justify, font: Default::default() }))?;
                added.push(json!({"sheet": i, "port": port.0, "id": r["id"], "text": text}));
            }
        }
        Ok(json!({"added": added}))
    });

cmd!(PORT_XREF_REMOVE, "reports.port_cross_reference.remove_from_sheet", "Port Cross Reference: Remove From Sheet", "Delete the port cross references that Add to Sheet wrote. Give `sheet`, or leave it out for every sheet.", edits: true,
    example: json!({"sheet": 0}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { sheet: Option<usize> }
        let a: A = params("reports.port_cross_reference.remove_from_sheet", v)?;
        let removed: usize = xref_sheets(s, a.sheet)?.into_iter().map(|i| remove_xrefs(s, i)).sum();
        Ok(json!({"removed": removed}))
    });

#[cfg(test)]
mod tests {
    use crate::Session;
    use serde_json::json;

    #[test]
    fn sheets_from_files_device_sheets_and_port_cross_references() {
        let dir = std::env::temp_dir().join(format!("coppercraft-sheetfiles-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Device Sheets")).unwrap();
        // A device sheet with two ports.
        let mut d = Session::default();
        d.run("project.new", json!({"name": "Dev"})).unwrap();
        d.run("sch.sheet.add", json!({"name": "Regulator"})).unwrap();
        d.run("sch.place.port", json!({"sheet": 0, "at": ["1000mil", "3000mil"], "name": "VIN", "io": "input"})).unwrap();
        d.run("sch.place.port", json!({"sheet": 0, "at": ["4000mil", "3000mil"], "name": "VOUT", "io": "output"})).unwrap();
        let dev = dir.join("Device Sheets").join("Regulator.ccsch");
        d.run("project.save", json!({"path": dev})).unwrap();

        let mut s = Session::default();
        s.run("project.new", json!({"name": "Top"})).unwrap();
        s.run("sch.sheet.add", json!({"name": "Main"})).unwrap();
        s.run("project.save", json!({"path": dir.join("Top.ccprj")})).unwrap();
        // Without a name it lists what it found; an unknown name is refused with the list.
        let r = s.run("sch.place.device_sheet_symbol", json!({"sheet": 0})).unwrap();
        assert_eq!(r["device_sheets"][0]["name"], "Regulator");
        // Folders from the Device Sheets preference are searched as well.
        std::fs::create_dir_all(dir.join("Shared")).unwrap();
        std::fs::copy(&dev, dir.join("Shared").join("Buck.ccsch")).unwrap();
        let r = s.run("preferences.device_sheets", json!({"folders": [dir.join("Shared")]})).unwrap();
        assert_eq!((r["folders"].as_array().map(Vec::len), r["device_sheets"].as_array().map(Vec::len)), (Some(1), Some(2)), "{r}");
        assert!(!s.dirty, "a preference is not a design change");
        let e = s.run("sch.place.device_sheet_symbol", json!({"sheet": 0, "at": [0, 0], "name": "Nope"})).unwrap_err().to_string();
        assert!(e.contains("Regulator"), "{e}");
        let r = s.run("sch.place.device_sheet_symbol", json!({"sheet": 0, "at": ["1000mil", "5000mil"], "name": "regulator"})).unwrap();
        assert_eq!((r["entries"].as_u64(), r["child_sheet"].as_u64()), (Some(2), Some(1)));
        assert_eq!(s.project.sheets[1].items.len(), 2);

        // Add Sheet From File copies a plain sheet in and places its symbol.
        let r = s.run("sch.place.add_sheet_from_file", json!({"sheet": 0, "at": ["4000mil", "5000mil"], "path": dev})).unwrap();
        assert_eq!((r["child_sheet"].as_u64(), r["entries"].as_u64()), (Some(2), Some(2)));
        assert!(s.run("sch.place.add_sheet_from_file", json!({"sheet": 0, "at": [0, 0], "path": dir.join("nope.ccsch")})).is_err());

        // A change to the device sheet file reaches the design on update.
        d.run("sch.place.port", json!({"sheet": 0, "at": ["4000mil", "2000mil"], "name": "PG", "io": "output"})).unwrap();
        d.run("project.save", json!({"path": dev})).unwrap();
        let r = s.run("sch.design.update_schematics_in_sheet", json!({"sheet": 0})).unwrap();
        assert_eq!(r["updated"][0]["items"], 3, "{r}");
        assert_eq!(s.project.sheets[2].items.len(), 2, "a sheet added from a file is not a device sheet");

        // Port cross references name the sheet symbol entry above each port, and come off again.
        let r = s.run("reports.port_cross_reference.add_to_sheet", json!({"sheet": 1})).unwrap();
        let added = r["added"].as_array().unwrap();
        assert_eq!(added.len(), 2, "{r}");
        assert!(added[0]["text"].as_str().unwrap().starts_with("[Main"), "{r}");
        let again = s.run("reports.port_cross_reference.add_to_sheet", json!({"sheet": 1})).unwrap();
        assert_eq!(again["added"].as_array().unwrap().len(), 2);
        assert_eq!(s.project.sheets[1].items.len(), 5, "running it again replaces the old ones");
        let r = s.run("reports.port_cross_reference.remove_from_sheet", json!({})).unwrap();
        assert_eq!(r["removed"], 2);
        assert_eq!(s.project.sheets[1].items.len(), 3);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
