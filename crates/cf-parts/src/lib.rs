//! Parts. A part is everything about one component in one file: symbol, footprint, the
//! manufacturer part number and parameters. Libraries are folders of `.ccpart` files kept in
//! git; there is no separate symbol or footprint library to keep in step.
//!
//! The built-in parts here are the starter set every project can use without a library.

use cf_model::geom::{Coord, Point, mil, mm, pt};
use cf_model::pcb::{self, Footprint, Hole, Layer, Pad, PadShape};
use cf_model::sch::{Pin, PinType, Shape, Symbol};
use cf_model::{Id, Param};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub mod generate;

pub const FORMAT: &str = "ccpart 1";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("not a part file: {0}")]
    Json(#[from] serde_json::Error),
    #[error("`{found}` is not a format this version reads (it reads `{FORMAT}`)")]
    Format { found: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Part {
    /// Stable id within its library, also the file name.
    pub id: String,
    #[serde(default)]
    pub mpn: String,
    #[serde(default)]
    pub manufacturer: String,
    pub description: String,
    /// Designator prefix: R, C, D, J, U...
    pub prefix: String,
    /// Parameters copied onto every placed instance (Value, Tolerance, ...).
    #[serde(default)]
    pub params: Vec<Param>,
    pub symbol: Symbol,
    pub footprint: Footprint,
}

#[derive(Serialize, Deserialize)]
struct File {
    format: String,
    #[serde(flatten)]
    part: Part,
}

impl Part {
    pub fn to_text(&self) -> String {
        // Struct field order and shortest round-trip floats make this canonical; LF and a final newline keep git happy.
        let mut s = serde_json::to_string_pretty(&File { format: FORMAT.into(), part: self.clone() }).expect("parts serialize");
        s.push('\n');
        s
    }
    pub fn parse(s: &str) -> Result<Part, Error> {
        let f: File = serde_json::from_str(s)?;
        if f.format != FORMAT {
            return Err(Error::Format { found: f.format });
        }
        Ok(f.part)
    }
    pub fn save(&self, dir: &Path) -> Result<std::path::PathBuf, Error> {
        let path = dir.join(format!("{}.ccpart", self.id));
        std::fs::write(&path, self.to_text())?;
        Ok(path)
    }
    pub fn load(path: &Path) -> Result<Part, Error> {
        Part::parse(&std::fs::read_to_string(path)?)
    }
    pub fn param(&self, name: &str) -> Option<&str> {
        cf_model::param(&self.params, name)
    }
    /// Words a search matches: id, MPN, manufacturer, description and parameter values.
    pub fn matches(&self, query: &str) -> bool {
        let hay = format!("{} {} {} {} {}", self.id, self.mpn, self.manufacturer, self.description, self.params.iter().map(|p| p.value.as_str()).collect::<Vec<_>>().join(" ")).to_lowercase();
        query.to_lowercase().split_whitespace().all(|w| hay.contains(w))
    }
}

/// Every `.ccpart` file in a folder (not recursive), sorted by id.
pub fn load_dir(dir: &Path) -> Result<Vec<Part>, Error> {
    let mut out = vec![];
    for e in std::fs::read_dir(dir)? {
        let p = e?.path();
        if p.extension().is_some_and(|x| x == "ccpart") {
            out.push(Part::load(&p)?);
        }
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(out)
}

/// A set of parts to place from: the built-ins plus any loaded libraries, later ones winning.
#[derive(Debug, Clone)]
pub struct Library {
    pub parts: Vec<Part>,
}

impl Default for Library {
    fn default() -> Library {
        Library { parts: builtin() }
    }
}

impl Library {
    pub fn get(&self, id: &str) -> Option<&Part> {
        self.parts.iter().rev().find(|p| p.id.eq_ignore_ascii_case(id))
    }
    pub fn search<'a>(&'a self, query: &'a str) -> impl Iterator<Item = &'a Part> + 'a {
        self.parts.iter().filter(move |p| p.matches(query))
    }
    pub fn add(&mut self, parts: impl IntoIterator<Item = Part>) {
        self.parts.extend(parts);
    }
}

// ---- built-ins

const LINE: Coord = 254_000; // 10 mil symbol lines
const SILK: Coord = 150_000;

fn pin(number: &str, name: &str, at: Point, angle: f64, length: Coord) -> Pin {
    Pin { number: number.into(), name: name.into(), at, length, angle, electrical: PinType::Passive, hidden: false, part: 0 }
}

fn mils(x: f64, y: f64) -> Point {
    pt(mil(x), mil(y))
}
fn mms(x: f64, y: f64) -> Point {
    pt(mm(x), mm(y))
}

fn item(n: u64, kind: pcb::Kind) -> pcb::Item {
    pcb::Item { id: Id(n), origin: None, net: None, kind }
}

fn silk(a: Point, b: Point) -> pcb::Kind {
    pcb::Kind::Track { layer: Layer::TopOverlay, a, b, width: SILK }
}

/// The designator text on silk. `.Designator` is replaced with the real one when placed.
fn designator(at: Point) -> pcb::Kind {
    pcb::Kind::Text(pcb::Text { layer: Layer::TopOverlay, at, text: ".Designator".into(), height: mm(1.0), stroke: SILK, angle: 0.0, mirror: false })
}

fn smd(name: &str, at: Point, size: Point) -> pcb::Kind {
    pcb::Kind::Pad(Pad { name: name.into(), at, angle: 0.0, layer: Layer::Copper(0), shape: PadShape::RoundRect(25), size, bottom: None, hole: None, net: None })
}

fn tht(name: &str, at: Point, size: Coord, drill: Coord, square: bool) -> pcb::Kind {
    pcb::Kind::Pad(Pad {
        name: name.into(),
        at,
        angle: 0.0,
        layer: Layer::MultiLayer,
        shape: if square { PadShape::Rect } else { PadShape::Round },
        size: pt(size, size),
        bottom: None,
        hole: Some(Hole { diameter: drill, slot: None, plated: true }),
        net: None,
    })
}

/// A two-pad chip footprint (0402/0603/0805...): pad centre spacing, pad size.
fn chip(name: &str, pitch: f64, pad: (f64, f64), body: (f64, f64), polarised: bool) -> Footprint {
    let (bx, by) = (body.0 / 2.0, body.1 / 2.0 + 0.15);
    let mut items = vec![item(1, smd("1", mms(-pitch / 2.0, 0.0), mms(pad.0, pad.1))), item(2, smd("2", mms(pitch / 2.0, 0.0), mms(pad.0, pad.1)))];
    let inner = pitch / 2.0 - pad.0 / 2.0 - 0.2;
    items.push(item(3, silk(mms(-inner, by), mms(inner, by))));
    items.push(item(4, silk(mms(-inner, -by), mms(inner, -by))));
    if polarised {
        // A bar beside pad 1 (the cathode).
        let x = -(pitch / 2.0 + pad.0 / 2.0 + 0.3);
        items.push(item(5, silk(mms(x, pad.1 / 2.0), mms(x, -pad.1 / 2.0))));
    }
    items.push(item(6, designator(mms(0.0, by + 0.9))));
    let _ = bx;
    Footprint { name: name.into(), description: String::new(), items, bodies: vec![] }
}

fn two_pin_symbol(shapes: Vec<Shape>, names: [&str; 2], numbers: [&str; 2], half: f64) -> Symbol {
    let len = mil(200.0 - half);
    Symbol { pins: vec![pin(numbers[0], names[0], mils(-half, 0.0), 180.0, len), pin(numbers[1], names[1], mils(half, 0.0), 0.0, len)], shapes }
}

/// The starter parts: chip resistors, capacitors and LEDs, transistors, regulators, ICs in
/// SOT-23/SOIC/TSSOP, headers, connectors, a switch, a crystal and a USB-C receptacle. All are
/// generated from parameters in [`mod@generate`].
pub fn builtin() -> Vec<Part> {
    generate::all()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtins_round_trip_and_line_up() {
        let lib = Library::default();
        for p in &lib.parts {
            assert_eq!(&Part::parse(&p.to_text()).unwrap(), p, "{}", p.id);
            // Every pin's connection point is on the 100 mil grid, so wires snap to it.
            for pin in &p.symbol.pins {
                let h = pin.hot();
                assert!(h.x % mil(100.0) == 0 && h.y % mil(100.0) == 0, "{} pin {} at {h:?}", p.id, pin.number);
            }
            // Every symbol pin has at least one pad of the same name (shield and USB-C A/B
            // duplicates share a name), and every pad belongs to a pin.
            let pads: Vec<&Pad> = p.footprint.items.iter().filter_map(|i| if let pcb::Kind::Pad(pad) = &i.kind { Some(pad) } else { None }).collect();
            for pin in &p.symbol.pins {
                assert!(pads.iter().any(|pad| pad.name == pin.number), "{} pin {}", p.id, pin.number);
            }
            for pad in &pads {
                assert!(p.symbol.pins.iter().any(|pin| pin.number == pad.name), "{} pad {}", p.id, pad.name);
            }
            let mut seen = std::collections::HashSet::new();
            assert!(p.symbol.pins.iter().all(|pin| seen.insert(&pin.number)), "{} duplicate pin number", p.id);
            // Pads keep 0.1 mm apart.
            for (i, a) in pads.iter().enumerate() {
                for b in &pads[i + 1..] {
                    let dx = (a.at.x - b.at.x).abs() - (a.size.x + b.size.x) / 2;
                    let dy = (a.at.y - b.at.y).abs() - (a.size.y + b.size.y) / 2;
                    assert!(dx >= mm(0.1) || dy >= mm(0.1), "{}: pads {} and {} overlap", p.id, a.name, b.name);
                }
            }
        }
        assert_eq!(lib.search("0603 led").count(), 1);
        for id in ["RES-0402", "CAP-0805", "LED-1206", "SOT23-NPN", "SOT23-NMOS", "LDO-SOT23-5", "SOIC-8", "TSSOP-20", "HDR-2x05-2.54", "JST-PH-4", "SW-TACT-6MM", "XTAL-3225", "USB-C-16P"] {
            assert!(lib.get(id).is_some(), "{id}");
        }
        let mut ids: Vec<_> = lib.parts.iter().map(|p| &p.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), lib.parts.len(), "duplicate ids");
        let centres: Vec<i64> = lib.get("RES-0603").unwrap().footprint.items.iter().filter_map(|i| if let pcb::Kind::Pad(p) = &i.kind { Some(p.at.x) } else { None }).collect();
        assert_eq!(centres, vec![mm(-0.825), mm(0.825)]);
        assert_eq!(lib.get("res-0603").unwrap().prefix, "R");
    }

    #[test]
    fn newer_format_is_refused() {
        let s = Library::default().parts[0].to_text().replace(FORMAT, "ccpart 9");
        assert!(Part::parse(&s).unwrap_err().to_string().contains("ccpart 9"));
    }
}
