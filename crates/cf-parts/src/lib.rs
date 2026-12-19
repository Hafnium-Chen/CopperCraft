//! Parts. A part is everything about one component in one file: symbol, footprint, the
//! manufacturer part number and parameters. Libraries are folders of `.cfpart` files kept in
//! git; there is no separate symbol or footprint library to keep in step.
//!
//! The built-in parts here are the starter set every project can use without a library.

use cf_model::geom::{Coord, Point, mil, mm, pt};
use cf_model::pcb::{self, Footprint, Hole, Layer, Pad, PadShape};
use cf_model::sch::{Justify, Pin, PinType, Shape, Symbol, Text};
use cf_model::{Id, Param};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const FORMAT: &str = "cfpart 1";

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
        serde_json::to_string_pretty(&File { format: FORMAT.into(), part: self.clone() }).expect("parts serialize")
    }
    pub fn parse(s: &str) -> Result<Part, Error> {
        let f: File = serde_json::from_str(s)?;
        if f.format != FORMAT {
            return Err(Error::Format { found: f.format });
        }
        Ok(f.part)
    }
    pub fn save(&self, dir: &Path) -> Result<std::path::PathBuf, Error> {
        let path = dir.join(format!("{}.cfpart", self.id));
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

/// Every `.cfpart` file in a folder (not recursive), sorted by id.
pub fn load_dir(dir: &Path) -> Result<Vec<Part>, Error> {
    let mut out = vec![];
    for e in std::fs::read_dir(dir)? {
        let p = e?.path();
        if p.extension().is_some_and(|x| x == "cfpart") {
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

fn header(n: usize) -> Part {
    let pitch = 2.54;
    let mut items = vec![];
    for i in 0..n {
        items.push(item(i as u64 + 1, tht(&(i + 1).to_string(), mms(0.0, -(i as f64) * pitch), mm(1.7), mm(1.0), i == 0)));
    }
    let (top, bottom) = (1.33, -((n - 1) as f64) * pitch - 1.33);
    let k = n as u64 + 1;
    items.push(item(k, silk(mms(-1.33, top), mms(1.33, top))));
    items.push(item(k + 1, silk(mms(1.33, top), mms(1.33, bottom))));
    items.push(item(k + 2, silk(mms(1.33, bottom), mms(-1.33, bottom))));
    items.push(item(k + 3, silk(mms(-1.33, bottom), mms(-1.33, top))));
    items.push(item(k + 4, designator(mms(0.0, top + 0.9))));
    let pins = (0..n).map(|i| pin(&(i + 1).to_string(), &format!("{}", i + 1), mils(0.0, -100.0 * i as f64), 180.0, mil(100.0))).collect();
    let body = Shape::Rect { a: mils(0.0, 50.0), b: mils(100.0, -100.0 * (n as f64 - 1.0) - 50.0), width: LINE, filled: false };
    Part {
        id: format!("HDR-1x{n:02}-2.54"),
        mpn: String::new(),
        manufacturer: String::new(),
        description: format!("Pin header, 1x{n}, 2.54 mm"),
        prefix: "J".into(),
        params: vec![],
        symbol: Symbol { pins, shapes: vec![body] },
        footprint: Footprint { name: format!("PinHeader_1x{n:02}_P2.54mm"), description: String::new(), items, bodies: vec![] },
    }
}

/// The starter parts: resistor, capacitor and LED in 0603, pin headers 1x2 to 1x4.
pub fn builtin() -> Vec<Part> {
    let res = two_pin_symbol(vec![Shape::Rect { a: mils(-100.0, 40.0), b: mils(100.0, -40.0), width: LINE, filled: false }], ["1", "2"], ["1", "2"], 100.0);
    let cap = two_pin_symbol(
        vec![Shape::Line { a: mils(-20.0, 60.0), b: mils(-20.0, -60.0), width: LINE * 2 }, Shape::Line { a: mils(20.0, 60.0), b: mils(20.0, -60.0), width: LINE * 2 }],
        ["1", "2"],
        ["1", "2"],
        20.0,
    );
    // Anode on the left, cathode (pad 1, as on the footprint) on the right.
    let led = two_pin_symbol(
        vec![
            Shape::Polygon { points: vec![mils(-40.0, 50.0), mils(-40.0, -50.0), mils(40.0, 0.0)], width: LINE, filled: true },
            Shape::Line { a: mils(40.0, 50.0), b: mils(40.0, -50.0), width: LINE },
            Shape::Line { a: mils(20.0, 70.0), b: mils(60.0, 110.0), width: LINE },
            Shape::Line { a: mils(50.0, 60.0), b: mils(90.0, 100.0), width: LINE },
        ],
        ["A", "K"],
        ["2", "1"],
        40.0,
    );
    let label = |s: &mut Symbol, text: &str| {
        s.shapes.push(Shape::Text(Text { at: mils(0.0, 80.0), text: text.into(), size: mil(60.0), angle: 0.0, justify: Justify::BottomCentre }));
    };
    let (mut res, mut cap, mut led) = (res, cap, led);
    for s in [&mut res, &mut cap, &mut led] {
        label(s, ".Designator");
    }
    let p = |id: &str, prefix: &str, description: &str, value: &str, symbol: Symbol, footprint: Footprint| Part {
        id: id.into(),
        mpn: String::new(),
        manufacturer: String::new(),
        description: description.into(),
        prefix: prefix.into(),
        params: vec![Param { name: "Value".into(), value: value.into() }],
        symbol,
        footprint,
    };
    let mut parts = vec![
        p("RES-0603", "R", "Resistor, 0603", "10k", res, chip("R_0603_1608Metric", 1.65, (0.8, 0.95), (1.6, 0.8), false)),
        p("CAP-0603", "C", "Capacitor, 0603", "100n", cap, chip("C_0603_1608Metric", 1.65, (0.8, 0.95), (1.6, 0.8), false)),
        p("LED-0603", "D", "LED, 0603", "Red", led, chip("LED_0603_1608Metric", 1.65, (0.8, 0.95), (1.6, 0.8), true)),
    ];
    parts.extend((2..=4).map(header));
    parts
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
            // Every symbol pin has a pad of the same name.
            for pin in &p.symbol.pins {
                assert!(p.footprint.items.iter().any(|i| matches!(&i.kind, pcb::Kind::Pad(pad) if pad.name == pin.number)), "{} pin {}", p.id, pin.number);
            }
        }
        assert_eq!(lib.search("0603 led").count(), 1);
        assert_eq!(lib.get("res-0603").unwrap().prefix, "R");
    }

    #[test]
    fn newer_format_is_refused() {
        let s = Library::default().parts[0].to_text().replace(FORMAT, "cfpart 9");
        assert!(Part::parse(&s).unwrap_err().to_string().contains("cfpart 9"));
    }
}
