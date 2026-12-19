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
