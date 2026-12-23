//! What of a part may leave this computer. A sent part is built here, field by field, from the
//! fields on the list; nothing is copied whole and then tidied. Every struct is written out in
//! full, so a field added to one does not compile here until someone decides about it.

use super::step;
use coppercraft_model::sch::{self, Symbol};
use coppercraft_model::{Id, Param, pcb};
use coppercraft_parts::{Part, Verification};

/// The parameters that describe the part itself. Every other one stays here: supplier and order
/// numbers, prices, comments and whatever a company adds of its own.
const PARAMS: &[&str] = &[
    "Value", "Tolerance", "Package", "Case", "Power", "Power Rating", "Voltage", "Voltage Rating", "Current", "Current Rating", "Dielectric", "Resistance", "Capacitance", "Inductance", "Impedance",
    "Frequency", "Frequency Tolerance", "Frequency Stability", "Load", "Load Capacitance", "ESR", "DCR", "DC Resistance", "Saturation Current", "Forward Voltage", "Reverse Voltage", "Wavelength", "Color", "Colour",
    "Temperature", "Temperature Range", "Operating Temperature", "Temperature Coefficient", "Pitch", "Positions", "Rows", "Mounting",
];

/// The cleaned 3D models of the parts being looked at. Equal files have one place, so two parts
/// with the same model are equal whatever their model files are called.
#[derive(Default)]
pub struct Pool(pub Vec<Vec<u8>>);

const POOLED: &str = "model:";

impl Pool {
    fn add(&mut self, bytes: Vec<u8>) -> String {
        let at = self.0.iter().position(|b| *b == bytes).unwrap_or_else(|| {
            self.0.push(bytes);
            self.0.len() - 1
        });
        format!("{POOLED}{at}")
    }

    /// The model a cleaned part's model path stands for; None for a path into KiCad's own library.
    pub fn of(&self, path: &str) -> Option<&Vec<u8>> {
        self.0.get(path.strip_prefix(POOLED)?.parse::<usize>().ok()?)
    }
}

/// A part as it may be sent.
pub struct Clean {
    /// Its model paths are places in the [`Pool`], or paths into KiCad's own library.
    pub part: Part,
    /// What it has that stays here, by name.
    pub left_out: Vec<String>,
    /// 3D models that could not be read, each with why.
    pub models: Vec<String>,
}

/// Where the bytes of a model come from: a path as the part has it, or one embedded in the project.
pub enum Source<'a> {
    File(&'a str),
    Embedded(Id),
}

type Load<'a> = &'a dyn Fn(Source) -> Result<Vec<u8>, String>;

/// `p` with only what may be sent.
pub fn clean(p: &Part, pool: &mut Pool, load: Load) -> Clean {
    let mut out = Clean { part: Part::default(), left_out: vec![], models: vec![] };
    let Part { id, mpn, manufacturer, description, prefix, params, symbol, footprint, datasheet, datasheet_rev, verified, checked_against, model3d, source, units, footprint_source } = p;
    let (sent, kept): (Vec<&Param>, Vec<&Param>) = params.iter().partition(|p| PARAMS.iter().any(|a| a.eq_ignore_ascii_case(p.name.trim())));
    out.left_out.extend(kept.iter().map(|p| format!("the parameter {}", p.name)));
    for (what, value) in [("the reference it was compared with", checked_against), ("where it was imported from", source)] {
        if !value.is_empty() { out.left_out.push(what.into()) }
    }
    if footprint_source.is_some() { out.left_out.push("the numbers its footprint was drawn from".into()) }
    let link = datasheet.trim();
    if !link.is_empty() && !public_link(link) { out.left_out.push("the datasheet, which is not a public web link".into()) }
    let verified = verified.as_ref().and_then(|v| {
        let Verification { by, date, against, notes } = v;
        if private_place(against).is_some() || private_place(by).is_some() {
            out.left_out.push("its verified mark, which names a file on this computer: it is sent as not verified".into());
            return None;
        }
        if !notes.trim().is_empty() { out.left_out.push("the notes of its datasheet check".into()) }
        Some(Verification { by: by.clone(), date: date.clone(), against: against.clone(), notes: String::new() })
    });
    let mut model = |path: Source, out: &mut Clean| -> String {
        if let Source::File(p) = path {
            if p.is_empty() { return String::new() }
            if stock_model(p) { return p.to_string() }
        }
        match load(path).and_then(|b| step::clean(&b)) {
            Ok(bytes) => pool.add(bytes),
            Err(e) => {
                out.models.push(e);
                String::new()
            }
        }
    };
    let own = model(Source::File(model3d), &mut out);
    let fp = clean_footprint(footprint, &mut out, &mut model);
    out.part = Part {
        id: id.clone(),
        mpn: mpn.clone(),
        manufacturer: manufacturer.clone(),
        description: description.clone(),
        prefix: prefix.clone(),
        params: sent.iter().map(|p| Param { name: p.name.trim().to_string(), value: p.value.clone() }).collect(),
        symbol: clean_symbol(symbol),
        footprint: fp,
        datasheet: if public_link(link) { link.to_string() } else { String::new() },
        datasheet_rev: if verified.is_some() { datasheet_rev.clone() } else { String::new() },
        verified,
        checked_against: String::new(),
        model3d: own,
        source: String::new(),
        units: units.iter().map(clean_symbol).collect(),
        footprint_source: None,
    };
    out
}

fn clean_symbol(s: &Symbol) -> Symbol {
    let Symbol { pins, shapes, styles } = s;
    let pin = |p: &sch::Pin| {
        let sch::Pin { number, name, at, length, angle, electrical, hidden, hide_number, hide_name, part, number_size, name_size, hidden_net } = p;
        sch::Pin {
            number: number.clone(), name: name.clone(), at: *at, length: *length, angle: *angle, electrical: *electrical, hidden: *hidden, hide_number: *hide_number, hide_name: *hide_name,
            part: *part, number_size: *number_size, name_size: *name_size, hidden_net: hidden_net.clone(),
        }
    };
    let shape = |s: &sch::Shape| {
        use sch::Shape as S;
        match s {
            S::Line { a, b, width } => S::Line { a: *a, b: *b, width: *width },
            S::Polyline { points, width } => S::Polyline { points: points.clone(), width: *width },
            S::Polygon { points, width, filled } => S::Polygon { points: points.clone(), width: *width, filled: *filled },
            S::Rect { a, b, width, filled } => S::Rect { a: *a, b: *b, width: *width, filled: *filled },
            S::RoundRect { a, b, radius, width, filled } => S::RoundRect { a: *a, b: *b, radius: *radius, width: *width, filled: *filled },
            S::Arc { arc, width } => S::Arc { arc: *arc, width: *width },
            S::Ellipse { centre, radius, width, filled } => S::Ellipse { centre: *centre, radius: *radius, width: *width, filled: *filled },
            S::Bezier { points, width } => S::Bezier { points: points.clone(), width: *width },
            S::Text(sch::Text { at, text, size, angle, justify, font }) => S::Text(sch::Text { at: *at, text: text.clone(), size: *size, angle: *angle, justify: *justify, font: font.clone() }),
        }
    };
    let style = |s: &sch::Style| {
        let sch::Style { color, fill, dash, hollow } = *s;
        sch::Style { color, fill, dash, hollow }
    };
    Symbol { pins: pins.iter().map(pin).collect(), shapes: shapes.iter().map(shape).collect(), styles: styles.iter().map(style).collect() }
}

fn clean_footprint(f: &pcb::Footprint, out: &mut Clean, model: &mut dyn FnMut(Source, &mut Clean) -> String) -> pcb::Footprint {
    let pcb::Footprint { name, description, items, bodies } = f;
    let drawn: Vec<pcb::Kind> = items.iter().filter_map(|i| clean_kind(&i.kind)).collect();
    if drawn.len() < items.len() { out.left_out.push("pours and dimensions drawn on its footprint".into()) }
    let bodies = bodies.iter().map(|b| {
        let pcb::Body { model: embedded, layer, outline, standoff, height, params, placement, file, origin: _ } = b;
        if !params.is_empty() { out.left_out.push("the parameters of its 3D bodies".into()) }
        let from = embedded.map_or(Source::File(file), Source::Embedded);
        let placement = placement.map(|m| {
            let pcb::ModelPlacement { offset, angle, rotation, dz, scale } = m;
            pcb::ModelPlacement { offset, angle, rotation, dz, scale }
        });
        pcb::Body { model: None, layer: *layer, outline: outline.clone(), standoff: *standoff, height: *height, params: vec![], placement, file: model(from, out), origin: None }
    }).collect();
    let items = (1..).zip(drawn).map(|(id, kind)| pcb::Item { id: Id(id), origin: None, net: None, kind }).collect();
    out.left_out.dedup();
    pcb::Footprint { name: name.clone(), description: description.clone(), items, bodies }
}

fn clean_kind(k: &pcb::Kind) -> Option<pcb::Kind> {
    use pcb::Kind as K;
    Some(match k {
        K::Track { layer, a, b, width } => K::Track { layer: *layer, a: *a, b: *b, width: *width },
        K::Arc { layer, arc, width } => K::Arc { layer: *layer, arc: *arc, width: *width },
        K::Via(pcb::Via { at, diameter, hole, from, to }) => K::Via(pcb::Via { at: *at, diameter: *diameter, hole: *hole, from: *from, to: *to }),
        K::Pad(p) => {
            let pcb::Pad { name, at, angle, layer, shape, size, bottom, mid, expansion, hole, net: _ } = p;
            let hole = hole.as_ref().map(|pcb::Hole { diameter, slot, plated }| pcb::Hole { diameter: *diameter, slot: *slot, plated: *plated });
            K::Pad(pcb::Pad { name: name.clone(), at: *at, angle: *angle, layer: *layer, shape: *shape, size: *size, bottom: *bottom, mid: *mid, expansion: *expansion, hole, net: None })
        }
        K::Fill { layer, a, b, angle } => K::Fill { layer: *layer, a: *a, b: *b, angle: *angle },
        K::Region { layer, polygon, kind } => K::Region { layer: *layer, polygon: polygon.clone(), kind: *kind },
        K::Text(pcb::Text { layer, at, text, height, stroke, angle, mirror, font }) => {
            K::Text(pcb::Text { layer: *layer, at: *at, text: text.clone(), height: *height, stroke: *stroke, angle: *angle, mirror: *mirror, font: font.clone() })
        }
        // They belong to a board: a pour has a net and a fill, a dimension a text of its own.
        K::Pour(_) | K::Dimension(_) => return None,
    })
}

/// A path into the 3D model library KiCad installs, which is the same on every computer.
fn stock_model(path: &str) -> bool {
    let Some((var, rest)) = path.strip_prefix("${KICAD").and_then(|p| p.split_once("_3DMODEL_DIR}/")) else { return false };
    let plain = |s: &str| !s.is_empty() && !s.starts_with('.') && s.chars().all(|c| c.is_ascii_alphanumeric() || "._-+,()".contains(c));
    let ext = rest.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    var.chars().all(|c| c.is_ascii_digit()) && rest.split_once('/').is_some_and(|(folder, file)| folder.ends_with(".3dshapes") && plain(folder) && plain(file)) && ext.is_some_and(|e| ["step", "stp", "wrl"].contains(&e.as_str()))
}

/// A web address anyone can open: no computer on the local network, and no password or key in it.
pub fn public_link(link: &str) -> bool {
    let lower = link.to_ascii_lowercase();
    let Some(rest) = lower.strip_prefix("https://").or_else(|| lower.strip_prefix("http://")) else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let name = host.split(':').next().unwrap_or("");
    let last = name.rsplit('.').next().unwrap_or("");
    let secret = ["token=", "signature=", "password=", "apikey=", "api_key=", "sessionid=", "x-amz-", "sig="];
    !link.contains(|c: char| c.is_whitespace() || c.is_control() || c == '\\')
        && !host.contains(['@', '[', '%'])
        && name.contains('.')
        && last.len() > 1
        && last.chars().all(|c| c.is_ascii_alphabetic() || c == '-')
        && !["local", "lan", "internal", "corp", "home", "localdomain", "localhost", "intranet", "private", "test", "invalid"].contains(&last)
        && !secret.iter().any(|s| rest.contains(s))
}

/// Why `text` may not be sent: it names a place on this computer, or a price.
pub fn private_place(text: &str) -> Option<&'static str> {
    if text.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\t' | '\r')) {
        return Some("holds characters that cannot be seen");
    }
    if money(text) {
        return Some("holds a price");
    }
    // A web address may have /home/ in it.
    let words: Vec<String> = text.split_whitespace().filter(|w| !public_link(w.trim_matches(['(', ')', ',', ';', '"', '<', '>']))).map(|w| w.to_lowercase().replace('\\', "/")).collect();
    let words = words.join(" ");
    let home = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")).unwrap_or_default().to_lowercase().replace('\\', "/");
    let roots = ["/users/", "/home/", "/volumes/", "/private/", "/tmp/", "/var/", "/mnt/", "/media/", "/root/", "/opt/", "file:", "~/", "smb:", "afp:"];
    let drive = words.as_bytes().windows(3).enumerate().any(|(i, w)| w[0].is_ascii_alphabetic() && &w[1..] == b":/" && (i == 0 || !words.as_bytes()[i - 1].is_ascii_alphanumeric()));
    let share = words.split(' ').any(|w| w.starts_with("//") && w.len() > 2);
    let here = home.len() > 3 && words.contains(&home);
    (drive || share || here || roots.iter().any(|r| words.contains(r)) || words.contains(".ccprj")).then_some("names a file or folder")
}

/// A currency sign or code beside a number.
fn money(text: &str) -> bool {
    let c: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).collect();
    let digit = |i: Option<usize>| i.and_then(|i| c.get(i)).is_some_and(char::is_ascii_digit);
    let sign = c.iter().enumerate().any(|(i, ch)| "$€£¥₹".contains(*ch) && (digit(Some(i + 1)) || digit(i.checked_sub(1))));
    let words: Vec<&str> = text.split(|c: char| !c.is_ascii_alphanumeric() && c != '.').filter(|w| !w.is_empty()).collect();
    let code = |w: &str| ["USD", "EUR", "GBP", "AUD", "CNY", "RMB", "JPY"].contains(&w);
    let number = |w: Option<&&str>| w.is_some_and(|w| w.starts_with(|c: char| c.is_ascii_digit()));
    sign || words.iter().enumerate().any(|(i, w)| code(w) && (number(words.get(i + 1)) || i > 0 && number(words.get(i - 1))))
}

/// Every text of a cleaned part, with the name of what holds it.
pub fn texts(p: &Part) -> Vec<(String, &str)> {
    let mut out: Vec<(String, &str)> = vec![("part name".into(), &p.id), ("maker's part number".into(), &p.mpn), ("maker".into(), &p.manufacturer), ("description".into(), &p.description), ("designator letters".into(), &p.prefix)];
    out.extend(p.params.iter().map(|x| (format!("parameter {}", x.name), x.value.as_str())));
    out.push(("datasheet link".into(), &p.datasheet));
    out.push(("datasheet revision".into(), &p.datasheet_rev));
    if let Some(v) = &p.verified { out.extend([("name of who checked it".into(), v.by.as_str()), ("date of its check".into(), &v.date), ("datasheet it was checked against".into(), &v.against)]) }
    for y in std::iter::once(&p.symbol).chain(&p.units) {
        for n in &y.pins { out.extend([(format!("number of pin {}", n.number), n.number.as_str()), (format!("name of pin {}", n.number), n.name.as_str()), (format!("net of pin {}", n.number), n.hidden_net.as_deref().unwrap_or(""))]) }
        out.extend(y.shapes.iter().filter_map(|s| if let sch::Shape::Text(t) = s { Some(t) } else { None }).flat_map(|t| [("text on its symbol".into(), t.text.as_str()), ("font on its symbol".into(), family(&t.font))]));
    }
    out.extend([("footprint name".into(), p.footprint.name.as_str()), ("footprint description".into(), p.footprint.description.as_str())]);
    for i in &p.footprint.items {
        match &i.kind {
            pcb::Kind::Pad(d) => out.push(("name of a pad".into(), &d.name)),
            pcb::Kind::Text(t) => out.extend([("text on its footprint".into(), t.text.as_str()), ("font on its footprint".into(), family(&t.font))]),
            _ => {}
        }
    }
    out.extend(p.models().filter(|m| m.starts_with("${")).map(|m| ("3D model of KiCad's own library".into(), m)));
    let mut seen = std::collections::HashSet::new();
    out.retain(|x| !x.1.trim().is_empty() && seen.insert(x.clone()));
    out
}

fn family(f: &pcb::TextFont) -> &str {
    if let pcb::TextFont::TrueType { family, .. } = f { family } else { "" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_public_links_and_kicads_own_models_keep_their_address() {
        for yes in ["https://www.ti.com/lit/ds/symlink/tlv9061.pdf", "http://example.com/a.pdf?rev=2", "https://example.com:8443/home/a.pdf"] {
            assert!(public_link(yes), "{yes}");
        }
        for no in ["", "a.pdf", "file:///Users/sam/a.pdf", "https://nas/a.pdf", "https://nas.local/a.pdf", "http://192.168.1.4/a.pdf", "https://sam:pw@example.com/a.pdf", "https://example.com/a.pdf?token=abc", "https://example.com/a b.pdf", "/Users/sam/a.pdf", "http://localhost/a.pdf"] {
            assert!(!public_link(no), "{no}");
        }
        assert!(stock_model("${KICAD10_3DMODEL_DIR}/Package_SO.3dshapes/SOIC-8_3.9x4.9mm_P1.27mm.step"));
        for no in ["${KICAD10_3DMODEL_DIR}/../../Users/sam/a.step", "${KICAD10_3DMODEL_DIR}/sam/a.step", "${KIPRJMOD}/a.step", "${KICAD_ACME_3DMODEL_DIR}/a.3dshapes/a.step", "/a.3dshapes/a.step"] {
            assert!(!stock_model(no), "{no}");
        }
    }

    #[test]
    fn file_locations_and_prices_are_found_and_ordinary_text_is_not() {
        for no in ["see /Users/sam/a.pdf", "C:\\parts\\a", "from D:/lib", "\\\\nas\\share", "~/lib", "file:a", "$0.12 each", "0.12 EUR at 1000", "Job1.ccprj", "a\u{0}b"] {
            assert!(private_place(no).is_some(), "{no}");
        }
        for yes in ["", "IN+/OUT-", "/RESET", "10k 1% 0402", "Op-amp, rail to rail (https://example.com/home/a.pdf)", "SDA/MOSI", "US$", "EUROPE", "1:1 transformer", "A//B"] {
            assert_eq!(private_place(yes), None, "{yes}");
        }
    }
}
