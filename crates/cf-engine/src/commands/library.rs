//! Making parts that are not in the library yet.

use crate::{Command, Error, Result, Session, params};
use cf_model::Param;
use cf_parts::make::{self, PinSpec, Recipe};
use serde::Deserialize;
use serde_json::{Value, json};

pub fn all() -> Vec<&'static Command> {
    vec![&LIB_CREATE_PART, &LIB_IMPORT_PINS, &LIB_FOOTPRINTS]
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
        let dir = std::env::temp_dir().join(format!("cf-lib-dup-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = Session::new();
        s.path = Some(dir.join("t.ccprj"));
        let e = s.run("library.create_part", json!({"mpn": "AP2112K-3.3TRG1", "prefix": "U", "pins_csv": "1,A,in\n2,B,in\n3,C,in\n4,D,in\n5,E,out", "footprint": {"generator": "sot23", "pins": 5}})).unwrap_err().to_string();
        assert!(e.contains("already has") && e.contains("sch.place.part"), "{e}");
    }
}
