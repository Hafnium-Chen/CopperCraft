//! What the Footprint Wizard asks for each package, as data, and the numbers typed so far: the
//! package cards, the rows of a package with their datasheet letters, checking each box in plain
//! words, and the `dims` the generators take.

use crate::shell::part_wizard::{ep_axis_text, exposed_pad};
use coppercraft_model::pcb;
use coppercraft_parts::ipc::{self, Density};
use coppercraft_parts::pkgname::Guess;
use serde_json::{Map, Value, json};

/// A picture card: its name and line, the generator kinds behind it, and other words that find it.
pub struct Card {
    pub name: &'static str,
    pub sub: &'static str,
    pub kinds: &'static [&'static str],
    words: &'static str,
}

const fn card(name: &'static str, sub: &'static str, kinds: &'static [&'static str], words: &'static str) -> Card {
    Card { name, sub, kinds, words }
}

/// The cards, grouped by where the pins are. The first two groups share a row.
pub const GROUPS: &[(&str, &[Card])] = &[
    ("Two pins", &[
        card("Chip", "Resistors, capacitors, 0603", &["chip"], "resistor capacitor inductor ferrite led smd 0201 0402 0603 0805 1206 1210 1812 2010 2512"),
        card("SOD", "Flat-lead diodes", &["sodfl"], "sod-123f sod-323f sod-523 sod-923 diode flat lead esd tvs"),
    ]),
    ("Connectors and crystals", &[
        card("Pin header", "2.54, 2.0, 1.27 mm", &["header"], "header connector through hole strip jumper"),
        card("USB-C", "16 pin receptacle", &["usbc"], "usb type-c usbc connector receptacle socket"),
        card("Crystal", "Ceramic, 2 or 4 pads", &["osccc"], "crystal oscillator resonator xtal quartz 3225 2016 2520 3215 5032"),
    ]),
    ("Pins on two sides", &[
        card("SOT-23", "3, 5 or 6 pins", &["sot23"], "sot23 to-236 mo-178 transistor mosfet"),
        card("SOT-223", "Regulators with a tab", &["sot223"], "sot223 to-261 regulator tab"),
        card("SOIC", "1.27 mm spacing", &["soic"], "so8 so-8 sop ms-012"),
        card("TSSOP, MSOP", "Finer than SOIC", &["tssop", "msop"], "tssop msop ssop vssop htssop mo-153 mo-187"),
        card("DFN", "No leads, two sides", &["dfn"], "dfn son wson vson uson udfn no lead"),
    ]),
    ("Pins on four sides or underneath", &[
        card("QFN", "No leads, exposed pad", &["qfn"], "qfn vqfn wqfn uqfn mlf no lead exposed pad"),
        card("QFP", "Leads on four sides", &["qfp"], "qfp lqfp tqfp leads"),
        card("BGA", "Solder balls", &["bga"], "bga fbga tfbga ufbga wlcsp csp balls"),
    ]),
];

pub fn cards() -> impl Iterator<Item = &'static Card> {
    GROUPS.iter().flat_map(|g| g.1)
}

/// The card a generator kind is on.
pub fn card_of(kind: &str) -> Option<&'static Card> {
    cards().find(|c| c.kinds.contains(&kind))
}

/// A datasheet's package name ("VQFN-16", "QFN16") read as a kind, pins and body.
pub fn read_name(text: &str) -> Option<Guess> {
    let guess = coppercraft_parts::pkgname::guess;
    guess(text).or_else(|| {
        let at = text.find(|c: char| c.is_ascii_digit()).filter(|&i| i > 0)?;
        guess(&format!("{}-{}", text[..at].trim_end(), &text[at..]))
    })
}

/// Whether the search text finds this card, by a package name or by any word on it.
pub fn matches(card: &Card, text: &str) -> bool {
    let text = text.trim().to_lowercase();
    match read_name(&text) {
        Some(g) => card.kinds.contains(&g.kind),
        None => text.split_whitespace().all(|w| [card.name, card.sub, card.words].iter().any(|t| t.to_lowercase().contains(w))),
    }
}

/// What a row's boxes hold.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ask {
    /// A min and a max, mm.
    Range,
    /// One number, mm.
    One,
    /// A whole number.
    Count,
    /// A share, shown in percent.
    Percent,
    Text,
}

/// One number of a package: the generator's key, the letter datasheets print for it, its name.
pub struct Row {
    key: &'static str,
    pub letter: &'static str,
    name: &'static str,
    pub ask: Ask,
    /// Other ways a land drawing gives the same distance: a drawing has one of them.
    pub ways: &'static [(&'static str, &'static str)],
    /// In the folded section under the numbers.
    pub folded: bool,
}

const fn row(key: &'static str, letter: &'static str, name: &'static str, ask: Ask) -> Row {
    Row { key, letter, name, ask, ways: &[], folded: false }
}
const fn folded(key: &'static str, name: &'static str, ask: Ask) -> Row {
    Row { key, letter: "", name, ask, ways: &[], folded: true }
}
const fn ways(letter: &'static str, ways: &'static [(&'static str, &'static str)]) -> Row {
    Row { key: ways[0].0, letter, name: ways[0].1, ask: Ask::One, ways, folded: false }
}

use Ask::{Count, One, Percent, Range, Text};
const PINS: Row = row("pins", "N", "Pins", Count);
const PITCH: Row = row("pitch", "e", "Pin spacing", One);
const LEAD_L: Row = row("lead_len", "L", "Pin length", Range);
const LEAD_W: Row = row("lead_w", "b", "Pin width", Range);
const SPAN: Row = row("span", "E", "Tip to tip", Range);
const BODY_L: Row = row("body_l", "D", "Body length", Range);
const BODY_W: Row = row("body_w", "E1", "Body width", Range);
const PASTE: Row = folded("paste", "Solder paste", Percent);
const EP_NAME: Row = folded("ep_name", "Exposed pad name", Text);
const NAME: Row = folded("name", "Footprint name", Text);
const PAD_W: Row = row("pad_w", "A", "Pad width", One);
const PAD_H: Row = row("pad_h", "B", "Pad height", One);
const ACROSS: Row = ways("C", &[("gap_x", "Gap across"), ("pitch_x", "Centres across"), ("outer_x", "Edges across")]);
const UP: Row = ways("D", &[("gap_y", "Gap between rows"), ("pitch_y", "Row centres"), ("outer_y", "Row edges")]);
const LAND_L: Row = row("body_l", "L", "Body length", One);
const LAND_W: Row = row("body_w", "W", "Body width", One);

pub fn rows(kind: &str) -> &'static [Row] {
    match kind {
        "chip" => const { &[
            row("size", "Code", "Size code", Text), row("body_l", "L", "Length", Range), row("body_w", "W", "Width", Range), row("terminal", "T", "End cap length", Range),
        ] },
        "soic" | "tssop" | "msop" | "sot23" => const { &[PINS, PITCH, SPAN, LEAD_L, LEAD_W, BODY_L, BODY_W] },
        "sot223" => const { &[PITCH, SPAN, LEAD_L, LEAD_W, row("tab_w", "b2", "Tab width", Range), BODY_L, BODY_W] },
        "qfn" => const { &[
            PINS, PITCH, row("body", "D E", "Body size", Range), LEAD_W, LEAD_L, row("ep_w", "D2", "Exposed width", One), row("ep_h", "E2", "Exposed height", One), PASTE, EP_NAME,
        ] },
        "dfn" => const { &[
            PINS, PITCH, row("body_w", "E", "Body width", Range), BODY_L, LEAD_W, LEAD_L, row("ep_w", "E2", "Exposed width", One), row("ep_h", "D2", "Exposed height", One), PASTE, EP_NAME,
        ] },
        "qfp" => const { &[PINS, PITCH, row("span", "D E", "Tip to tip", Range), row("body", "D1", "Body size", Range), LEAD_W, LEAD_L] },
        "header" => const { &[
            row("cols", "C", "Pins per row", Count), row("rows", "R", "Rows", Count), PITCH, row("drill", "d", "Hole", One), row("pad", "P", "Pad", One),
        ] },
        "bga" => const { &[
            row("rows", "R", "Rows", Count), row("cols", "C", "Columns", Count), row("pitch", "e", "Ball spacing", One), row("ball", "b", "Ball width", Range), row("body", "D E", "Body size", Range),
        ] },
        "osccc" => const { &[row("pins", "N", "Pads", Count), PAD_W, PAD_H, ACROSS, UP, LAND_L, LAND_W, NAME] },
        "sodfl" => const { &[PAD_W, PAD_H, Row { ways: &[("outer_x", "Edges across"), ("pitch_x", "Centres across"), ("gap_x", "Gap across")], key: "outer_x", name: "Edges across", ..ACROSS }, LAND_L, LAND_W, NAME] },
        "usbc" => const { &[
            row("pitch", "A", "Contact spacing", One),
            row("pad_w", "B", "Signal pad width", One),
            row("power_w", "C", "Power pad width", One),
            row("pad_len", "D", "Pad length", One),
            row("gnd_span", "E", "GND pads apart", One),
            row("vbus_span", "F", "VBUS pads apart", One),
            row("peg_span", "G", "Pegs apart", One),
            row("peg_drill", "H", "Peg hole", One),
            row("peg_y", "I", "Pads to pegs", One),
            row("slot_span", "J", "Slots apart", One),
            row("rear_pad_w", "K", "Rear pad width", One),
            row("rear_pad_l", "L", "Rear pad length", One),
            row("rear_drill_w", "M", "Rear slot width", One),
            row("rear_drill_l", "N", "Rear slot length", One),
            row("rear_slot_y", "O", "Pads to rear slot", One),
            row("front_pad_w", "P", "Front pad width", One),
            row("front_pad_l", "Q", "Front pad length", One),
            row("front_drill_w", "R", "Front slot width", One),
            row("front_drill_l", "S", "Front slot length", One),
            row("front_slot_y", "T", "Pads to front slot", One),
            row("edge_y", "U", "Pads to board edge", One),
            row("body_w", "V", "Shell width", One),
            row("body_l", "W", "Shell length", One),
            row("body_front_y", "X", "Pads to shell front", One),
            NAME,
        ] },
        _ => &[],
    }
}

/// A row with what is typed in it.
pub struct Cell {
    pub row: &'static Row,
    /// The row's key, or the chosen one of its [`Row::ways`].
    pub key: &'static str,
    /// The only box of a row that has one.
    pub min: String,
    pub max: String,
    /// The user typed here; other boxes follow the generator's defaults as the pins change.
    pub touched: bool,
}

impl Cell {
    pub fn name(&self) -> &'static str {
        self.row.ways.iter().find(|w| w.0 == self.key).map_or(self.row.name, |w| w.1)
    }

    fn numbers(&self) -> Option<(f64, f64)> {
        let min = number(&self.min)?;
        Some((min, if self.row.ask == Range { number(&self.max)? } else { min }))
    }

    /// Fill the boxes from a generator's value.
    fn show(&mut self, v: &Value) {
        let decimals = |v: &Value, two: bool| match v.as_f64() {
            Some(x) if two && (x * 10.0 - (x * 10.0).round()).abs() < 1e-9 => format!("{x:.2}"),
            Some(x) => ((x * 1e6).round() / 1e6).to_string(),
            None => v.as_str().unwrap_or_default().to_string(),
        };
        match (self.row.ask, v) {
            (Range, v) => {
                let (lo, hi) = (v.get(0).unwrap_or(v), v.get(1).unwrap_or(v));
                let two = hi.as_f64().is_some_and(|x| x < 1.0);
                (self.min, self.max) = (decimals(lo, two), decimals(hi, two));
            }
            (Percent, v) => self.min = v.as_f64().map(|x| (x * 100.0).round().to_string()).unwrap_or_default(),
            (_, v) => self.min = decimals(v, false),
        }
    }

    /// What is wrong with the boxes on their own, in plain words.
    fn wrong(&self) -> Option<String> {
        let name = self.name().to_lowercase();
        let (min, max) = (self.min.trim(), self.max.trim());
        let not_number = |t: &str, eg: &str| format!("\"{t}\" is not a number. Type {eg}.");
        match self.row.ask {
            Text => None,
            Count if min.is_empty() => Some(format!("Type how many {name} the part has.")),
            Count => min.parse::<u32>().is_err().then(|| format!("\"{min}\" is not a whole number.")),
            Percent if min.is_empty() => Some("Type how much of the pad gets paste, such as 60.".into()),
            Percent => match number(min) {
                None => Some(not_number(min, "a percentage, such as 60")),
                Some(x) if !(30.0..=100.0).contains(&x) => Some("Paste covers 30 to 100 percent of the pad.".into()),
                _ => None,
            },
            One if matches!(self.key, "ep_w" | "ep_h") => {
                let bad = !min.is_empty() && exposed_pad(min, min).is_some_and(|v| v[0].is_null()) && number(min).is_none_or(|x| x <= 0.0);
                bad.then(|| not_number(min, "it in mm, or leave both exposed pad boxes empty"))
            }
            One | Range => {
                let range = self.row.ask == Range;
                if min.is_empty() && (!range || max.is_empty()) {
                    return Some(format!("Type the {name} from your datasheet."));
                }
                if range && (min.is_empty() || max.is_empty()) {
                    return Some("Fill in both boxes. If the datasheet gives one number, type it twice.".into());
                }
                if let Some(t) = [min, max].into_iter().take(1 + range as usize).find(|t| number(t).is_none()) {
                    return Some(not_number(t, "it in mm, such as 0.25"));
                }
                let (lo, hi) = self.numbers()?;
                // Distances on a connector's drawing may be 0; sizes may not.
                if lo < 0.0 || (lo == 0.0 && !self.key.ends_with("_y")) {
                    return Some(format!("The {name} must be more than 0."));
                }
                if hi > 200.0 {
                    return Some("That is over 200 mm. Check the number is in mm.".into());
                }
                (lo > hi).then(|| "Min is larger than max. Swap them.".into())
            }
        }
    }
}

/// A typed number: "0.25", "0,25" or "0.25 mm".
fn number(text: &str) -> Option<f64> {
    let t = text.trim().trim_end_matches("mm").trim();
    let t = if t.contains('.') { t.to_string() } else { t.replacen(',', ".", 1) };
    t.parse::<f64>().ok().filter(|x| x.is_finite())
}

/// The numbers of one package as typed.
pub struct Form {
    pub kind: &'static str,
    pub cells: Vec<Cell>,
    pub density: Density,
}

/// A footprint from the form, or what stops it: a message per row (beside its box) and one for
/// the whole form.
pub struct Made {
    pub footprint: Option<(pcb::Footprint, Value)>,
    pub wrong: Vec<Option<String>>,
    pub general: Option<String>,
}

fn example(kind: &str) -> Map<String, Value> {
    let v = ipc::KINDS.iter().find(|k| k.0 == kind).and_then(|k| serde_json::from_str::<Value>(k.2).ok());
    let mut m = v.and_then(|v| v.as_object().cloned()).unwrap_or_default();
    // The example's own part name must not end up on another part.
    m.remove("name");
    m
}

impl Form {
    /// The form for a generator kind, filled with its example and default numbers.
    pub fn new(kind: &str) -> Option<Form> {
        let kind = ipc::KINDS.iter().find(|k| k.0 == kind)?.0;
        let cells = rows(kind).iter().map(|row| Cell { row, key: row.key, min: String::new(), max: String::new(), touched: false }).collect();
        let mut form = Form { kind, cells, density: Density::Nominal };
        form.refill();
        Some(form)
    }

    /// The form for a package name: its pins and body where the name gives them.
    pub fn from_guess(g: &Guess) -> Option<Form> {
        let mut form = Form::new(g.kind)?;
        if let Some(n) = g.pins {
            form.set("pins", &n.to_string());
            let side = (1..=100).find(|s| s * s == n);
            if let (Some(s), "bga") = (side, form.kind) {
                form.set("rows", &s.to_string());
                form.set("cols", &s.to_string());
            }
        }
        if let Some((w, l)) = g.body {
            for (key, v) in [("body", w), ("body_w", w), ("body_l", l)] {
                form.set(key, &v.to_string());
            }
        }
        if let Some(size) = &g.size {
            form.set("size", size);
        }
        Some(form)
    }

    /// Type a value as the `part.wizard.set` hook gives it: "0.2, 0.3" is a min and a max.
    pub fn set(&mut self, key: &str, text: &str) {
        if key == "density" {
            self.density = Density::parse(text).unwrap_or_default();
            return;
        }
        let Some(c) = self.cells.iter_mut().find(|c| c.key == key || c.row.ways.iter().any(|w| w.0 == key)) else { return };
        if let Some(way) = c.row.ways.iter().find(|w| w.0 == key) {
            c.key = way.0;
        }
        match (c.row.ask, text.split_once([',', ' '])) {
            (Range, Some((lo, hi))) => (c.min, c.max) = (lo.trim().into(), hi.trim().into()),
            (Range, None) => (c.min, c.max) = (text.into(), text.into()),
            (Percent, _) if number(text).is_some_and(|x| x <= 1.0) => c.min = (number(text).unwrap_or_default() * 100.0).round().to_string(),
            _ => c.min = text.into(),
        }
        c.touched = true;
        self.refill();
    }

    pub fn cell(&self, key: &str) -> Option<&Cell> {
        self.cells.iter().find(|c| c.key == key)
    }

    fn count(&self, key: &str) -> Option<u32> {
        self.cell(key)?.min.trim().parse().ok()
    }

    /// A row that applies: two-pad crystals have no second row of pads.
    pub fn shown(&self, c: &Cell) -> bool {
        !(self.kind == "osccc" && c.row.letter == UP.letter && self.count("pins") == Some(2))
    }

    /// Measure the same distance another way, keeping the pads where they are.
    pub fn measure(&mut self, row: usize, key: &'static str) {
        let c = &self.cells[row];
        let pad = self.cell(if key.ends_with("_x") { "pad_w" } else { "pad_h" }).and_then(|p| number(&p.min)).unwrap_or(0.0);
        let pads = |k: &str| if k.starts_with("gap") { 0.0 } else if k.starts_with("pitch") { 1.0 } else { 2.0 };
        let text = number(&c.min).map(|v| (((v + (pads(key) - pads(c.key)) * pad) * 1e4).round() / 1e4).to_string());
        let c = &mut self.cells[row];
        c.key = key;
        c.min = text.unwrap_or_default();
    }

    /// The typed numbers as the generator's `dims`; what is not typed keeps the package's
    /// example or, where the generator has one, its JEDEC default.
    pub fn dims(&self) -> Value {
        let mut m = example(self.kind);
        // A chip without a size code has no defaults, so every number counts.
        let all = self.cell("size").is_some_and(|c| c.min.trim().is_empty() && c.touched);
        for c in &self.cells {
            // Not filled in yet: the example measures it one way.
            if !c.touched && c.min.is_empty() {
                continue;
            }
            for (key, _) in c.row.ways {
                m.remove(*key);
            }
            if !self.shown(c) || matches!(c.key, "ep_w" | "ep_h") || !(c.touched || all || !c.row.ways.is_empty()) {
                continue;
            }
            let v = match c.row.ask {
                Text if c.min.trim().is_empty() => None,
                Text => Some(json!(c.min.trim())),
                Count => c.min.trim().parse::<u32>().ok().map(|n| json!(n)),
                Percent => number(&c.min).map(|x| json!(x / 100.0)),
                One => number(&c.min).map(|x| json!(x)),
                Range => c.numbers().map(|(lo, hi)| json!([lo, hi])),
            };
            m.remove(c.key);
            if let Some(v) = v {
                m.insert(c.key.into(), v);
            }
        }
        if let (Some(w), Some(h)) = (self.cell("ep_w"), self.cell("ep_h"))
            && (w.touched || h.touched)
        {
            m.remove("ep");
            // One number each (0,25 too); "0.8, 1.0" is a range and takes its middle.
            let one = |t: &str| number(t).map_or_else(|| t.to_string(), |x| x.to_string());
            if let Some(ep) = exposed_pad(&one(&w.min), &one(&h.min)) {
                m.insert("ep".into(), ep);
            }
        }
        Value::Object(m)
    }

    /// Bring the boxes the user has not typed in up to the generator's numbers for the rest.
    pub fn refill(&mut self) {
        let Ok((_, record)) = ipc::generate_at(self.kind, &self.dims(), self.density) else { return };
        let used = &record["dims"];
        for c in self.cells.iter_mut().filter(|c| !c.touched) {
            match c.key {
                "ep_w" | "ep_h" => c.min = ep_axis_text(used.get("ep"), (c.key == "ep_h") as usize),
                "name" | "ep_name" => {}
                key => {
                    if let Some(v) = used.get(key) {
                        c.show(v);
                    }
                }
            }
        }
    }

    /// Pin counts and sizes the package cannot have, on the row to change.
    fn impossible(&self) -> Option<(&'static str, String)> {
        let pins = self.count("pins");
        if let Some(n) = pins {
            let rule = match self.kind {
                "sot23" if ![3, 5, 6].contains(&n) => Some("SOT-23 has 3, 5 or 6 pins."),
                "osccc" if ![2, 4].contains(&n) => Some("Crystals here have 2 or 4 pads."),
                "qfn" if n < 8 || n % 4 != 0 => Some("QFN pins come in fours, 8 or more."),
                "qfp" if n < 16 || n % 4 != 0 => Some("QFP pins come in fours, 16 or more."),
                "dfn" if n < 2 || n % 2 != 0 => Some("Pins on two sides come in pairs. Do not count the exposed pad."),
                "soic" | "tssop" | "msop" if n < 4 || n % 2 != 0 => Some("Pins on two sides come in pairs, 4 or more."),
                _ if n > 1000 => Some("That is more than 1000 pins. Check the number."),
                _ => None,
            };
            if let Some(rule) = rule {
                return Some(("pins", rule.into()));
            }
        }
        for (key, limit) in [("rows", if self.kind == "header" { 2 } else { 60 }), ("cols", if self.kind == "header" { 50 } else { 60 })] {
            if let Some(n) = self.count(key)
                && !(1..=limit).contains(&n)
            {
                return Some((key, format!("Type 1 to {limit}.")));
            }
        }
        let pitch = self.cell("pitch").and_then(|c| number(&c.min))?;
        if self.kind == "header" && ![2.54, 2.0, 1.27].iter().any(|p| (p - pitch).abs() < 0.01) {
            return Some(("pitch", "Pin headers are 2.54, 2.0 or 1.27 mm apart.".into()));
        }
        if pitch < 0.3 {
            return Some(("pitch", "Pins under 0.3 mm apart cannot be made here. Check the number.".into()));
        }
        // The pins of one side must fit along the body.
        let (sides, key) = match self.kind {
            "qfn" | "qfp" => (4, "body"),
            "dfn" | "soic" | "tssop" | "msop" => (2, "body_l"),
            _ => return None,
        };
        let (n, body) = (pins? / sides, self.cell(key)?.numbers()?.1);
        let need = (n.max(1) - 1) as f64 * pitch;
        (need > body).then(|| (key, format!("{n} pins {pitch} mm apart need {} mm on each side. Check the body size and the pins.", (need * 100.0).round() / 100.0)))
    }

    /// Check every box, then make the footprint.
    pub fn make(&self) -> Made {
        let mut wrong: Vec<Option<String>> = self.cells.iter().map(|c| if self.shown(c) { c.wrong() } else { None }).collect();
        let at = |key: &str| self.cells.iter().position(|c| c.key == key && self.shown(c));
        if let (Some(w), Some(h)) = (at("ep_w"), at("ep_h")) {
            for (empty, other) in [(w, h), (h, w)] {
                if self.cells[empty].min.trim().is_empty() && !self.cells[other].min.trim().is_empty() {
                    wrong[empty] = Some("Type this too, or empty both if there is no exposed pad.".into());
                }
            }
        }
        if wrong.iter().all(Option::is_none)
            && let Some((key, why)) = self.impossible()
            && let Some(i) = at(key)
        {
            wrong[i] = Some(why);
        }
        if wrong.iter().any(Option::is_some) {
            return Made { footprint: None, wrong, general: None };
        }
        match ipc::generate_at(self.kind, &self.dims(), self.density) {
            Ok(made) => Made { footprint: Some(made), wrong, general: None },
            Err(e) => {
                // The generator names its keys in backticks: put the reason beside the first one shown.
                let place = e.split('`').skip(1).step_by(2).find_map(|k| at(if k == "ep" { "ep_w" } else { k }));
                let mut why = e.clone();
                for c in &self.cells {
                    why = why.replace(&format!("`{}`", c.key), &format!("the {}", c.name().to_lowercase()));
                }
                why = why.replace("`ep`", "its size").replace('`', "");
                let why = why[..1].to_uppercase() + &why[1..] + ".";
                match place {
                    Some(i) => {
                        wrong[i] = Some(why);
                        Made { footprint: None, wrong, general: None }
                    }
                    None => Made { footprint: None, wrong, general: Some(why) },
                }
            }
        }
    }

    /// The parameters of `part.footprint.generate`, once every box is right.
    pub fn params(&self) -> Option<Value> {
        self.make().footprint?;
        Some(json!({"kind": self.kind, "density": self.density.letter(), "dims": self.dims()}))
    }

    /// "QFN-16", "Chip 0603".
    pub fn title(&self) -> String {
        let count = |k| self.count(k).unwrap_or(0);
        let name = card_of(self.kind).map_or(self.kind, |c| c.name);
        match self.kind {
            "tssop" | "msop" => format!("{}-{}", self.kind.to_uppercase(), count("pins")),
            "bga" => format!("BGA-{}", count("rows") * count("cols")),
            "header" => format!("Pin header, {} x {}", count("rows"), count("cols")),
            "chip" => format!("Chip {}", self.cell("size").map_or("", |c| c.min.trim())),
            _ if self.count("pins").is_some() => format!("{name}-{}", count("pins")),
            _ => name.into(),
        }
    }

    /// Where the numbers nobody typed come from.
    pub fn source(&self, record: Option<&Value>) -> Option<String> {
        if self.cells.iter().all(|c| c.touched || c.row.folded || !self.shown(c)) {
            return None;
        }
        Some(match record.and_then(|r| r["dims"]["defaults"].as_str()) {
            Some(d) if d.contains("JEDEC") => format!("Filled in from {}. Change what your datasheet gives differently.", d.trim_end_matches(" where not given")),
            Some(_) => "Filled in with typical sizes. Replace them with your datasheet's numbers.".into(),
            None => "Filled in with an example part. Replace every number with your datasheet's.".into(),
        })
    }
}

/// The pads in words: "16 pads of 0.825 × 0.26 mm, and exposed pad 17".
pub fn pads_in_words(fp: &pcb::Footprint, exposed: Option<&str>) -> String {
    let mm = |v: i64| ((v as f64 / 1e3).round() / 1e3).to_string();
    let mut groups: Vec<(usize, String)> = vec![];
    let mut last = None;
    for p in fp.items.iter().filter_map(|i| if let pcb::Kind::Pad(p) = &i.kind { Some(p) } else { None }) {
        if exposed.is_some_and(|e| e == p.name) {
            last = Some(format!("exposed pad {}", p.name));
            continue;
        }
        let (a, b) = (p.size.x.max(p.size.y), p.size.x.min(p.size.y));
        let size = if a == b && !matches!(p.shape, pcb::PadShape::Rect) { mm(a) } else { format!("{} × {}", mm(a), mm(b)) };
        let hole = p.hole.as_ref().map(|h| if h.slot.is_some() { " with slots".into() } else if h.plated { format!(" with {} mm holes", mm(h.diameter)) } else { " (holes for pegs)".into() }).unwrap_or_default();
        let what = format!("{size} mm{hole}");
        match groups.iter_mut().find(|g| g.1 == what) {
            Some(g) => g.0 += 1,
            None => groups.push((1, what)),
        }
    }
    let mut words: Vec<String> = groups.iter().enumerate().map(|(i, (n, what))| if i == 0 { format!("{n} pad{} of {what}", if *n == 1 { "" } else { "s" }) } else { format!("{n} of {what}") }).collect();
    words.extend(last);
    match words.split_last() {
        Some((end, rest)) if !rest.is_empty() => format!("{}, and {end}", rest.join(", ")),
        _ => words.concat(),
    }
}
