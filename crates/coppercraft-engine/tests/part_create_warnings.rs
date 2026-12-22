//! `part.create` passes on what the KiCad importer could not keep.

use coppercraft_engine::Session;
use serde_json::json;

#[test]
fn part_create_returns_the_importers_warnings() {
    let d = std::env::temp_dir().join(format!("coppercraft-part-create-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let sym = r#"(kicad_symbol_lib (symbol "R" (property "Reference" "R")
      (symbol "R_1_1" (pin passive line (at 0 3.81 270) (length 1.27) (name "~") (number "1"))
        (text "note" (at 0 0 0)))))"#;
    let fp = r#"(footprint "R" (fp_text user "extra" (at 0 0) (layer "F.Fab"))
      (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu" "F.Mask" "F.Paste")))"#;
    std::fs::write(d.join("a.kicad_sym"), sym).unwrap();
    std::fs::write(d.join("r.kicad_mod"), fp).unwrap();
    let symbol = format!("{}:R", d.join("a.kicad_sym").display());
    let footprint = d.join("r.kicad_mod").display().to_string();
    let mut s = Session::default();
    let out = d.join("out.cclib").display().to_string();
    let both = |v: &serde_json::Value| {
        let w = v["warnings"].to_string();
        assert!(w.contains("symbol text") && w.contains("footprint text"), "{v}");
    };
    both(&s.run("part.create", json!({"symbol": symbol, "footprint": footprint, "out": out})).unwrap());
    // A symbol file paired with a footprint already in the library.
    let id = s.run("library.search", json!({"query": "0603"})).unwrap();
    let id = id.as_array().or_else(|| id["parts"].as_array()).unwrap_or_else(|| panic!("{id}"))[0]["id"].clone();
    let v = s.run("part.create", json!({"symbol": symbol, "footprint": id, "out": out, "id": "second"})).unwrap();
    assert!(v["warnings"].to_string().contains("symbol text"), "{v}");
    std::fs::remove_dir_all(d).ok();
}
