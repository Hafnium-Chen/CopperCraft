//! What an Altium file or project lost or changed against another.
//! `compare <original> <other> [--json out.json] [--examples]`

use coppercraft_altium::compare;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (mut files, mut json, mut examples) = (vec![], None, false);
    let mut args = std::env::args_os().skip(1);
    while let Some(a) = args.next() {
        match a.to_str() {
            Some("--json") => json = args.next(),
            Some("--examples") => examples = true,
            _ => files.push(PathBuf::from(a)),
        }
    }
    let [a, b] = &files[..] else {
        return Err("usage: compare <original> <other> [--json out.json] [--examples]".into());
    };
    let project = a.extension().is_some_and(|e| e.eq_ignore_ascii_case("PrjPcb"));
    let found = if project { compare::project(a, b)? } else { compare::document(a, b)? };
    print!("{}", found.text(examples));
    if let Some(p) = json {
        std::fs::write(p, serde_json::to_string_pretty(&found.json())?)?;
    }
    Ok(())
}
