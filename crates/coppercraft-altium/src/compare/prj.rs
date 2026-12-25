//! A PrjPcb as comparable records: it is an INI file, and each section is a record.

use super::files::Side;
use super::record::{Rec, SECTION, Value};
use crate::sch::decode_cp1252;

fn text(bytes: &[u8]) -> String {
    let b = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    std::str::from_utf8(b).map_or_else(|_| decode_cp1252(b), str::to_string)
}

/// `[name]` and its `KEY=VALUE` lines. Lines before the first section are under an empty name.
fn sections(bytes: &[u8]) -> Vec<(String, Vec<(String, String)>)> {
    let mut out = vec![(String::new(), vec![])];
    for line in text(bytes).lines().map(str::trim_end).filter(|l| !l.is_empty()) {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            out.push((name.to_string(), vec![]));
        } else if let Some(last) = out.last_mut() {
            let (k, v) = line.split_once('=').unwrap_or((line, ""));
            last.1.push((k.to_string(), v.to_string()));
        }
    }
    out.retain(|s| !s.0.is_empty() || !s.1.is_empty());
    out
}

/// Paths of the documents a project names, as written there.
pub(super) fn documents(bytes: &[u8]) -> Vec<String> {
    let is_document = |name: &str| name.strip_prefix("Document").is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()));
    sections(bytes).into_iter().filter(|s| is_document(&s.0)).filter_map(|s| s.1.into_iter().find(|(k, _)| k == "DocumentPath")).map(|(_, v)| v).filter(|v| !v.is_empty()).collect()
}

/// `Variation12` is entry 12 of `Variation`, if its value is a list of fields.
fn entry<'a>(k: &'a str, v: &str) -> Option<&'a str> {
    let list = k.trim_end_matches(|c: char| c.is_ascii_digit());
    (list.len() < k.len() && matches!(list, "Variation" | "ParamVariation") && v.contains('=')).then_some(list)
}

pub(super) fn read(bytes: &[u8]) -> Side {
    let mut records = vec![];
    let mut entries = vec![];
    for (name, pairs) in sections(bytes) {
        let general = name.trim_end_matches(|c: char| c.is_ascii_digit());
        let number: Option<i64> = name[general.len()..].parse().ok();
        let find = |key: &str| pairs.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.clone());
        let known = ["DocumentPath", "UniqueId", "Name", "OutputType1"].iter().find_map(|k| find(k)).unwrap_or_default();
        let mut rec = Rec {
            kind: if number.is_some() { format!("[{general}#]") } else { format!("[{name}]") },
            // A path is known by its file name: folders may move.
            name: format!("{general}\u{1}{}", known.rsplit('\\').next().unwrap_or_default().to_ascii_lowercase()),
            ..Rec::default()
        };
        if let Some(n) = number {
            rec.put(SECTION, Value::Named(n, String::new()));
        }
        for (k, v) in &pairs {
            match entry(k, v) {
                Some(list) => {
                    let mut e = Rec { kind: format!("[{general}#] {list}"), owner: Some(("sections", records.len())), ..Rec::default() };
                    for f in v.split('|').filter(|f| !f.is_empty()) {
                        let (k, v) = f.split_once('=').unwrap_or((f, ""));
                        e.put(k.to_string(), Value::Text(v.into()));
                    }
                    let known = |k: &str| e.text(k).unwrap_or_default().to_string();
                    e.name = format!("{list}\u{1}{}\u{1}{}\u{1}{}", known("Designator"), known("UniqueId"), known("ParameterName"));
                    entries.push(e);
                }
                None => rec.put(k.clone(), Value::Text(v.clone())),
            }
        }
        records.push(rec);
    }
    Side { tables: vec![("sections", records), ("entries", entries)], ..Side::default() }
}
