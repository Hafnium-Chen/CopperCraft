//! Land patterns from datasheet numbers, by the IPC-7351B equations at nominal density.
//!
//! Every dimension comes from the package drawing, in mm, as `[min, max]` (or one number when
//! the drawing gives a basic size). [`generate`] returns the footprint and the numbers it used,
//! which the part keeps (`Part::footprint_source`) so a reviewer can check the inputs against
//! the datasheet. Defaults (JEDEC outlines, typical chip resistor sizes) fill in what is left
//! out and are recorded the same way. The result is never verified: someone still checks it
//! against the datasheet.
//!
//! The pad maths (IPC-7351B section 3): `Z = Lmin + 2 Jt + rss(CL)`, `G = Smax - 2 Jh - rss(CS)`,
//! `X = Wmin + 2 Js + rss(CW)`, where `rss(c) = sqrt(c² + F² + P²)` with fabrication tolerance
//! F = 0.1 mm and placement tolerance P = 0.05 mm, and S (heel to heel) is the span less two
//! lead lengths with its tolerance taken root-sum-square. Z, G and X round to 0.01 mm.

use crate::generate::{Items, pin1_marker};
use crate::{mms, smd, tht};
use cf_model::geom::mm as nm;
use cf_model::pcb::{self, Expansion, Footprint, Layer, Pad, PadShape};
use serde_json::{Map, Value, json};

/// Fabrication and placement tolerances, mm.
pub const FAB: f64 = 0.1;
pub const PLACE: f64 = 0.05;
pub const STANDARD: &str = "IPC-7351B nominal density, fabrication tolerance 0.1 mm, placement tolerance 0.05 mm";
/// The least copper gap between neighbouring pads; wider pads are trimmed to keep it.
pub const PAD_GAP: f64 = 0.2;

/// A dimension range from a package drawing, mm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dim {
    pub min: f64,
    pub max: f64,
}

impl Dim {
    pub fn new(min: f64, max: f64) -> Dim {
        Dim { min: min.min(max), max: min.max(max) }
    }
    pub fn nom(self) -> f64 {
        (self.min + self.max) / 2.0
    }
    pub fn tol(self) -> f64 {
        self.max - self.min
    }
}

/// Solder fillet goals (toe, heel, side), mm, IPC-7351B nominal density.
#[derive(Clone, Copy, Debug)]
pub struct Fillet {
    pub toe: f64,
    pub heel: f64,
    pub side: f64,
}

/// Gull-wing leads at more than 0.625 mm pitch (SOIC, SOT-23, SOT-223, 0.8 mm QFP).
pub const GULL_WING: Fillet = Fillet { toe: 0.35, heel: 0.35, side: 0.03 };
/// Gull-wing leads at 0.625 mm pitch or less (TSSOP, MSOP, 0.5 mm QFP).
pub const GULL_WING_FINE: Fillet = Fillet { toe: 0.35, heel: 0.35, side: -0.02 };
/// Chip resistors and capacitors 1608 (0603) and larger.
pub const CHIP: Fillet = Fillet { toe: 0.35, heel: 0.0, side: 0.0 };
/// Chip parts smaller than 1608.
pub const CHIP_SMALL: Fillet = Fillet { toe: 0.2, heel: 0.0, side: 0.0 };
/// Flat no-lead packages (QFN, DFN, SON).
pub const NO_LEAD: Fillet = Fillet { toe: 0.3, heel: 0.0, side: -0.04 };

fn round(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// Land for a pair of opposite leads: `span` is toe to toe, `lead` the lead (terminal) length
/// and `width` the lead width. Returns the pad centre's distance from the middle, the pad's
/// length along the lead and its width.
pub fn lands(span: Dim, lead: Dim, width: Dim, f: Fillet) -> (f64, f64, f64) {
    let rss = |c: f64| (c * c + FAB * FAB + PLACE * PLACE).sqrt();
    let z = span.min + 2.0 * f.toe + rss(span.tol());
    let (s_min, s_max) = (span.min - 2.0 * lead.max, span.max - 2.0 * lead.min);
    let s_rms = (span.tol().powi(2) + 2.0 * lead.tol().powi(2)).sqrt();
    let s_max = s_max - ((s_max - s_min) - s_rms) / 2.0;
    let g = (s_max - 2.0 * f.heel - rss(s_rms)).max(0.0);
    let x = width.min + 2.0 * f.side + rss(width.tol());
    let (z, g, x) = (round(z), round(g), round(x));
    ((z + g) / 4.0, (z - g) / 2.0, x)
}

/// Reads the dims object and records every number used, defaults included.
struct Dims<'a> {
    kind: &'a str,
    given: &'a Value,
    used: Map<String, Value>,
}

impl<'a> Dims<'a> {
    fn parse(v: &Value) -> Option<Dim> {
        match v {
            Value::Number(n) => n.as_f64().map(|x| Dim::new(x, x)),
            Value::Array(a) if a.len() == 2 || a.len() == 3 => Some(Dim::new(a[0].as_f64()?, a[a.len() - 1].as_f64()?)),
            Value::Object(o) => match (o.get("min").and_then(Value::as_f64), o.get("max").and_then(Value::as_f64), o.get("nom").and_then(Value::as_f64), o.get("tol").and_then(Value::as_f64)) {
                (Some(a), Some(b), _, _) => Some(Dim::new(a, b)),
                (_, _, Some(n), t) => Some(Dim::new(n - t.unwrap_or(0.0), n + t.unwrap_or(0.0))),
                _ => None,
            },
            _ => None,
        }
    }
    fn dim_or(&mut self, key: &str, default: Option<Dim>) -> Result<Dim, String> {
        let d = match self.given.get(key) {
            Some(v) => Self::parse(v).filter(|d| d.min >= 0.0).ok_or_else(|| format!("`{key}` must be mm as [min, max], a number, or {{\"nom\", \"tol\"}}; got {v}"))?,
            None => default.ok_or_else(|| format!("`{}` needs `{key}` ({}) from the package drawing, in mm as [min, max]", self.kind, describe(key)))?,
        };
        self.used.insert(key.into(), if d.min == d.max { json!(d.min) } else { json!([d.min, d.max]) });
        Ok(d)
    }
    fn dim(&mut self, key: &str) -> Result<Dim, String> {
        self.dim_or(key, None)
    }
    fn num_or(&mut self, key: &str, default: Option<f64>) -> Result<f64, String> {
        Ok(self.dim_or(key, default.map(|v| Dim::new(v, v)))?.nom())
    }
    fn count(&mut self, key: &str, default: Option<usize>) -> Result<usize, String> {
        let n = match self.given.get(key) {
            Some(v) => v.as_u64().map(|n| n as usize).ok_or_else(|| format!("`{key}` must be a whole number; got {v}"))?,
            None => default.ok_or_else(|| format!("`{}` needs `{key}` ({})", self.kind, describe(key)))?,
        };
        self.used.insert(key.into(), json!(n));
        Ok(n)
    }
    fn text(&self, key: &str) -> Option<String> {
        self.given.get(key).and_then(|v| v.as_str().map(String::from).or_else(|| v.as_u64().map(|n| format!("{n:04}"))))
    }
    fn note(&mut self, key: &str, v: Value) {
        self.used.insert(key.into(), v);
    }
}

/// What a dims key means, for error messages and the wizard.
pub fn describe(key: &str) -> &'static str {
    match key {
        "pins" => "the number of pins",
        "pitch" => "lead pitch, e",
        "span" => "lead span tip to tip, E",
        "lead_len" => "lead or terminal length, L",
        "lead_w" => "lead width, b",
        "body_l" => "body length along the pin rows, D",
        "body_w" => "body width, E1",
        "body" => "body size, D = E",
        "terminal" => "terminal length on each end",
        "tab_w" => "tab lead width, b2",
        "ep" => "exposed pad [width, height]",
        "paste" => "paste coverage of the exposed pad, 0.5 to 0.8",
        "rows" => "rows of pins",
        "cols" => "pins per row",
        "drill" => "drill diameter",
        "pad" => "pad diameter",
        "ball" => "ball diameter",
        "size" => "imperial size code, such as 0603",
        _ => "see part.footprint.generate",
    }
}

/// The generator kinds, what dims each needs, and dims that run (for help text and the wizard).
pub const KINDS: &[(&str, &str, &str)] = &[
    ("chip", "size (0201..2512) or body_l, body_w, terminal", r#"{"size": "0603"}"#),
    ("soic", "pins, pitch, span, lead_len, lead_w, body_l, body_w (JEDEC MS-012 defaults)", r#"{"pins": 8}"#),
    ("tssop", "pins, pitch, span, lead_len, lead_w, body_l, body_w (JEDEC MO-153 defaults)", r#"{"pins": 14}"#),
    ("msop", "pins, pitch, span, lead_len, lead_w, body_l, body_w (JEDEC MO-187 defaults)", r#"{"pins": 8}"#),
    ("sot23", "pins (3, 5, 6), pitch, span, lead_len, lead_w, body_l, body_w", r#"{"pins": 3}"#),
    ("sot223", "pitch, span, lead_len, lead_w, tab_w, body_l, body_w", r#"{}"#),
    ("qfn", "pins, pitch, body, lead_len, lead_w, ep, paste", r#"{"pins": 16, "pitch": 0.5, "body": [2.9, 3.1], "lead_len": [0.3, 0.5], "lead_w": [0.18, 0.3], "ep": [1.7, 1.7]}"#),
    ("dfn", "pins, pitch, body_w, body_l, lead_len, lead_w, ep, paste", r#"{"pins": 8, "pitch": 0.5, "body_w": [1.9, 2.1], "body_l": [1.9, 2.1], "lead_len": [0.3, 0.5], "lead_w": [0.2, 0.3], "ep": [0.9, 1.6]}"#),
    ("qfp", "pins, pitch, span, lead_len, lead_w, body", r#"{"pins": 32, "pitch": 0.8, "span": [8.8, 9.2], "lead_len": [0.45, 0.75], "lead_w": [0.3, 0.45], "body": [6.9, 7.1]}"#),
    ("header", "pitch (2.54, 2.0, 1.27), rows, cols, drill, pad", r#"{"pitch": 2.54, "rows": 1, "cols": 4}"#),
    ("bga", "rows, cols, pitch, ball, body", r#"{"rows": 8, "cols": 8, "pitch": 0.8, "ball": [0.35, 0.45], "body": [6.9, 7.1]}"#),
];

/// The dims keys a kind reads, in the order a form shows them.
pub fn fields(kind: &str) -> &'static [&'static str] {
    match kind {
        "chip" => &["size", "body_l", "body_w", "terminal"],
        "soic" | "tssop" | "msop" | "sot23" => &["pins", "pitch", "span", "lead_len", "lead_w", "body_l", "body_w"],
        "sot223" => &["pitch", "span", "lead_len", "lead_w", "tab_w", "body_l", "body_w"],
        "qfn" => &["pins", "pitch", "body", "lead_len", "lead_w", "ep", "paste"],
        "dfn" => &["pins", "pitch", "body_w", "body_l", "lead_len", "lead_w", "ep", "paste"],
        "qfp" => &["pins", "pitch", "span", "lead_len", "lead_w", "body"],
        "header" => &["pitch", "rows", "cols", "drill", "pad"],
        "bga" => &["rows", "cols", "pitch", "ball", "body"],
        _ => &[],
    }
}

/// A footprint of `kind` from datasheet `dims` (mm), and the numbers it used.
pub fn generate(kind: &str, dims: &Value) -> Result<(Footprint, Value), String> {
    let kind = kind.to_ascii_lowercase().replace(['-', '_'], "");
    let empty = json!({});
    let given = if dims.is_null() { &empty } else { dims };
    if !given.is_object() {
        return Err("`dims` is an object of datasheet numbers in mm, such as {\"pins\": 8, \"span\": [5.8, 6.2]}".into());
    }
    let mut d = Dims { kind: &kind, given, used: Map::new() };
    let fp = match kind.as_str() {
        "chip" => chip(&mut d)?,
        "soic" | "tssop" | "msop" | "ssop" | "sop" => dual_gull(&mut d)?,
        "sot23" => sot23(&mut d)?,
        "sot223" => sot223(&mut d)?,
        "qfn" | "dfn" | "son" => no_lead(&mut d)?,
        "qfp" | "lqfp" | "tqfp" => qfp(&mut d)?,
        "header" | "pinheader" => header(&mut d)?,
        "bga" => bga(&mut d)?,
        other => return Err(format!("no footprint kind `{other}`; use one of: {}", KINDS.iter().map(|k| k.0).collect::<Vec<_>>().join(", "))),
    };
    let record = json!({"kind": kind, "dims": Value::Object(d.used), "standard": STANDARD});
    Ok((fp, record))
}

/// Typical thick-film chip resistor sizes `(L, W, terminal)` as (nominal, tolerance), from
/// common manufacturer tables. A part's own datasheet numbers should replace these.
fn chip_size(code: &str) -> Option<((f64, f64), (f64, f64), (f64, f64), &'static str)> {
    Some(match code {
        "0201" => ((0.6, 0.03), (0.3, 0.03), (0.15, 0.05), "0603Metric"),
        "0402" => ((1.0, 0.05), (0.5, 0.05), (0.25, 0.1), "1005Metric"),
        "0603" => ((1.6, 0.1), (0.8, 0.1), (0.3, 0.2), "1608Metric"),
        "0805" => ((2.0, 0.1), (1.25, 0.1), (0.4, 0.2), "2012Metric"),
        "1206" => ((3.1, 0.1), (1.6, 0.1), (0.45, 0.2), "3216Metric"),
        "1210" => ((3.1, 0.1), (2.6, 0.15), (0.5, 0.25), "3225Metric"),
        "1812" => ((4.5, 0.2), (3.2, 0.2), (0.5, 0.25), "4532Metric"),
        "2010" => ((5.0, 0.1), (2.5, 0.15), (0.6, 0.25), "5025Metric"),
        "2512" => ((6.35, 0.1), (3.2, 0.15), (0.6, 0.25), "6332Metric"),
        _ => return None,
    })
}

fn chip(d: &mut Dims) -> Result<Footprint, String> {
    let size = d.text("size");
    let defaults = match &size {
        Some(s) => Some(chip_size(s).ok_or_else(|| format!("chip `size` {s} is not one of 0201, 0402, 0603, 0805, 1206, 1210, 1812, 2010, 2512; or give body_l, body_w and terminal"))?),
        None => None,
    };
    let t = |v: (f64, f64)| Some(Dim::new(v.0 - v.1, v.0 + v.1));
    let l = d.dim_or("body_l", defaults.and_then(|x| t(x.0)))?;
    let w = d.dim_or("body_w", defaults.and_then(|x| t(x.1)))?;
    let term = d.dim_or("terminal", defaults.and_then(|x| t(x.2)))?;
    if let Some(s) = &size {
        d.note("size", json!(s));
        if d.given.get("body_l").is_none() {
            d.note("defaults", json!("typical chip resistor sizes; replace with the part's datasheet numbers"));
        }
    }
    let (c, len, x) = lands(l, term, w, if l.nom() < 1.5 { CHIP_SMALL } else { CHIP });
    let mut it = Items::default();
    it.add(smd("1", mms(-c, 0.0), mms(len, x)));
    it.add(smd("2", mms(c, 0.0), mms(len, x)));
    // Body edges as silk where they clear the pads (clipping removes the rest).
    let (bx, by) = (l.nom() / 2.0, (w.max / 2.0).max(x / 2.0) + 0.15);
    it.line((-bx, by), (bx, by));
    it.line((-bx, -by), (bx, -by));
    let name = match (&size, defaults) {
        (Some(s), Some(x)) => format!("Chip_{s}_{}", x.3),
        _ => format!("Chip_{}x{}mm", l.nom(), w.nom()),
    };
    Ok(it.finish(&name, &format!("Chip, {} x {} mm body, {STANDARD}", l.nom(), w.nom()), by + 0.9))
}

/// Pad width for a lead pitch, trimmed so neighbours keep [`PAD_GAP`].
fn fit_width(x: f64, pitch: f64) -> f64 {
    round(x.min(pitch - PAD_GAP))
}

fn dual_gull(d: &mut Dims) -> Result<Footprint, String> {
    let kind = d.kind.to_string();
    let pins = d.count("pins", None)?;
    if pins < 4 || !pins.is_multiple_of(2) {
        return Err(format!("`{kind}` takes an even pin count of 4 or more, not {pins}"));
    }
    // JEDEC outline defaults: (pitch, span, lead_len, lead_w, body_w, body_l by pins).
    let jedec = match kind.as_str() {
        "soic" => Some((1.27, (5.8, 6.2), (0.4, 1.27), (0.31, 0.51), (3.8, 4.0), match pins {
            8 => Some((4.8, 5.0)),
            14 => Some((8.55, 8.75)),
            16 => Some((9.8, 10.0)),
            _ => None,
        }, "JEDEC MS-012")),
        "tssop" => Some((0.65, (6.2, 6.6), (0.45, 0.75), (0.19, 0.3), (4.3, 4.5), match pins {
            8 => Some((2.9, 3.1)),
            14 | 16 => Some((4.9, 5.1)),
            20 => Some((6.4, 6.6)),
            24 => Some((7.7, 7.9)),
            28 => Some((9.6, 9.8)),
            _ => None,
        }, "JEDEC MO-153")),
        "msop" => Some((if pins >= 10 { 0.5 } else { 0.65 }, (4.75, 5.05), (0.4, 0.8), if pins >= 10 { (0.17, 0.27) } else { (0.22, 0.38) }, (2.9, 3.1), Some((2.9, 3.1)), "JEDEC MO-187")),
        _ => None,
    };
    let r = |p: (f64, f64)| Some(Dim::new(p.0, p.1));
    let pitch = d.num_or("pitch", jedec.map(|j| j.0))?;
    let span = d.dim_or("span", jedec.and_then(|j| r(j.1)))?;
    let lead = d.dim_or("lead_len", jedec.and_then(|j| r(j.2)))?;
    let lead_w = d.dim_or("lead_w", jedec.and_then(|j| r(j.3)))?;
    let body_w = d.dim_or("body_w", jedec.and_then(|j| r(j.4)))?;
    let body_l = d.dim_or("body_l", jedec.and_then(|j| j.5.and_then(r)).or(Some(Dim::new(pins as f64 / 2.0 * pitch, pins as f64 / 2.0 * pitch))))?;
    if let Some(j) = jedec {
        d.note("defaults", json!(format!("{} where not given", j.6)));
    }
    let (c, len, x) = lands(span, lead, lead_w, if pitch > 0.625 { GULL_WING } else { GULL_WING_FINE });
    let x = fit_width(x, pitch);
    let per = pins / 2;
    let y0 = (per as f64 - 1.0) * pitch / 2.0;
    let mut it = Items::default();
    for i in 0..per {
        it.add(smd(&(i + 1).to_string(), mms(-c, y0 - i as f64 * pitch), mms(len, x)));
    }
    for i in 0..per {
        it.add(smd(&(per + i + 1).to_string(), mms(c, -y0 + i as f64 * pitch), mms(len, x)));
    }
    let ty = body_l.max / 2.0 + 0.1;
    it.line((-body_w.nom() / 2.0, ty), (body_w.nom() / 2.0, ty));
    it.line((-body_w.nom() / 2.0, -ty), (body_w.nom() / 2.0, -ty));
    pin1_marker(&mut it, -c - len / 2.0, y0);
    let up = kind.to_uppercase();
    Ok(it.finish(&format!("{up}-{pins}_{}x{}mm_P{pitch}mm", body_w.nom(), body_l.nom()), &format!("{up}, {pins} pins, {pitch} mm pitch, {STANDARD}"), ty + 0.9))
}

fn sot23(d: &mut Dims) -> Result<Footprint, String> {
    let pins = d.count("pins", Some(3))?;
    if ![3, 5, 6].contains(&pins) {
        return Err(format!("`sot23` takes 3, 5 or 6 pins, not {pins}"));
    }
    // JEDEC TO-236 (3 pins) and MO-178 (5 and 6 pins).
    let three = pins == 3;
    let pitch = d.num_or("pitch", Some(0.95))?;
    let span = d.dim_or("span", Some(if three { Dim::new(2.1, 2.64) } else { Dim::new(2.6, 3.0) }))?;
    let lead = d.dim_or("lead_len", Some(if three { Dim::new(0.4, 0.6) } else { Dim::new(0.3, 0.6) }))?;
    let lead_w = d.dim_or("lead_w", Some(Dim::new(0.3, 0.5)))?;
    let body_w = d.dim_or("body_w", Some(if three { Dim::new(1.2, 1.4) } else { Dim::new(1.5, 1.75) }))?;
    let body_l = d.dim_or("body_l", Some(Dim::new(2.8, 3.04)))?;
    d.note("defaults", json!(if three { "JEDEC TO-236 where not given" } else { "JEDEC MO-178 where not given" }));
    let (c, len, x) = lands(span, lead, lead_w, GULL_WING);
    let x = fit_width(x, pitch);
    let p = pitch;
    let pads: Vec<(&str, f64, f64)> = match pins {
        3 => vec![("1", -c, p), ("2", -c, -p), ("3", c, 0.0)],
        5 => vec![("1", -c, p), ("2", -c, 0.0), ("3", -c, -p), ("4", c, -p), ("5", c, p)],
        _ => vec![("1", -c, p), ("2", -c, 0.0), ("3", -c, -p), ("4", c, -p), ("5", c, 0.0), ("6", c, p)],
    };
    let mut it = Items::default();
    for (n, px, py) in pads {
        it.add(smd(n, mms(px, py), mms(len, x)));
    }
    let ty = body_l.max / 2.0 + 0.1;
    let bx = body_w.nom() / 2.0;
    it.line((-bx, ty), (bx, ty));
    it.line((-bx, -ty), (bx, -ty));
    pin1_marker(&mut it, -c - len / 2.0, p);
    Ok(it.finish(&format!("SOT-23-{pins}_P{pitch}mm"), &format!("SOT-23, {pins} pins, {STANDARD}"), ty + 0.9))
}

fn sot223(d: &mut Dims) -> Result<Footprint, String> {
    // JEDEC TO-261 AA.
    let pitch = d.num_or("pitch", Some(2.3))?;
    let span = d.dim_or("span", Some(Dim::new(6.7, 7.3)))?;
    let lead = d.dim_or("lead_len", Some(Dim::new(0.75, 1.1)))?;
    let lead_w = d.dim_or("lead_w", Some(Dim::new(0.6, 0.84)))?;
    let tab_w = d.dim_or("tab_w", Some(Dim::new(2.9, 3.18)))?;
    let body_w = d.dim_or("body_w", Some(Dim::new(3.3, 3.7)))?;
    let body_l = d.dim_or("body_l", Some(Dim::new(6.3, 6.7)))?;
    d.note("defaults", json!("JEDEC TO-261 where not given"));
    let (c, len, x) = lands(span, lead, lead_w, GULL_WING);
    let x = fit_width(x, pitch);
    let (_, _, tx) = lands(span, lead, tab_w, GULL_WING);
    let mut it = Items::default();
    for (i, y) in [pitch, 0.0, -pitch].into_iter().enumerate() {
        it.add(smd(&(i + 1).to_string(), mms(-c, y), mms(len, x)));
    }
    it.add(smd("4", mms(c, 0.0), mms(len, tx)));
    let ty = body_l.max / 2.0 + 0.1;
    let bx = body_w.nom() / 2.0;
    it.line((-bx, ty), (bx, ty));
    it.line((-bx, -ty), (bx, -ty));
    pin1_marker(&mut it, -c - len / 2.0, pitch);
    Ok(it.finish("SOT-223-3_TabPin4", &format!("SOT-223, 3 leads and tab (pad 4), {STANDARD}"), ty + 0.9))
}

/// Pads on four sides, pin 1 at the top of the left side, counter-clockwise.
fn quad_pads(it: &mut Items, n: usize, pitch: f64, c: f64, len: f64, x: f64) {
    let y0 = (n as f64 - 1.0) * pitch / 2.0;
    for i in 0..n {
        let s = i as f64 * pitch;
        it.add(smd(&(i + 1).to_string(), mms(-c, y0 - s), mms(len, x)));
    }
    for i in 0..n {
        it.add(smd(&(n + i + 1).to_string(), mms(-y0 + i as f64 * pitch, -c), mms(x, len)));
    }
    for i in 0..n {
        it.add(smd(&(2 * n + i + 1).to_string(), mms(c, -y0 + i as f64 * pitch), mms(len, x)));
    }
    for i in 0..n {
        it.add(smd(&(3 * n + i + 1).to_string(), mms(y0 - i as f64 * pitch, c), mms(x, len)));
    }
}

/// Body corners as silk, stopping short of the pads.
fn corners(it: &mut Items, half_w: f64, half_h: f64) {
    for (sx, sy) in [(-1.0, 1.0), (1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)] {
        let (x, y) = (sx * half_w, sy * half_h);
        it.line((x, y), (x - sx * 0.6, y));
        it.line((x, y), (x, y - sy * 0.6));
    }
}

/// An exposed pad with no paste of its own and `coverage` of its area opened as a grid of
/// paste windows, so the part does not float on a thick layer of solder.
fn exposed_pad(it: &mut Items, ep: (f64, f64), coverage: f64) {
    it.add(pcb::Kind::Pad(Pad {
        name: "EP".into(),
        at: mms(0.0, 0.0),
        angle: 0.0,
        layer: Layer::Copper(0),
        shape: PadShape::Rect,
        size: mms(ep.0, ep.1),
        bottom: None,
        expansion: Expansion { mask: None, paste: Some(-nm(ep.0.max(ep.1))) },
        hole: None,
        net: None,
    }));
    let (nx, ny) = ((ep.0 / 1.6).ceil().max(1.0), (ep.1 / 1.6).ceil().max(1.0));
    let k = coverage.sqrt();
    let (cw, ch) = (ep.0 / nx, ep.1 / ny);
    let (ww, wh) = (cw * k, ch * k);
    for i in 0..nx as usize {
        for j in 0..ny as usize {
            let cx = -ep.0 / 2.0 + cw * (i as f64 + 0.5);
            let cy = -ep.1 / 2.0 + ch * (j as f64 + 0.5);
            it.add(pcb::Kind::Fill { layer: Layer::TopPaste, a: mms(round(cx - ww / 2.0), round(cy - wh / 2.0)), b: mms(round(cx + ww / 2.0), round(cy + wh / 2.0)), angle: 0.0 });
        }
    }
}

fn no_lead(d: &mut Dims) -> Result<Footprint, String> {
    let dual = d.kind != "qfn";
    let pins = d.count("pins", None)?;
    if dual && (pins < 2 || !pins.is_multiple_of(2)) || !dual && (pins < 8 || !pins.is_multiple_of(4)) {
        return Err(format!("`{}` takes {} pins, not {pins}", d.kind, if dual { "an even number of" } else { "a multiple of 4 (8 or more)" }));
    }
    let pitch = d.num_or("pitch", None)?;
    let (body_w, body_l) = if dual { (d.dim("body_w")?, d.dim("body_l")?) } else {
        let b = d.dim("body")?;
        (b, b)
    };
    let lead = d.dim("lead_len")?;
    let lead_w = d.dim("lead_w")?;
    let ep = match d.given.get("ep") {
        None | Some(Value::Null) => None,
        Some(v) => {
            let a: Vec<f64> = v.as_array().map(|a| a.iter().filter_map(Value::as_f64).collect()).unwrap_or_default();
            if a.len() != 2 || a.iter().any(|x| *x <= 0.0) {
                return Err("`ep` is the exposed pad's nominal [width, height] in mm, such as [1.7, 1.7]".into());
            }
            d.note("ep", json!(a));
            Some((a[0], a[1]))
        }
    };
    let coverage = d.num_or("paste", Some(0.6))?;
    if !(0.3..=1.0).contains(&coverage) {
        return Err(format!("`paste` is the share of the exposed pad that gets paste, 0.3 to 1.0 (0.5 to 0.8 is usual), not {coverage}"));
    }
    let (mut c, mut len, x) = lands(body_w, lead, lead_w, NO_LEAD);
    let x = fit_width(x, pitch);
    // Keep the inner pad ends clear of the exposed pad.
    if let Some(e) = ep {
        let outer = c + len / 2.0;
        let inner = (c - len / 2.0).max(e.0 / 2.0 + PAD_GAP);
        if outer - inner < 0.2 {
            return Err(format!("the exposed pad ({} mm wide) leaves no room for the leads; check `ep` and `body`", e.0));
        }
        (c, len) = ((outer + inner) / 2.0, outer - inner);
    }
    let mut it = Items::default();
    if dual {
        let per = pins / 2;
        let y0 = (per as f64 - 1.0) * pitch / 2.0;
        for i in 0..per {
            it.add(smd(&(i + 1).to_string(), mms(-c, y0 - i as f64 * pitch), mms(len, x)));
        }
        for i in 0..per {
            it.add(smd(&(per + i + 1).to_string(), mms(c, -y0 + i as f64 * pitch), mms(len, x)));
        }
        let ty = (body_l.max / 2.0 + 0.1).max(y0 + x / 2.0 + 0.3);
        it.line((-body_w.nom() / 2.0, ty), (body_w.nom() / 2.0, ty));
        it.line((-body_w.nom() / 2.0, -ty), (body_w.nom() / 2.0, -ty));
        pin1_marker(&mut it, -c - len / 2.0, y0);
    } else {
        quad_pads(&mut it, pins / 4, pitch, c, len, x);
        let h = body_w.max / 2.0 + 0.1;
        corners(&mut it, h, h);
        pin1_marker(&mut it, -c - len / 2.0, (pins / 4 - 1) as f64 * pitch / 2.0);
    }
    if let Some(e) = ep {
        exposed_pad(&mut it, e, coverage);
    }
    let up = d.kind.to_uppercase();
    let ep_name = ep.map(|e| format!("-1EP_EP{}x{}mm", e.0, e.1)).unwrap_or_default();
    let name = format!("{up}-{pins}{ep_name}_{}x{}mm_P{pitch}mm", body_w.nom(), body_l.nom());
    Ok(it.finish(&name, &format!("{up}, {pins} pins, {pitch} mm pitch, {STANDARD}"), body_l.max / 2.0 + 1.0))
}

fn qfp(d: &mut Dims) -> Result<Footprint, String> {
    let pins = d.count("pins", None)?;
    if pins < 16 || !pins.is_multiple_of(4) {
        return Err(format!("`qfp` takes a multiple of 4 pins, 16 or more, not {pins}"));
    }
    let pitch = d.num_or("pitch", None)?;
    let span = d.dim("span")?;
    let lead = d.dim("lead_len")?;
    let lead_w = d.dim("lead_w")?;
    let body = d.dim("body")?;
    let (c, len, x) = lands(span, lead, lead_w, if pitch > 0.625 { GULL_WING } else { GULL_WING_FINE });
    let x = fit_width(x, pitch);
    let n = pins / 4;
    let mut it = Items::default();
    quad_pads(&mut it, n, pitch, c, len, x);
    let h = body.max / 2.0 + 0.1;
    corners(&mut it, h, h);
    pin1_marker(&mut it, -c - len / 2.0, (n - 1) as f64 * pitch / 2.0);
    Ok(it.finish(&format!("QFP-{pins}_{0}x{0}mm_P{pitch}mm", body.nom()), &format!("QFP, {pins} pins, {pitch} mm pitch, {STANDARD}"), c + len / 2.0 + 0.9))
}

fn header(d: &mut Dims) -> Result<Footprint, String> {
    let pitch = d.num_or("pitch", Some(2.54))?;
    let (drill, pad) = match pitch {
        p if (p - 2.54).abs() < 0.01 => (1.0, 1.7),
        p if (p - 2.0).abs() < 0.01 => (0.8, 1.35),
        p if (p - 1.27).abs() < 0.01 => (0.65, 1.0),
        p => return Err(format!("`header` pitch is 2.54, 2.0 or 1.27 mm, not {p}")),
    };
    let rows = d.count("rows", Some(1))?;
    let cols = d.count("cols", None)?;
    if !(1..=2).contains(&rows) || cols == 0 || cols > 50 {
        return Err("`header` takes rows 1 or 2 and cols 1 to 50".into());
    }
    let drill = d.num_or("drill", Some(drill))?;
    let pad = d.num_or("pad", Some(pad))?;
    if pad < drill + 0.3 {
        return Err(format!("a {pad} mm pad round a {drill} mm drill leaves too thin a ring; make `pad` at least {} mm", drill + 0.3));
    }
    if pad > pitch - PAD_GAP {
        return Err(format!("{pad} mm pads at {pitch} mm pitch are too close; make `pad` at most {} mm", round(pitch - PAD_GAP)));
    }
    let mut it = Items::default();
    for r in 0..cols {
        for c in 0..rows {
            let n = r * rows + c + 1;
            it.add(tht(&n.to_string(), mms(c as f64 * pitch, -(r as f64) * pitch), nm(pad), nm(drill), n == 1));
        }
    }
    let e = pitch / 2.0 + 0.06;
    let (x0, x1, top, bottom) = (-e, (rows as f64 - 1.0) * pitch + e, e, -((cols - 1) as f64) * pitch - e);
    it.rect(x0, top, x1, bottom);
    Ok(it.finish(&format!("PinHeader_{rows}x{cols:02}_P{pitch}mm"), &format!("Pin header, {rows} x {cols}, {pitch} mm pitch"), top + 0.9))
}

/// BGA row letters, skipping I, O, Q, S, X and Z as JEDEC does.
pub fn bga_row(i: usize) -> String {
    const L: &[u8] = b"ABCDEFGHJKLMNPRTUVWY";
    if i < L.len() { (L[i] as char).to_string() } else { format!("{}{}", L[i / L.len() - 1] as char, L[i % L.len()] as char) }
}

fn bga(d: &mut Dims) -> Result<Footprint, String> {
    let rows = d.count("rows", None)?;
    let cols = d.count("cols", None)?;
    let pitch = d.num_or("pitch", None)?;
    let ball = d.dim("ball")?;
    let body = d.dim("body")?;
    // Non-solder-mask-defined lands 20 % smaller than the nominal ball (IPC-7351B).
    let land = round(ball.nom() * 0.8);
    if land > pitch - PAD_GAP {
        return Err(format!("{land} mm lands at {pitch} mm pitch are too close; check `ball` and `pitch`"));
    }
    d.note("land", json!(land));
    let mut it = Items::default();
    for r in 0..rows {
        for c in 0..cols {
            let at = ((c as f64 - (cols as f64 - 1.0) / 2.0) * pitch, ((rows as f64 - 1.0) / 2.0 - r as f64) * pitch);
            it.add(pcb::Kind::Pad(Pad { shape: PadShape::Round, ..pad_of(smd(&format!("{}{}", bga_row(r), c + 1), mms(at.0, at.1), mms(land, land))) }));
        }
    }
    let h = body.max / 2.0 + 0.1;
    it.rect(-h, h, h, -h);
    // A1 corner mark.
    it.line((-h - 0.4, h), (-h - 0.4, h - 1.0));
    Ok(it.finish(&format!("BGA-{}_{rows}x{cols}_{1}x{1}mm_P{pitch}mm", rows * cols, body.nom()), &format!("BGA, {rows} x {cols} balls, {pitch} mm pitch, {STANDARD}"), h + 0.9))
}

fn pad_of(k: pcb::Kind) -> Pad {
    match k {
        pcb::Kind::Pad(p) => p,
        _ => unreachable!("smd makes a pad"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One dims example per kind, as the wizard and the command help show them.
    pub(crate) fn examples() -> Vec<(String, Footprint)> {
        let mut v = vec![];
        for (kind, _, ex) in KINDS {
            let dims: Value = serde_json::from_str(ex).unwrap();
            v.push((kind.to_string(), generate(kind, &dims).unwrap_or_else(|e| panic!("{kind}: {e}")).0));
        }
        for size in ["0201", "0402", "0805", "1206", "1210", "1812", "2010", "2512"] {
            v.push((format!("chip {size}"), generate("chip", &json!({"size": size})).unwrap().0));
        }
        for (kind, dims) in [("soic", json!({"pins": 16})), ("tssop", json!({"pins": 20})), ("msop", json!({"pins": 10})), ("sot23", json!({"pins": 5})), ("sot23", json!({"pins": 6})), ("header", json!({"pitch": 2.0, "rows": 2, "cols": 5})), ("header", json!({"pitch": 1.27, "rows": 2, "cols": 6}))] {
            v.push((format!("{kind} {dims}"), generate(kind, &dims).unwrap().0));
        }
        v
    }

    #[test]
    fn soic8_matches_the_ipc_sums() {
        // JEDEC MS-012: Z = 5.8 + 0.7 + rss(0.4) = 6.92, G = 2.98, X = 0.6.
        let (c, len, x) = lands(Dim::new(5.8, 6.2), Dim::new(0.4, 1.27), Dim::new(0.31, 0.51), GULL_WING);
        assert!((c - 2.475).abs() < 1e-9 && (len - 1.97).abs() < 1e-9 && (x - 0.6).abs() < 1e-9, "{c} {len} {x}");
    }

    #[test]
    fn dims_used_are_recorded_and_errors_say_what_to_give() {
        let (_, rec) = generate("soic", &json!({"pins": 8, "span": [5.8, 6.2]})).unwrap();
        assert_eq!(rec["dims"]["span"], json!([5.8, 6.2]));
        assert_eq!(rec["dims"]["lead_w"], json!([0.31, 0.51]));
        assert!(rec["dims"]["defaults"].as_str().unwrap().contains("MS-012"));
        let e = generate("qfp", &json!({"pins": 32})).unwrap_err();
        assert!(e.contains("pitch"), "{e}");
        assert!(generate("dip", &json!({})).unwrap_err().contains("soic"));
    }

    #[test]
    fn exposed_pads_get_windowed_paste() {
        let (fp, _) = generate("qfn", &json!({"pins": 32, "pitch": 0.5, "body": [4.9, 5.1], "lead_len": [0.3, 0.5], "lead_w": [0.18, 0.3], "ep": [3.4, 3.4], "paste": 0.6})).unwrap();
        let windows: Vec<f64> = fp.items.iter().filter_map(|i| match &i.kind {
            pcb::Kind::Fill { layer: Layer::TopPaste, a, b, .. } => Some(((b.x - a.x) as f64 * (b.y - a.y) as f64) / 1e12),
            _ => None,
        }).collect();
        assert_eq!(windows.len(), 9);
        let share = windows.iter().sum::<f64>() / (3.4 * 3.4);
        assert!((share - 0.6).abs() < 0.03, "paste covers {share}");
        let ep = fp.items.iter().find_map(|i| match &i.kind { pcb::Kind::Pad(p) if p.name == "EP" => Some(p), _ => None }).unwrap();
        assert!(ep.expansion.paste.unwrap() <= -ep.size.x, "the exposed pad itself gets no paste");
    }

    #[test]
    fn generated_footprints_have_courtyards_and_pass_drc_alone() {
        use cf_model::geom::{BoardPlacement, pt};
        let mut failures = vec![];
        for (what, fp) in examples() {
            if !fp.items.iter().any(|i| matches!(&i.kind, pcb::Kind::Track { layer, .. } if *layer == Layer::COURTYARD)) {
                failures.push(format!("{what}: no courtyard"));
            }
            let mut b = pcb::Board::default();
            let (lo, hi) = (pt(nm(0.0), nm(0.0)), pt(nm(100.0), nm(100.0)));
            let c = [lo, pt(hi.x, lo.y), hi, pt(lo.x, hi.y)];
            b.outline = (0..4).map(|i| pcb::Edge::Line { a: c[i], b: c[(i + 1) % 4] }).collect();
            b.components.push(pcb::Component { id: cf_model::Id(1), origin: None, designator: "U1".into(), placement: BoardPlacement { at: pt(nm(50.0), nm(50.0)), rotation: 0.0, mirror: false }, footprint: fp, params: vec![], unique_id: String::new(), locked: false });
            for v in cf_drc::check(&b) {
                failures.push(format!("{what}: {}", v.message));
            }
        }
        assert!(failures.is_empty(), "{} problems:\n{}", failures.len(), failures.iter().take(30).cloned().collect::<Vec<_>>().join("\n"));
    }
}

#[cfg(test)]
mod against_kicad {
    use super::*;

    fn pads(kind: &str, dims: Value) -> Vec<(String, f64, f64, f64, f64)> {
        let (fp, _) = generate(kind, &dims).unwrap();
        fp.items.iter().filter_map(|i| match &i.kind {
            pcb::Kind::Pad(p) => Some((p.name.clone(), p.at.x as f64 / 1e6, p.at.y as f64 / 1e6, p.size.x as f64 / 1e6, p.size.y as f64 / 1e6)),
            _ => None,
        }).collect()
    }

    /// KiCad 10's own footprints (IPC-7351B nominal by its generator), pad centre x and size,
    /// against ours from the JEDEC defaults. Differences of up to 0.1 mm come from KiCad's
    /// generator using slightly different lead ranges.
    #[test]
    fn close_to_kicads_footprints() {
        let cases = [
            ("soic", json!({"pins": 8}), "1", 2.475, 1.95, 0.6),
            ("tssop", json!({"pins": 14}), "1", 2.8625, 1.475, 0.4),
            ("msop", json!({"pins": 8}), "1", 2.1125, 1.625, 0.4),
            ("chip", json!({"size": "0603"}), "1", 0.825, 0.8, 0.95),
            ("chip", json!({"size": "0805"}), "1", 0.9125, 1.025, 1.4),
            ("chip", json!({"size": "2512"}), "1", 2.9625, 1.225, 3.35),
        ];
        let mut out = vec![];
        for (kind, dims, pin, cx, len, w) in cases {
            let p = pads(kind, dims.clone()).into_iter().find(|p| p.0 == pin).unwrap();
            let d = ((p.1.abs() - cx).abs(), (p.3 - len).abs(), (p.4 - w).abs());
            println!("{kind} {dims}: ours x {:.4} {:.3}x{:.3}, KiCad x {cx} {len}x{w}, diff {:.3} {:.3} {:.3}", p.1.abs(), p.3, p.4, d.0, d.1, d.2);
            if d.0 > 0.1 || d.1 > 0.15 || d.2 > 0.1 {
                out.push(format!("{kind} {dims}"));
            }
        }
        assert!(out.is_empty(), "far from KiCad: {out:?}");
    }
}
