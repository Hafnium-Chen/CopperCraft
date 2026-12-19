//! Schematic sheets. Coordinates are nanometres in sheet space, Y up, origin bottom left.

use crate::{Id, Origin, Param};
use cf_geom::{Arc, Point, Placement};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Sheet {
    pub id: Id,
    pub name: String,
    /// The source file name, e.g. "Power_Sheet5.SchDoc".
    pub file: String,
    /// Width and height of the drawing area.
    pub size: Point,
    pub items: Vec<Item>,
    #[serde(default)]
    pub params: Vec<Param>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: Id,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
    pub kind: Kind,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Kind {
    Component(Component),
    Wire { points: Vec<Point> },
    Bus { points: Vec<Point> },
    BusEntry { a: Point, b: Point },
    Junction { at: Point },
    NetLabel(Label),
    PowerPort(PowerPort),
    Port(Port),
    SheetSymbol(SheetSymbol),
    NoErc { at: Point },
    Text(Text),
    Shape(Shape),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Component {
    pub designator: String,
    /// Which part of a multi-part component this is, from 1.
    pub part: u32,
    pub part_count: u32,
    pub placement: Placement,
    pub symbol: Symbol,
    /// Name of the symbol or part in its library ("LibReference" in Altium).
    pub lib_ref: String,
    pub description: String,
    pub params: Vec<Param>,
    /// Footprint names this part may use; the first is current.
    pub footprints: Vec<String>,
    /// Ties the schematic part to its board component (Altium's UniqueId).
    pub unique_id: String,
}

/// A symbol drawn in its own frame: pins and graphics before the component's placement.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Symbol {
    pub pins: Vec<Pin>,
    pub shapes: Vec<Shape>,
}

/// A symbol pin. As in Altium, `at` is where the pin meets the body and the electrical end is
/// `length` further along `angle`: see [`Pin::hot`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pin {
    pub number: String,
    pub name: String,
    /// The electrical end, where wires connect, in the symbol's frame.
    pub at: Point,
    pub length: i64,
    /// Direction from the electrical end towards the body, degrees (0 = the body is to the right).
    pub angle: f64,
    pub electrical: PinType,
    pub hidden: bool,
    /// Which part of a multi-part symbol; 0 means every part.
    pub part: u32,
}

impl Pin {
    /// The connection point, in the symbol frame.
    pub fn hot(&self) -> Point {
        Point::polar(self.at, self.length, self.angle)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PinType {
    Input,
    Io,
    Output,
    OpenCollector,
    #[default]
    Passive,
    HiZ,
    OpenEmitter,
    Power,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Label {
    pub at: Point,
    pub text: String,
    pub angle: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PowerStyle {
    Circle,
    Arrow,
    #[default]
    Bar,
    Wave,
    PowerGround,
    SignalGround,
    Earth,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PowerPort {
    pub at: Point,
    pub net: String,
    pub style: PowerStyle,
    pub angle: f64,
    pub show_net: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PortIo {
    #[default]
    Unspecified,
    Output,
    Input,
    Bidirectional,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Port {
    pub at: Point,
    pub name: String,
    pub io: PortIo,
    pub width: i64,
    pub height: i64,
    /// Horizontal ports connect at either end; vertical ones at top or bottom.
    pub vertical: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SheetSymbol {
    /// Top-left corner, as Altium places them.
    pub at: Point,
    pub size: Point,
    pub name: String,
    pub file: String,
    pub entries: Vec<SheetEntry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SheetEntry {
    pub name: String,
    pub side: Side,
    /// Distance from the symbol's top (left/right sides) or left edge (top/bottom).
    pub offset: i64,
    pub io: PortIo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Justify {
    #[default]
    BottomLeft,
    BottomCentre,
    BottomRight,
    MiddleLeft,
    MiddleCentre,
    MiddleRight,
    TopLeft,
    TopCentre,
    TopRight,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Text {
    pub at: Point,
    pub text: String,
    pub size: i64,
    pub angle: f64,
    pub justify: Justify,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "shape", rename_all = "snake_case")]
pub enum Shape {
    Line { a: Point, b: Point, width: i64 },
    Polyline { points: Vec<Point>, width: i64 },
    Polygon { points: Vec<Point>, width: i64, filled: bool },
    Rect { a: Point, b: Point, width: i64, filled: bool },
    RoundRect { a: Point, b: Point, radius: Point, width: i64, filled: bool },
    Arc { arc: Arc, width: i64 },
    Ellipse { centre: Point, radius: Point, width: i64, filled: bool },
    Bezier { points: Vec<Point>, width: i64 },
    Text(Text),
}

/// Where and how to draw a pin's name inside the symbol body, Altium style. Shared by the app
/// and the screenshot renderer so both draw the same thing.
#[derive(Debug, Clone, PartialEq)]
pub struct PinLabel {
    /// The name with overbar markup removed.
    pub text: String,
    /// The end of the text that touches the body, in the sheet frame.
    pub at: Point,
    /// 0 for left and right pins, 90 for top and bottom pins (reads upwards).
    pub angle: f64,
    /// Anchor in the text's own frame: (0, 0.5) starts at `at`, (1, 0.5) ends there.
    pub anchor: (f64, f64),
    /// Overbars as fractions (0..1) of the text length.
    pub bars: Vec<(f64, f64)>,
}

/// Split a pin name into plain text and overbar ranges. A leading `~` overbars the whole name
/// (`~RESET`), `~{WR}` overbars a part (`A~{B}C`).
pub fn parse_overbar(name: &str) -> (String, Vec<(f64, f64)>) {
    let mut text = String::new();
    let mut ranges: Vec<(usize, usize)> = vec![];
    let cs: Vec<char> = name.chars().collect();
    let mut i = 0;
    while i < cs.len() {
        if cs[i] == '~' && cs.get(i + 1) == Some(&'{') && let Some(end) = cs[i + 2..].iter().position(|c| *c == '}') {
            let start = text.chars().count();
            text.extend(&cs[i + 2..i + 2 + end]);
            ranges.push((start, text.chars().count()));
            i += end + 3;
        } else if cs[i] == '~' && i == 0 && cs.len() > 1 {
            text.extend(&cs[1..]);
            ranges.push((0, text.chars().count()));
            break;
        } else {
            text.push(cs[i]);
            i += 1;
        }
    }
    let n = text.chars().count().max(1) as f64;
    (text, ranges.into_iter().map(|(a, b)| (a as f64 / n, b as f64 / n)).collect())
}

/// The label for `pin` placed with `pl`, or None when the name adds nothing (empty, the same as
/// the number) or the symbol has no body to put it in.
pub fn pin_label(symbol: &Symbol, pin: &Pin, pl: &crate::geom::Placement) -> Option<PinLabel> {
    if pin.hidden || pin.name.is_empty() || pin.name == pin.number || pin.name == "~" || pin.name == "*" {
        return None;
    }
    if !symbol.shapes.iter().any(|s| matches!(s, Shape::Rect { .. } | Shape::RoundRect { .. })) {
        return None;
    }
    let (body, hot) = (pl.apply(pin.at), pl.apply(pin.hot()));
    let (dx, dy) = (body.x - hot.x, body.y - hot.y);
    let gap = 600_000;
    let (text, bars) = parse_overbar(&pin.name);
    Some(if dx.abs() >= dy.abs() {
        let s = dx.signum();
        PinLabel { text, at: Point { x: body.x + s * gap, y: body.y }, angle: 0.0, anchor: (if s > 0 { 0.0 } else { 1.0 }, 0.5), bars }
    } else {
        let s = dy.signum();
        PinLabel { text, at: Point { x: body.x, y: body.y + s * gap }, angle: 90.0, anchor: (if s > 0 { 0.0 } else { 1.0 }, 0.5), bars }
    })
}

#[cfg(test)]
mod pin_label_tests {
    use super::*;

    #[test]
    fn overbar_markup() {
        assert_eq!(parse_overbar("~RESET"), ("RESET".into(), vec![(0.0, 1.0)]));
        assert_eq!(parse_overbar("PB5"), ("PB5".into(), vec![]));
        let (t, b) = parse_overbar("A~{WR}B");
        assert_eq!(t, "AWRB");
        assert_eq!(b, vec![(0.25, 0.75)]);
        assert_eq!(parse_overbar("~").0, "~");
    }
}
