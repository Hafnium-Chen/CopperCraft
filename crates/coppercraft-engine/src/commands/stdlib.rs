//! Generating the standard library folder.

use crate::{Command, Error, params};
use serde::Deserialize;
use serde_json::json;

pub fn all() -> Vec<&'static Command> {
    vec![&LIB_GENERATE_STANDARD]
}

cmd!(LIB_GENERATE_STANDARD, "library.generate.standard", "Generate Standard Library", "Write CopperCraft's standard parts library into the folder `out`: one .cclib per family (passives/resistors.cclib, connectors/headers.cclib...), a library.json manifest and a README. Every footprint is generated from parameters (IPC-7351B nominal density), so running it again gives the same bytes. `only` limits it to families whose path starts with one of the given prefixes, such as \"passives/\". Parts come in unverified; check the ones you use against the datasheet. Returns the manifest, with part counts per file.", edits: false, effect: Files,
    example: json!({"out": "coppercraft-library", "only": ["connectors/jst"]}),
    run: |_, v| {
        #[derive(Deserialize)]
        struct A {
            out: String,
            #[serde(default)]
            only: Vec<String>,
        }
        let a: A = params("library.generate.standard", v)?;
        if a.out.trim().is_empty() {
            return Err(Error::Refused("give `out`, the folder to write the library into, such as \"~/coppercraft-library\"".into()));
        }
        let out = std::path::PathBuf::from(&a.out);
        std::fs::create_dir_all(&out).map_err(|e| Error::Refused(format!("cannot make the folder {}: {e}", out.display())))?;
        let manifest = coppercraft_parts::stdlib::write(&out, &a.only).map_err(|e| Error::Refused(format!("writing the library into {}: {e}", out.display())))?;
        let parts: u64 = manifest["files"].as_array().into_iter().flatten().filter_map(|f| f["parts"].as_u64()).sum();
        Ok(json!({"out": out.display().to_string(), "parts": parts, "manifest": manifest}))
    });
