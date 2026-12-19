//! Making parts that are not in the library yet.

use crate::{Command, Error, Result, Session, params};
use cf_model::Param;
use cf_parts::make::{self, PinSpec, Recipe};
use serde::Deserialize;
use serde_json::{Value, json};

pub fn all() -> Vec<&'static Command> {
    vec![&LIB_CREATE_PART, &LIB_IMPORT_KICAD, &LIB_IMPORT_PINS, &LIB_FOOTPRINTS, &LIB_VERIFY, &LIB_UNVERIFY]
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Params {
    List(Vec<Param>),
    Map(std::collections::BTreeMap<String, String>),
}

/// The footprint of a part: `{"generator": "soic", "pins": 8}` or the id of a library part to copy it from.
#[derive(Deserialize)]
#[serde(untagged)]
pub enum FootprintArg {
    Part(String),
    Gen(Value),
}

#[derive(Deserialize)]
struct CreatePart {
    #[serde(default)]
    id: Option<String>,
    mpn: String,
    #[serde(default)]
    manufacturer: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    value: String,
    #[serde(default)]
    prefix: String,
    #[serde(default)]
    datasheet: String,
    #[serde(default)]
    params: Option<Params>,
    #[serde(default)]
    pins: Vec<PinSpec>,
    /// A pasted pin table (see library.import_pins), used when `pins` is empty.
    #[serde(default)]
    pins_csv: Option<String>,
    footprint: FootprintArg,
}

/// Build (but do not store) the part a wizard form describes.
pub fn build_part(s: &Session, a: &Value) -> Result<(cf_parts::Part, Vec<String>)> {
    let a: CreatePart = params("library.create_part", a.clone())?;
    let mut guessed = vec![];
    let pins = if !a.pins.is_empty() {
        a.pins
    } else if let Some(t) = &a.pins_csv {
        let (p, g) = make::parse_pin_table(t).map_err(Error::Refused)?;
        guessed = g;
        p
    } else {
        return Err(Error::Refused("give the symbol's pins: `pins` as [{number, name, type}] or `pins_csv` pasted from the datasheet".into()));
    };
    let footprint = match a.footprint {
        FootprintArg::Part(id) => s.library.get(&id).map(|p| p.footprint.clone()).ok_or_else(|| Error::Refused(format!("no library part `{id}` to take a footprint from (try library.search, or send {{\"generator\": \"soic\", \"pins\": 8}})")))?,
        FootprintArg::Gen(v) => {
            let g = v.get("generator").and_then(Value::as_str).ok_or_else(|| Error::Refused(format!("`footprint` is {{\"generator\": name, ...params}} or a library part id; generators: {}", cf_parts::generate::GENERATORS.iter().map(|g| g.0).collect::<Vec<_>>().join(", "))))?;
            cf_parts::generate::footprint_for(g, &v).map_err(Error::Refused)?
        }
    };
    let params = match a.params {
        None => vec![],
        Some(Params::List(l)) => l,
        Some(Params::Map(m)) => m.into_iter().map(|(name, value)| Param { name, value }).collect(),
    };
    let part = make::make_part(Recipe { id: a.id, mpn: a.mpn, manufacturer: a.manufacturer, description: a.description, value: a.value, prefix: a.prefix, datasheet: a.datasheet, params, pins, footprint }).map_err(Error::Refused)?;
    Ok((part, guessed))
}

cmd!(LIB_CREATE_PART, "library.create_part", "Make Part", "Make a part that is not in the library (an MCU, a connector, any IC) and save it as parts/<id>.ccpart in the project folder, where library.search and sch.place.part find it. Give the pins as a table (`pins`, or `pins_csv` pasted from the datasheet) and the footprint as a generator (`{\"generator\": \"soic\", \"pins\": 8}`; soic, tssop, sot23, chip, pin_header, jst_ph, qfn, dfn, qfp) or the id of a library part to copy it from. Refused when pin numbers and pad names differ; the error lists which. Save the project first.", edits: false,
    example: json!({"mpn": "ATTINY85-20SU", "manufacturer": "Microchip", "description": "8-bit AVR MCU, 8 KB flash, SOIC-8", "prefix": "U", "datasheet": "https://ww1.microchip.com/downloads/en/DeviceDoc/ATtiny25-45-85-DataSheet-DS40002196G.pdf",
        "pins": [{"number": "1", "name": "PB5", "type": "bidir"}, {"number": "2", "name": "PB3", "type": "bidir"}, {"number": "3", "name": "PB4", "type": "bidir"}, {"number": "4", "name": "GND", "type": "power_in"},
                 {"number": "5", "name": "PB0", "type": "bidir"}, {"number": "6", "name": "PB1", "type": "bidir"}, {"number": "7", "name": "PB2", "type": "bidir"}, {"number": "8", "name": "VCC", "type": "power_in"}],
        "footprint": {"generator": "soic", "pins": 8}}),
    run: |s, v| {
        let replace = v.get("replace").and_then(Value::as_bool).unwrap_or(false);
        let (part, guessed) = build_part(s, &v)?;
        let dir = project_parts_dir(s)?;
        if s.project_parts.contains(&part.id) && !replace {
            return Err(Error::Refused(format!("the project already has a part `{}`; send \"replace\": true to overwrite it, or give another `id`", part.id)));
        }
        if let Some(b) = cf_parts::builtin().iter().find(|b| b.id.eq_ignore_ascii_case(&part.id) || (!part.mpn.is_empty() && b.mpn.eq_ignore_ascii_case(&part.mpn))) {
            return Err(Error::Refused(format!("the library already has `{}` (MPN {}); place that part with sch.place.part, or give this one another `id` and `mpn`", b.id, b.mpn)));
        }
        std::fs::create_dir_all(&dir).map_err(|e| Error::Refused(format!("cannot make {}: {e}", dir.display())))?;
        let path = part.save(&dir).map_err(|e| Error::Refused(e.to_string()))?;
        let result = json!({"id": part.id, "path": path, "pins": part.symbol.pins.len(), "footprint": part.footprint.name,
            "pads": part.footprint.items.iter().filter(|i| matches!(i.kind, cf_model::pcb::Kind::Pad(_))).count(), "guessed_types": guessed,
            "next": format!("sch.place.part {{\"sheet\": 0, \"part\": \"{}\", \"at\": [...]}}", part.id)});
        s.add_project_part(part);
        Ok(result)
    });

fn project_parts_dir(s: &Session) -> Result<std::path::PathBuf> {
    s.parts_dir().ok_or_else(|| Error::Refused("save the project first (project.save {\"path\": \"design.ccprj\"}); parts are kept in a parts/ folder beside it".into()))
}

cmd!(LIB_IMPORT_KICAD, "library.import.kicad", "Import KiCad Library", "Turn a KiCad symbol library (`.kicad_sym`) and its footprint folder(s) (`.pretty`) into parts, saved as .ccpart files in `out` (default: the project's parts/ folder, where library.search finds them). Each symbol is paired with the footprint named in its Footprint property; for symbols that name none (Device:R) pass `footprint`, such as \"R_0603_1608Metric\". `only` limits it to named symbols. Parts come in Unverified with their source recorded; check them against the datasheet before library.verify. Power symbols and symbols with no usable footprint are listed in `skipped` with the reason.", edits: false,
    example: json!({"symbols": "/path/to/Device.kicad_sym", "footprints": ["/path/to/Resistor_SMD.pretty"], "only": ["R"], "footprint": "R_0603_1608Metric"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A {
            symbols: String,
            #[serde(default)]
            footprints: Option<OneOrMany>,
            #[serde(default)]
            out: Option<String>,
            #[serde(default)]
            only: Vec<String>,
            #[serde(default)]
            footprint: Option<String>,
        }
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum OneOrMany {
            One(String),
            Many(Vec<String>),
        }
        let a: A = params("library.import.kicad", v)?;
        let dirs: Vec<std::path::PathBuf> = match a.footprints {
            None => vec![],
            Some(OneOrMany::One(p)) => vec![p.into()],
            Some(OneOrMany::Many(l)) => l.into_iter().map(Into::into).collect(),
        };
        let sym = std::path::Path::new(&a.symbols);
        if !sym.is_file() {
            return Err(Error::Refused(format!("no symbol library at {} (give the path of a .kicad_sym file; KiCad's are in its SharedSupport/symbols folder)", a.symbols)));
        }
        if let Some(d) = dirs.iter().find(|d| !d.exists()) {
            return Err(Error::Refused(format!("no footprint folder at {} (give a .pretty folder; KiCad's are in SharedSupport/footprints)", d.display())));
        }
        let report = cf_kicad::import::import(sym, &dirs, &cf_kicad::import::Options { only: a.only, footprint: a.footprint }).map_err(Error::Refused)?;
        let (dir, into_project) = match &a.out {
            Some(o) => (std::path::PathBuf::from(o), s.parts_dir().is_some_and(|p| p == std::path::Path::new(o))),
            None => (project_parts_dir(s)?, true),
        };
        if !report.parts.is_empty() {
            std::fs::create_dir_all(&dir).map_err(|e| Error::Refused(format!("cannot make {}: {e}", dir.display())))?;
        }
        let (mut ids, mut warned) = (vec![], serde_json::Map::new());
        for imp in report.parts {
            imp.part.save(&dir).map_err(|e| Error::Refused(e.to_string()))?;
            ids.push(imp.part.id.clone());
            if !imp.warnings.is_empty() && warned.len() < 20 {
                warned.insert(imp.part.id.clone(), json!(imp.warnings));
            }
            if into_project {
                s.add_project_part(imp.part);
            }
        }
        let skipped: Vec<Value> = report.skipped.iter().take(100).map(|(n, why)| json!({"symbol": n, "reason": why})).collect();
        Ok(json!({"imported": ids.len(), "ids": ids, "out": dir, "skipped": skipped, "skipped_count": report.skipped.len(), "warnings": warned,
            "next": "library.search {\"query\": ...} finds them; sch.place.part {\"part\": id}. They are Unverified until library.verify."}))
    });

cmd!(LIB_IMPORT_PINS, "library.import_pins", "Import Pin Table", "Parse a pin table pasted from a datasheet (lines of `number, name, type, side`, separated by commas, tabs or semicolons; type and side are optional) into the `pins` list library.create_part takes. Types: in, out, bidir, power_in, power_out, passive, nc. A missing type is guessed from the name and listed in `guessed`.", edits: false,
    example: json!({"csv": "1, PB5, bidir\n2, PB3, bidir\n3, PB4, bidir\n4, GND, power_in\n5, PB0, bidir\n6, PB1, bidir\n7, PB2, bidir\n8, VCC, power_in"}),
    run: |_, v| {
        #[derive(Deserialize)]
        struct A { csv: String }
        let a: A = params("library.import_pins", v)?;
        let (pins, guessed) = make::parse_pin_table(&a.csv).map_err(Error::Refused)?;
        Ok(json!({"pins": pins, "count": pins.len(), "guessed": guessed}))
    });

cmd!(LIB_FOOTPRINTS, "library.footprints", "Footprint Generators", "List the footprint generators library.create_part knows and the params each takes.", edits: false,
    example: json!({}),
    run: |_, _| Ok(Value::Array(cf_parts::generate::GENERATORS.iter().map(|(n, p)| json!({"generator": n, "params": p})).collect())));

/// Which kind of part id a verification change may touch: only parts kept in the project's parts/ folder can change.
fn project_part(s: &Session, id: &str) -> Result<cf_parts::Part> {
    let part = s.library.get(id).cloned().ok_or_else(|| Error::Refused(format!("no part `{id}` in the library (try library.search)")))?;
    if !s.project_parts.contains(&part.id) {
        return Err(Error::Refused(format!("`{id}` is a built-in part; its trust is fixed in the program. Make your own copy with library.create_part (a new `id`, `\"footprint\": \"{id}\"`), check it against the datasheet, then library.verify the copy")));
    }
    Ok(part)
}

/// Save a changed project part and refresh the `Verified` parameter of every placed instance of it.
fn store_trust(s: &mut Session, part: cf_parts::Part) -> Result<Value> {
    let dir = project_parts_dir(s)?;
    part.save(&dir).map_err(|e| Error::Refused(e.to_string()))?;
    let label = part.trust().label();
    let set = |ps: &mut Vec<Param>| match ps.iter_mut().find(|p| p.name.eq_ignore_ascii_case("Verified")) {
        Some(p) => p.value = label.into(),
        None => ps.push(Param { name: "Verified".into(), value: label.into() }),
    };
    let mut designators = vec![];
    for sheet in &mut s.project.sheets {
        for item in &mut sheet.items {
            if let cf_model::sch::Kind::Component(c) = &mut item.kind && c.lib_ref == part.id {
                set(&mut c.params);
                designators.push(c.designator.clone());
            }
        }
    }
    for b in &mut s.project.boards {
        for c in b.components.iter_mut().filter(|c| designators.contains(&c.designator)) {
            set(&mut c.params);
        }
    }
    let out = json!({"id": part.id, "status": part.trust().label(), "verified": part.verified, "datasheet": part.datasheet, "datasheet_rev": part.datasheet_rev, "updated_instances": designators});
    s.add_project_part(part);
    Ok(out)
}

cmd!(LIB_VERIFY, "library.verify", "Verify Part", "Record that you checked a project part's symbol (pin names and numbers) and footprint (pad positions and sizes) against the manufacturer's datasheet. Refused when the part has no datasheet URL; pass `datasheet` (and `datasheet_rev`) to set one. Only do this after reading the datasheet: unverified parts are flagged by design.check and in the BOM. A KiCad-library comparison is not verification.", edits: true,
    example: json!({"part": "ATTINY85-20SU", "by": "sam", "notes": "pinout and SOIC-8 land pattern checked against DS40002196G", "datasheet": "https://ww1.microchip.com/downloads/en/DeviceDoc/ATtiny25-45-85-DataSheet-DS40002196G.pdf", "datasheet_rev": "G"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { part: String, by: String, #[serde(default)] notes: String, #[serde(default)] datasheet: Option<String>, #[serde(default)] datasheet_rev: Option<String> }
        let a: A = params("library.verify", v)?;
        let mut part = project_part(s, &a.part)?;
        if let Some(d) = a.datasheet { part.datasheet = d }
        if let Some(r) = a.datasheet_rev { part.datasheet_rev = r }
        if part.datasheet.trim().is_empty() {
            return Err(Error::Refused(format!("`{}` has no datasheet URL, so there is nothing to verify against; send `datasheet` (the manufacturer's PDF link) with library.verify", part.id)));
        }
        if a.by.trim().is_empty() {
            return Err(Error::Refused("say who checked it: `by`".into()));
        }
        let against = if part.datasheet_rev.is_empty() { part.datasheet.clone() } else { format!("{} rev {}", part.datasheet, part.datasheet_rev) };
        part.verified = Some(cf_parts::Verification { by: a.by, date: cf_parts::trust::today(), against, notes: a.notes });
        store_trust(s, part)
    });

cmd!(LIB_UNVERIFY, "library.unverify", "Unverify Part", "Remove the verification record of a project part, for example after its pins or footprint were edited.", edits: true,
    example: json!({"part": "ATTINY85-20SU"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { part: String }
        let a: A = params("library.unverify", v)?;
        let mut part = project_part(s, &a.part)?;
        part.verified = None;
        store_trust(s, part)
    });

#[cfg(test)]
mod tests {
    use crate::Session;
    use serde_json::json;

    fn attiny() -> serde_json::Value {
        crate::commands::all().into_iter().find(|c| c.id == "library.create_part").map(|c| (c.example)()).unwrap()
    }
    fn ap2112() -> serde_json::Value {
        json!({"mpn": "TEST-LDO-3.3", "manufacturer": "Diodes Inc", "description": "600 mA LDO, 3.3 V, SOT-23-5", "prefix": "U", "value": "TEST-LDO-3.3",
            "pins_csv": "1, VIN, power_in\n2, GND, power_in\n3, EN, in\n4, NC, nc\n5, VOUT, power_out", "footprint": {"generator": "sot23", "pins": 5}})
    }

    fn dir(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("cf-lib-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn made_parts_place_wire_and_reach_the_board() {
        let d = dir("make");
        let mut s = Session::default();
        s.run("project.new", json!({"name": "Mk"})).unwrap();
        let err = s.run("library.create_part", attiny()).unwrap_err().to_string();
        assert!(err.contains("save the project first"), "{err}");
        s.run("project.save", json!({"path": d.join("mk.ccprj")})).unwrap();
        s.run("library.create_part", attiny()).unwrap();
        s.run("library.create_part", ap2112()).unwrap();
        assert!(d.join("parts/ATTINY85-20SU.ccpart").exists());
        assert_eq!(s.run("library.search", json!({"query": "attiny"})).unwrap().as_array().unwrap().len(), 1);
        s.run("sch.sheet.add", json!({"name": "Main"})).unwrap();
        s.run("sch.place.part", json!({"sheet": 0, "part": "ATTINY85-20SU", "at": ["4000mil", "3000mil"], "designator": "U1"})).unwrap();
        s.run("sch.place.part", json!({"sheet": 0, "part": "TEST-LDO-3.3", "at": ["1500mil", "3000mil"], "designator": "U2"})).unwrap();
        s.run("sch.connect", json!({"from": "U2.5", "to": "U1.8"})).unwrap();
        s.run("sch.connect", json!({"from": "U2.2", "to": "U1.4"})).unwrap();
        s.run("pcb.board.add", json!({"name": "B"})).unwrap();
        s.run("pcb.update_from_schematic", json!({})).unwrap();
        let b = &s.project.boards[0];
        let net_of = |des: &str, pad: &str| {
            let c = b.components.iter().find(|c| c.designator == des).unwrap();
            c.footprint.items.iter().find_map(|i| match &i.kind {
                cf_model::pcb::Kind::Pad(p) if p.name == pad => p.net.map(|n| b.nets[n.0 as usize].name.clone()),
                _ => None,
            })
        };
        assert!(net_of("U1", "8").is_some() && net_of("U1", "8") == net_of("U2", "5"), "VCC joins VOUT");
        assert!(net_of("U1", "4").is_some() && net_of("U1", "4") == net_of("U2", "2"), "grounds join");
        // A new session in the same folder finds the parts again.
        let mut t = Session::default();
        t.run("project.open", json!({"path": d.join("mk.ccprj")})).unwrap();
        assert!(t.library.get("ATTINY85-20SU").is_some());
    }

    #[test]
    fn mismatches_are_refused_with_the_fix() {
        let d = dir("bad");
        let mut s = Session::default();
        s.run("project.save", json!({"path": d.join("x.ccprj")})).unwrap();
        let mut a = attiny();
        a["footprint"] = json!({"generator": "soic", "pins": 14});
        let err = s.run("library.create_part", a).unwrap_err().to_string();
        assert!(err.contains("pads with no pin"), "{err}");
        let err = s.run("library.create_part", json!({"mpn": "X", "pins_csv": "1, A", "footprint": {"generator": "bogus"}})).unwrap_err().to_string();
        assert!(err.contains("no footprint generator"), "{err}");
    }

    #[test]
    fn imports_a_pasted_pin_table_and_guesses_types() {
        let mut s = Session::default();
        let r = s.run("library.import_pins", json!({"csv": "Pin\tName\tType\n1\tVCC\n2\tSDA\tbidir\n3\tGND"})).unwrap();
        assert_eq!(r["count"], 3);
        assert_eq!(r["pins"][0]["type"], "power_in");
        assert_eq!(r["guessed"], json!(["1", "3"]));
    }

    #[test]
    fn exposed_pad_packages_get_an_ep_pin() {
        let d = dir("qfn");
        let mut s = Session::default();
        s.run("project.save", json!({"path": d.join("q.ccprj")})).unwrap();
        let pins: Vec<_> = (1..=16).map(|i| json!({"number": i.to_string(), "name": if i == 1 { "VDD".to_string() } else { format!("P{i}") }, "type": if i == 1 { "power_in" } else { "bidir" }})).collect();
        let r = s.run("library.create_part", json!({"mpn": "QFN16-TEST", "pins": pins, "footprint": {"generator": "qfn", "pins": 16, "pitch": 0.5, "body": 3.0, "ep": [1.7, 1.7]}})).unwrap();
        assert_eq!(r["pins"], 17);
        assert_eq!(r["pads"], 17);
    }

    #[test]
    fn builtin_ids_and_mpns_are_refused() {
        let d = dir("dup");
        let mut s = Session::default();
        s.run("project.new", json!({"name": "Dup"})).unwrap();
        s.run("project.save", json!({"path": d.join("d.ccprj")})).unwrap();
        let e = s.run("library.create_part", json!({"mpn": "AP2112K-3.3TRG1", "prefix": "U", "pins_csv": "1,A,in\n2,B,in\n3,C,in\n4,D,in\n5,E,out", "footprint": {"generator": "sot23", "pins": 5}})).unwrap_err().to_string();
        assert!(e.contains("already has") && e.contains("sch.place.part"), "{e}");
    }

    #[test]
    fn verifying_needs_a_datasheet_and_reaches_placed_parts() {
        let d = dir("verify");
        let mut s = Session::default();
        s.run("project.new", json!({"name": "V"})).unwrap();
        s.run("project.save", json!({"path": d.join("v.ccprj")})).unwrap();
        let mut no_ds = attiny();
        no_ds.as_object_mut().unwrap().remove("datasheet");
        no_ds["mpn"] = json!("NODS-1");
        s.run("library.create_part", no_ds).unwrap();
        let err = s.run("library.verify", json!({"part": "NODS-1", "by": "t"})).unwrap_err().to_string();
        assert!(err.contains("no datasheet URL"), "{err}");
        let err = s.run("library.verify", json!({"part": "RP2040", "by": "t"})).unwrap_err().to_string();
        assert!(err.contains("built-in"), "{err}");
        s.run("library.create_part", attiny()).unwrap();
        s.run("sch.sheet.add", json!({"name": "Main"})).unwrap();
        s.run("sch.place.part", json!({"sheet": 0, "part": "ATTINY85-20SU", "at": ["4000mil", "3000mil"], "designator": "U1"})).unwrap();
        let verified = |s: &Session| s.project.sch_components().find(|(_, c)| c.designator == "U1").map(|(_, c)| cf_model::param(&c.params, "Verified").unwrap().to_string()).unwrap();
        assert_eq!(verified(&s), "no");
        let r = s.run("library.verify", json!({"part": "ATTINY85-20SU", "by": "sam", "notes": "checked", "datasheet_rev": "G"})).unwrap();
        assert_eq!(r["status"], "yes");
        assert_eq!(verified(&s), "yes");
        let text = std::fs::read_to_string(d.join("parts/ATTINY85-20SU.ccpart")).unwrap();
        assert!(text.contains("\"verified\"") && text.contains("rev G"), "saved with the record");
        s.run("library.unverify", json!({"part": "ATTINY85-20SU"})).unwrap();
        assert_eq!(verified(&s), "no");
    }

    /// Wires never run over a pin end they should not join, and ERC flags one drawn by hand.
    #[test]
    fn connect_detours_around_neighbouring_pins_and_erc_flags_wires_over_pins() {
        let d = dir("route");
        let mut s = Session::default();
        s.run("project.new", json!({"name": "R"})).unwrap();
        s.run("project.save", json!({"path": d.join("r.ccprj")})).unwrap();
        s.run("library.create_part", attiny()).unwrap();
        s.run("sch.sheet.add", json!({"name": "Main"})).unwrap();
        s.run("sch.place.part", json!({"sheet": 0, "part": "ATTINY85-20SU", "at": ["4000mil", "3000mil"], "designator": "U1"})).unwrap();
        let pins = s.run("inspect.pins", json!({"designator": "U1"})).unwrap();
        let xy = |v: &serde_json::Value| if v.is_array() { (v[0].as_i64().unwrap(), v[1].as_i64().unwrap()) } else { (v["x"].as_i64().unwrap(), v["y"].as_i64().unwrap()) };
        let at = |n: &str| xy(&pins["pins"].as_array().unwrap().iter().find(|p| p["pin"] == n).unwrap()["at"]);
        // Pin 4 to a point level with pin 2's column: the straight L would run through pin 3's end.
        let (p2, p4) = (at("2"), at("4"));
        s.run("sch.connect", json!({"from": "U1.4", "to": [p2.0, p4.1 - 5_080_000]})).unwrap();
        s.run("sch.connect", json!({"from": "U1.2", "to": [p2.0 + 5_080_000, p2.1 - 10_160_000]})).unwrap();
        let nl = s.run("design.netlist", json!({})).unwrap();
        for net in nl["nets"].as_array().unwrap() {
            let pins = net["pins"].as_array().unwrap();
            assert!(!(pins.iter().any(|p| p["pin"] == "2") && pins.iter().any(|p| p["pin"] == "4")) && !(pins.iter().any(|p| p["pin"] == "3") && pins.iter().any(|p| p["pin"] == "4")), "shorted: {net}");
        }
        // A hand-drawn wire straight over pin 3's end (not stopping at it) does not connect it, and ERC warns.
        let h = at("3");
        s.run("sch.place.wire", json!({"sheet": 0, "points": [[h.0, h.1 - 1_000_000], [h.0, h.1 + 1_000_000]]})).unwrap();
        let erc = s.run("sch.erc", json!({})).unwrap();
        assert!(erc["violations"].as_array().unwrap().iter().any(|v| v["kind"] == "wire_through_pin" && v["severity"] == "warning" && v["message"].as_str().unwrap().contains("U1.3")), "{erc}");
        // Nothing clean to do: refuse with a hint.
        let e = s.run("sch.connect", json!({"from": "U1.1", "to": "U1.1"})).unwrap_err().to_string();
        assert!(e.contains("same point"), "{e}");
    }

    /// A tiny hand-written KiCad library becomes parts in the folder asked for, unverified, with the reasons for skips.
    #[test]
    fn library_import_kicad_makes_unverified_parts() {
        let dir = std::env::temp_dir().join(format!("cf-import-kicad-{}", std::process::id()));
        let pretty = dir.join("Fix.pretty");
        std::fs::create_dir_all(&pretty).unwrap();
        std::fs::write(dir.join("Fix.kicad_sym"), "(kicad_symbol_lib (symbol \"R\" (property \"Reference\" \"R\") (property \"Value\" \"R\") (property \"Footprint\" \"Fix:RES\") (symbol \"R_1_1\" (pin passive line (at 0 3.81 270) (length 1.27) (name \"~\") (number \"1\")) (pin passive line (at 0 -3.81 90) (length 1.27) (name \"~\") (number \"2\")))) (symbol \"X\" (property \"Reference\" \"U\") (symbol \"X_1_1\" (pin input line (at 0 0 0) (length 1) (name \"A\") (number \"1\")))))").unwrap();
        std::fs::write(pretty.join("RES.kicad_mod"), "(footprint \"RES\" (pad \"1\" smd rect (at -0.8 0) (size 0.9 0.9) (layers \"F.Cu\")) (pad \"2\" smd rect (at 0.8 0) (size 0.9 0.9) (layers \"F.Cu\")))").unwrap();
        let mut s = Session::default();
        let out = dir.join("out");
        let r = s.run("library.import.kicad", json!({"symbols": dir.join("Fix.kicad_sym"), "footprints": pretty, "out": out})).unwrap();
        assert_eq!(r["imported"], 1, "{r}");
        assert_eq!(r["skipped"][0]["symbol"], "X");
        let part = cf_parts::Part::load(&out.join("Fix_R.ccpart")).unwrap();
        assert_eq!(part.trust(), cf_parts::Trust::Unverified);
        assert_eq!(part.source, "imported from KiCad Fix:R");
        let e = s.run("library.import.kicad", json!({"symbols": dir.join("missing.kicad_sym")})).unwrap_err().to_string();
        assert!(e.contains("no symbol library"), "{e}");
        std::fs::remove_dir_all(dir).ok();
    }
}
