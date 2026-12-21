//! `.cclib`: a library in one file. Line 1 is the header `{"format":"cclib 1"}`, then one line
//! per object: every distinct symbol (`{"symbol":{"id":..,"symbol":{..}}}`), every distinct
//! footprint, then every part. A part line names its symbol, footprint and units by id, so two
//! hundred 0603 resistors share one footprint line. Objects are sorted by id within their kind,
//! keys are in a fixed order, lines end in LF and so does the file: saving twice gives the same
//! bytes, and changing a shared footprint changes one line.
//!
//! In memory a [`Part`] keeps its own symbol and footprint, so nothing else changes; sharing
//! happens only here. Footprints are shared by name (`R_0603_1608Metric`); a footprint of the
//! same name with different geometry (a part that was edited alone) gets `name~<hash>` for its
//! id. Symbols are shared when identical and take the smallest part id that uses them.

use crate::{Error, Part};
use coppercraft_model::pcb::Footprint;
use coppercraft_model::sch::Symbol;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::Path;

pub const FORMAT: &str = "cclib 1";
pub const EXT: &str = "cclib";

fn hash(s: &str) -> String {
    Sha256::digest(s.as_bytes()).iter().take(4).map(|b| format!("{b:02x}")).collect()
}

fn js<T: serde::Serialize>(v: &T) -> String {
    serde_json::to_string(v).expect("library objects serialize")
}

/// The ids shared objects get: one id per distinct content, stable while the content's group is.
struct Interner {
    /// content text -> id
    ids: BTreeMap<String, String>,
    /// id -> content text, in sorted order for output
    out: BTreeMap<String, String>,
}

impl Interner {
    /// `names` are (content, preferred id) pairs; for each preferred id the most used content
    /// takes it and the others get `id~hash`.
    fn new(names: Vec<(String, String)>) -> Interner {
        let mut by_name: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
        for (content, name) in names {
            *by_name.entry(name).or_default().entry(content).or_default() += 1;
        }
        let (mut ids, mut out) = (BTreeMap::new(), BTreeMap::new());
        for (name, contents) in by_name {
            // Most used first; ties go to the smaller hash so the choice does not depend on part order.
            let mut v: Vec<(String, usize)> = contents.into_iter().collect();
            v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| hash(&a.0).cmp(&hash(&b.0))));
            for (i, (content, _)) in v.into_iter().enumerate() {
                let id = if i == 0 { name.clone() } else { format!("{name}~{}", hash(&content)) };
                ids.insert(content.clone(), id.clone());
                out.insert(id, content);
            }
        }
        Interner { ids, out }
    }
}

/// The text of a library holding `parts` (sorted by id; a later part replaces an earlier one with the same id).
pub fn to_text(parts: &[Part]) -> String {
    let mut by_id: BTreeMap<&str, &Part> = BTreeMap::new();
    for p in parts {
        by_id.insert(p.id.as_str(), p);
    }
    // Symbols: identical content shares one id, named after the smallest part id using it.
    let mut sym_names: Vec<(String, String)> = vec![];
    let mut first_user: BTreeMap<String, String> = BTreeMap::new();
    for p in by_id.values() {
        for (i, s) in std::iter::once(&p.symbol).chain(p.units.iter()).enumerate() {
            let c = js(s);
            let e = first_user.entry(c.clone()).or_insert_with(|| if i == 0 { p.id.clone() } else { format!("{}.{i}", p.id) });
            sym_names.push((c, e.clone()));
        }
    }
    let syms = Interner::new(sym_names);
    let fps = Interner::new(by_id.values().map(|p| (js(&p.footprint), if p.footprint.name.is_empty() { "footprint".to_string() } else { p.footprint.name.clone() })).collect());
    let mut s = format!("{{\"format\":\"{FORMAT}\"}}\n");
    for (id, c) in &syms.out {
        s += &format!("{{\"symbol\":{{\"id\":{},\"symbol\":{c}}}}}\n", js(id));
    }
    for (id, c) in &fps.out {
        s += &format!("{{\"footprint\":{{\"id\":{},\"footprint\":{c}}}}}\n", js(id));
    }
    for p in by_id.values() {
        let mut v = serde_json::to_value(p).expect("parts serialize");
        let o = v.as_object_mut().unwrap();
        o.insert("symbol".into(), json!(syms.ids[&js(&p.symbol)]));
        o.insert("footprint".into(), json!(fps.ids[&js(&p.footprint)]));
        if !p.units.is_empty() {
            o.insert("units".into(), json!(p.units.iter().map(|u| syms.ids[&js(u)].clone()).collect::<Vec<_>>()));
        }
        s += &format!("{{\"part\":{}}}\n", serde_json::to_string(&v).unwrap());
    }
    s
}

fn bad(line: usize, msg: impl std::fmt::Display) -> Error {
    Error::Format { found: format!("line {line}: {msg}") }
}

/// Read a library's text into parts, sorted by id.
pub fn parse(text: &str) -> Result<Vec<Part>, Error> {
    let mut lines = text.lines().enumerate().filter(|(_, l)| !l.trim().is_empty());
    let (_, head) = lines.next().ok_or_else(|| Error::Format { found: "an empty file".into() })?;
    let h: Value = serde_json::from_str(head)?;
    let f = h.get("format").and_then(Value::as_str).unwrap_or("");
    if f != FORMAT {
        return Err(Error::Format { found: f.to_string() });
    }
    let (mut syms, mut fps): (BTreeMap<String, Symbol>, BTreeMap<String, Footprint>) = Default::default();
    let mut raw = vec![];
    for (n, l) in lines {
        let v: Value = serde_json::from_str(l)?;
        let o = v.as_object().filter(|o| o.len() == 1).ok_or_else(|| bad(n + 1, "expected a one-key object"))?;
        let (kind, body) = o.iter().next().unwrap();
        match kind.as_str() {
            "symbol" => {
                let id = body["id"].as_str().ok_or_else(|| bad(n + 1, "a symbol with no id"))?.to_string();
                syms.insert(id, serde_json::from_value(body["symbol"].clone())?);
            }
            "footprint" => {
                let id = body["id"].as_str().ok_or_else(|| bad(n + 1, "a footprint with no id"))?.to_string();
                fps.insert(id, serde_json::from_value(body["footprint"].clone())?);
            }
            "part" => raw.push((n + 1, body.clone())),
            other => return Err(bad(n + 1, format!("unknown kind `{other}`"))),
        }
    }
    let mut parts = vec![];
    for (n, mut v) in raw {
        let o = v.as_object_mut().unwrap();
        let sid = o.get("symbol").and_then(Value::as_str).unwrap_or("").to_string();
        let fid = o.get("footprint").and_then(Value::as_str).unwrap_or("").to_string();
        let id = o.get("id").and_then(Value::as_str).unwrap_or("?").to_string();
        let sym = syms.get(&sid).ok_or_else(|| bad(n, format!("part {id} uses symbol `{sid}`, which is not in the file")))?;
        let fp = fps.get(&fid).ok_or_else(|| bad(n, format!("part {id} uses footprint `{fid}`, which is not in the file")))?;
        let units: Vec<Value> = match o.remove("units") {
            Some(Value::Array(a)) => a.iter().map(|u| u.as_str().and_then(|u| syms.get(u)).map(|s| serde_json::to_value(s).unwrap()).ok_or_else(|| bad(n, format!("part {id} has a unit symbol that is not in the file")))).collect::<Result<_, _>>()?,
            _ => vec![],
        };
        o.insert("symbol".into(), serde_json::to_value(sym)?);
        o.insert("footprint".into(), serde_json::to_value(fp)?);
        if !units.is_empty() {
            o.insert("units".into(), Value::Array(units));
        }
        parts.push(serde_json::from_value::<Part>(v)?);
    }
    parts.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(parts)
}

pub fn load(path: &Path) -> Result<Vec<Part>, Error> {
    parse(&std::fs::read_to_string(path)?)
}

/// Write a library file, replacing any older one (through a temporary name, so a crash leaves the old file).
pub fn save(path: &Path, parts: &[Part]) -> Result<(), Error> {
    use std::io::Write;

    let parent = path.parent().filter(|dir| !dir.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    if let Ok(metadata) = path.metadata() {
        tmp.as_file().set_permissions(metadata.permissions())?;
    }
    tmp.write_all(to_text(parts).as_bytes())?;
    tmp.persist(path).map_err(|error| error.error)?;
    Ok(())
}

/// Add `parts` to the library file at `path` (made if missing), replacing parts with the same id.
pub fn merge_into(path: &Path, parts: impl IntoIterator<Item = Part>) -> Result<(), Error> {
    let mut all = if path.exists() { load(path)? } else { vec![] };
    for p in parts {
        all.retain(|q| q.id != p.id);
        all.push(p);
    }
    save(path, &all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn saving_does_not_open_a_predictable_temporary_path() {
        let folder = tempfile::tempdir().unwrap();
        let library = folder.path().join("parts.cclib");
        let other = folder.path().join("keep.txt");
        std::fs::write(&other, "unchanged").unwrap();
        std::os::unix::fs::symlink(&other, library.with_extension("cclib.tmp")).unwrap();

        save(&library, &[]).unwrap();

        assert_eq!(std::fs::read_to_string(other).unwrap(), "unchanged");
        assert!(load(&library).unwrap().is_empty());
    }

    /// The built-ins plus five more 0402 resistors on the shared footprint.
    fn lib() -> Vec<Part> {
        let mut parts = crate::builtin();
        let r = parts.iter().find(|p| p.id == "RES-0402").unwrap().clone();
        parts.extend((1..=5).map(|i| Part { id: format!("RES-0402-{i}"), ..r.clone() }));
        parts
    }

    #[test]
    fn round_trip_gives_identical_bytes_and_parts() {
        let parts = lib();
        let text = to_text(&parts);
        let back = parse(&text).unwrap();
        assert_eq!(to_text(&back), text, "saving twice gives the same bytes");
        let mut want = parts.clone();
        want.sort_by(|a, b| a.id.cmp(&b.id));
        assert_eq!(back, want);
        assert!(text.ends_with('\n') && !text.contains('\r'));
    }

    #[test]
    fn identical_footprints_share_one_line() {
        let parts = lib();
        let text = to_text(&parts);
        let fp_lines = text.lines().filter(|l| l.starts_with("{\"footprint\"")).count();
        let part_lines = text.lines().filter(|l| l.starts_with("{\"part\"")).count();
        assert_eq!(part_lines, parts.len());
        assert!(fp_lines < part_lines, "{fp_lines} footprint lines for {part_lines} parts");
        // Many copies of one part under different ids add part lines only.
        let mut many = parts.clone();
        let r = parts.iter().find(|p| p.id == "RES-0402").unwrap().clone();
        for i in 0..200 {
            many.push(Part { id: format!("RX-{i}"), ..r.clone() });
        }
        let more = to_text(&many);
        assert_eq!(more.lines().filter(|l| l.starts_with("{\"footprint\"")).count(), fp_lines);
        assert_eq!(more.lines().filter(|l| l.starts_with("{\"symbol\"")).count(), text.lines().filter(|l| l.starts_with("{\"symbol\"")).count());
    }

    #[test]
    fn changing_a_shared_footprint_changes_one_line_of_the_file() {
        let parts = lib();
        let before = to_text(&parts);
        let name = "R_0402_1005Metric";
        let mut changed = parts.clone();
        let mut users = 0;
        for p in changed.iter_mut().filter(|p| p.footprint.name == name) {
            p.footprint.description.push_str(" edited");
            users += 1;
        }
        assert!(users > 1, "several parts use {name}");
        let after = to_text(&changed);
        let (a, b): (Vec<_>, Vec<_>) = (before.lines().collect(), after.lines().collect());
        assert_eq!(a.len(), b.len());
        let diff = a.iter().zip(&b).filter(|(x, y)| x != y).count();
        assert_eq!(diff, 1, "one shared footprint line changes, not the {users} parts using it");
    }

    #[test]
    fn a_footprint_edited_on_one_part_forks_under_a_new_id() {
        let mut parts = lib();
        let before = to_text(&parts);
        let p = parts.iter_mut().find(|p| p.footprint.name == "R_0402_1005Metric").unwrap();
        p.footprint.description.push_str(" only here");
        let after = to_text(&parts);
        assert_eq!(after.lines().count(), before.lines().count() + 1);
        assert_eq!(parse(&after).unwrap().len(), parts.len());
    }

    #[test]
    fn multi_unit_parts_and_broken_references() {
        let parts = lib();
        let text = to_text(&parts);
        assert_eq!(parse(&text).unwrap().iter().map(|p| p.units.len()).sum::<usize>(), parts.iter().map(|p| p.units.len()).sum::<usize>());
        let broken: String = text.lines().filter(|l| !l.starts_with("{\"footprint\"")).collect::<Vec<_>>().join("\n");
        assert!(parse(&broken).unwrap_err().to_string().contains("not in the file"));
    }
}
