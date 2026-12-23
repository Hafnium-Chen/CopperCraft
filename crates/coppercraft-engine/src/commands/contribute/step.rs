//! A STEP model with its shape and nothing else. CAD programs write who drew it, on which
//! computer, from which file and under which names into the header, comments and labels. Here the
//! header is written new and a label is kept only when it is one of a fixed list of STEP's own
//! words, so what is left is geometry, units and colours.

/// STEP's own words: units, colours and the names every exporter writes. In lower case.
const WORDS: &[&str] = &[
    "", "none", "3d", "part", "detail", "assembly", "mechanical", "design", "part definition", "automotive_design", "automotive design", "config_control_design", "configuration controlled 3d designs of mechanical parts and assemblies",
    "core data for automotive mechanical design processes", "managed model based 3d engineering", "ap242_managed_model_based_3d_engineering_mim_lf", "international standard", "draft international standard",
    "distance_accuracy_value", "distance accuracy value", "confusion accuracy", "maximum model space aberration", "maximum tolerance", "inch", "inches", "millimetre", "millimeter", "metre", "meter", "centimetre", "centimeter",
    "micrometre", "foot", "mil", "degree", "degrees", "radian", "steradian", "curve font", "continuous", "red", "green", "blue", "yellow", "magenta", "cyan", "black", "white",
];

const SCHEMAS: &[&str] = &["AUTOMOTIVE_DESIGN", "CONFIG_CONTROL_DESIGN", "AP203_CONFIGURATION_CONTROLLED_3D_DESIGN_OF_MECHANICAL_PARTS_AND_ASSEMBLIES_MIM_LF", "AP214E3_2010", "AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF"];

/// The model in `bytes` with only its geometry, units and colours. The error says what to do.
pub fn clean(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let bad = |why: &str| format!("the STEP file cannot be cleaned for sharing: {why}; export it again from your CAD tool as STEP AP214");
    let statements = statements(bytes).ok_or_else(|| bad("a text or comment in it never ends"))?;
    let word = |s: &Statement| s.code.trim().to_ascii_uppercase();
    if statements.first().is_none_or(|s| word(s) != "ISO-10303-21") {
        return Err(bad("it does not start like one"));
    }
    let (mut schema, mut data, mut section) = (None, None::<String>, String::new());
    for s in &statements[1..] {
        let w = word(s);
        if section.is_empty() {
            section = w.split('(').next().unwrap_or("").trim().to_string();
            if section == "DATA" && data.replace(String::new()).is_some() {
                return Err(bad("it has more than one DATA section"));
            }
            if section.starts_with("END-ISO") { break }
        } else if w == "ENDSEC" {
            section.clear();
        } else if section == "HEADER" && w.starts_with("FILE_SCHEMA") {
            schema = s.texts.iter().find_map(|t| known_schema(t));
        } else if section == "DATA" {
            let code = s.code.trim();
            if !code.starts_with('#') || !code.chars().all(|c| c.is_ascii_alphanumeric() || c.is_ascii_whitespace() || "_#=(),.+-*$'".contains(c)) {
                return Err(bad("it has records that are not standard STEP"));
            }
            let out = data.get_or_insert_default();
            let mut texts = s.texts.iter();
            for c in code.chars() {
                out.push(c);
                if c == '\'' {
                    let text = texts.next().map(String::as_str).unwrap_or("");
                    if WORDS.contains(&text.to_ascii_lowercase().as_str()) { out.push_str(text) }
                    out.push('\'');
                }
            }
            out.push_str(";\n");
        }
    }
    let data = data.filter(|d| !d.is_empty()).ok_or_else(|| bad("it holds no shape"))?;
    let schema = schema.unwrap_or_else(|| "AUTOMOTIVE_DESIGN".into());
    Ok(format!("ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION((''),'2;1');\nFILE_NAME('','',(''),(''),'','','');\nFILE_SCHEMA(('{schema}'));\nENDSEC;\nDATA;\n{data}ENDSEC;\nEND-ISO-10303-21;\n").into_bytes())
}

/// The schema a header names, if it is a known one, with its object identifier when that is numbers.
fn known_schema(text: &str) -> Option<String> {
    let mut words = text.split_whitespace();
    let first = words.next()?;
    let name = SCHEMAS.iter().find(|s| s.eq_ignore_ascii_case(first))?;
    let id: Vec<&str> = words.collect();
    let numbers = id.len() > 2 && id[0] == "{" && id[id.len() - 1] == "}" && id[1..id.len() - 1].iter().all(|w| w.len() < 7 && w.bytes().all(|b| b.is_ascii_digit()));
    Some(if numbers { format!("{name} {}", id.join(" ")) } else { name.to_string() })
}

/// One statement: its text up to the `;`, with each string cut to a single `'`, and the strings.
struct Statement {
    code: String,
    texts: Vec<String>,
}

/// The file's statements without its comments, or None when a string or comment does not end.
fn statements(bytes: &[u8]) -> Option<Vec<Statement>> {
    let (mut out, mut now, mut i) = (vec![], Statement { code: String::new(), texts: vec![] }, 0);
    while i < bytes.len() {
        match bytes[i] {
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                i += 2 + bytes[i + 2..].windows(2).position(|w| w == b"*/")? + 2;
                continue;
            }
            b'\'' => {
                let mut text = vec![];
                loop {
                    i += 1;
                    match (*bytes.get(i)?, bytes.get(i + 1)) {
                        (b'\'', Some(b'\'')) => {
                            text.push(b'\'');
                            i += 1;
                        }
                        (b'\'', _) => break,
                        (c, _) => text.push(c),
                    }
                }
                now.code.push('\'');
                now.texts.push(String::from_utf8_lossy(&text).into_owned());
            }
            b';' => out.push(std::mem::replace(&mut now, Statement { code: String::new(), texts: vec![] })),
            c => now.code.push(char::from(c)),
        }
        i += 1;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOX: &str = include_str!("../../../../coppercraft-models/tests/box.step");

    #[test]
    fn a_model_keeps_its_shape_and_loses_every_word_of_its_own() {
        let secret = "SamsLaptop";
        let dirty = BOX
            .replace("'box.step'", "'C:\\\\Users\\\\Sam\\\\SamsLaptop.step'")
            .replace("('t')", "('SamsLaptop')")
            .replace("DATA;\n", "DATA;\n/* SamsLaptop; it''s 'here */\n#9001=PRODUCT('SamsLaptop','it''s; SamsLaptop',\n'SamsLaptop',());\n#9002=(CONVERSION_BASED_UNIT('INCH',#1)LENGTH_UNIT()NAMED_UNIT(#1));\n")
            + "SamsLaptop";
        let out = String::from_utf8(clean(dirty.as_bytes()).unwrap()).unwrap();
        assert!(!out.contains(secret) && !out.contains("Users"), "{out}");
        assert!(out.contains("#9001=PRODUCT('','',\n'',());") && out.contains("CONVERSION_BASED_UNIT('INCH',#1)"), "{out}");
        assert!(out.contains("FILE_SCHEMA(('AUTOMOTIVE_DESIGN { 1 0 10303 214 1 1 1 1 }'));"));
        assert_eq!(clean(out.as_bytes()).unwrap(), out.as_bytes(), "cleaning twice changes nothing");
        let (a, b) = (coppercraft_models::mesh_of_step(BOX.as_bytes()).unwrap(), coppercraft_models::mesh_of_step(&clean(BOX.as_bytes()).unwrap()).unwrap());
        assert_eq!((format!("{:?}", a.positions), a.triangles.len()), (format!("{:?}", b.positions), b.triangles.len()));
    }

    #[test]
    fn a_file_that_cannot_be_cleaned_is_refused() {
        for (text, why) in [
            ("", "does not start"),
            ("ISO-10303-21;\nHEADER;\nENDSEC;\nDATA;\nENDSEC;\nEND-ISO-10303-21;\n", "no shape"),
            ("ISO-10303-21;\nDATA;\n#1=A('x);\nENDSEC;", "never ends"),
            ("ISO-10303-21;\nDATA;\n#1=!SAMS_OWN('x');\nENDSEC;", "not standard"),
            ("ISO-10303-21;\nDATA;\n#1=A();\nENDSEC;\nDATA;\n#2=A();\nENDSEC;", "more than one"),
        ] {
            let e = clean(text.as_bytes()).unwrap_err();
            assert!(e.contains(why) && e.contains("export it again"), "{e}");
        }
    }
}
