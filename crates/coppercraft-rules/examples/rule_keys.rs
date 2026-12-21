//! Print the rule kinds and key names (never values) seen in PcbDoc Rules6 streams:
//! `cargo run -p coppercraft-rules --example rule_keys -- FILE...` (defaults to the corpus).
use std::collections::BTreeMap;

fn main() {
    let mut files: Vec<std::path::PathBuf> = std::env::args().skip(1).map(Into::into).collect();
    if files.is_empty() {
        files = coppercraft_altium::corpus_files(&["PcbDoc"]);
    }
    let mut kinds: BTreeMap<String, (usize, BTreeMap<String, usize>)> = BTreeMap::new();
    for f in &files {
        let Ok(doc) = coppercraft_altium::pcb::PcbDoc::read(f) else { continue };
        for r in doc.rules().iter() {
            let pairs = r.pairs();
            let kind = pairs.iter().find(|(k, _)| k == "RULEKIND").map(|(_, v)| v.clone()).unwrap_or_default();
            let e = kinds.entry(kind).or_default();
            e.0 += 1;
            for (k, _) in pairs {
                *e.1.entry(k).or_default() += 1;
            }
        }
    }
    for (k, (n, keys)) in kinds {
        println!("{k} ({n}): {}", keys.keys().cloned().collect::<Vec<_>>().join(" "));
    }
}
