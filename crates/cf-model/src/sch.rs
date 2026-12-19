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

/// Param names holding how far a part's designator or comment text was dragged from its
/// default place, as `"dx,dy"` in nanometres (sheet frame).
pub const DESIGNATOR_OFFSET: &str = "_DesignatorOffset";
pub const COMMENT_OFFSET: &str = "_CommentOffset";

/// Where a text label of a component is drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct LabelPlace {
    pub text: String,
    pub at: Point,
    /// (0, 0) bottom left ... (1, 1) top right, upright text.
    pub anchor: (f64, f64),
}

pub fn label_offset(c: &Component, name: &str) -> Point {
    let v = crate::param(&c.params, name).and_then(|s| s.split_once(',')).and_then(|(x, y)| Some((x.trim().parse().ok()?, y.trim().parse().ok()?)));
    v.map_or(Point { x: 0, y: 0 }, |(x, y)| Point { x, y })
}

/// The extents of a placed component that text must stay clear of: body shapes, pins out to
/// their wire ends, and room for the pin numbers drawn above horizontal pins.
pub fn component_extent(c: &Component) -> cf_geom::Rect {
    let mut r = cf_geom::Rect::EMPTY;
    let f = |q: Point| c.placement.apply(q);
    for p in c.symbol.pins.iter().filter(|p| !p.hidden && (p.part == 0 || p.part == c.part)) {
        let (a, h) = (f(p.at), f(p.hot()));
        r.add(a);
        r.add(h);
        if a.y == h.y {
            r.add(Point { x: h.x, y: h.y + 1_900_000 });
        }
    }
    for s in &c.symbol.shapes {
        let pts: Vec<Point> = match s {
            Shape::Line { a, b, .. } | Shape::Rect { a, b, .. } | Shape::RoundRect { a, b, .. } => vec![*a, *b],
            Shape::Polyline { points, .. } | Shape::Polygon { points, .. } | Shape::Bezier { points, .. } => points.clone(),
            Shape::Ellipse { centre, radius, .. } => vec![*centre - *radius, *centre + *radius],
            Shape::Arc { arc, .. } => { let b = arc.bbox(); vec![b.min, b.max] }
            Shape::Text(_) => continue,
        };
        for q in pts {
            r.add(f(q));
        }
    }
    if r.is_empty() { cf_geom::Rect::new(c.placement.at, c.placement.at) } else { r }
}

/// The designator and the comment (Value) of a placed component, upright and clear of its body
/// and pins: above and below an IC, beside a small part standing on end. Dragged offsets apply.
pub fn component_labels(c: &Component) -> (LabelPlace, Option<LabelPlace>) {
    let r = component_extent(c);
    let gap = 600_000;
    let beside = (c.placement.rotation.rem_euclid(180.0) - 90.0).abs() < 1.0 && c.symbol.pins.len() <= 3;
    let (dpos, danchor, cpos, canchor) = if beside {
        let at = Point { x: r.max.x + 1_270_000, y: r.centre().y };
        (at, (0.0, 0.0), at, (0.0, 1.0))
    } else {
        (Point { x: r.centre().x, y: r.max.y + gap }, (0.5, 0.0), Point { x: r.centre().x, y: r.min.y - gap }, (0.5, 1.0))
    };
    let d = label_offset(c, DESIGNATOR_OFFSET);
    let k = label_offset(c, COMMENT_OFFSET);
    let designator = LabelPlace { text: part_designator(c), at: dpos + d, anchor: danchor };
    let comment = crate::param(&c.params, "Value").filter(|v| !v.is_empty()).map(|v| LabelPlace { text: v.to_string(), at: cpos + k, anchor: canchor });
    (designator, comment)
}

/// Where junction dots go on a sheet without anyone placing them: a point where three or more
/// connections meet (a wire end on the side of another wire, three wires at a corner, a pin
/// where wires meet). Drawn from the geometry, so they appear and vanish as wires are added and
/// removed. Dots someone placed by hand are separate items.
pub fn junction_points(sheet: &Sheet) -> Vec<Point> {
    let mut segs: Vec<(Point, Point)> = vec![];
    let mut cands: Vec<Point> = vec![];
    let mut pins: Vec<Point> = vec![];
    for item in &sheet.items {
        match &item.kind {
            Kind::Wire { points } => {
                segs.extend(points.windows(2).map(|w| (w[0], w[1])));
                cands.extend(points.iter().copied());
            }
            Kind::Component(c) => pins.extend(c.symbol.pins.iter().filter(|p| p.part == 0 || p.part == c.part).map(|p| c.placement.apply(p.hot()))),
            _ => {}
        }
    }
    cands.extend(pins.iter().copied());
    cands.sort_by_key(|p| (p.x, p.y));
    cands.dedup();
    let mut out = vec![];
    for q in cands {
        let mut arms = pins.iter().filter(|p| **p == q).count();
        for (a, b) in &segs {
            if *a == q || *b == q {
                arms += 1;
            } else if cf_geom::distance_to_segment(q, *a, *b) < 1.0 {
                arms += 2;
            }
        }
        if arms >= 3 {
            out.push(q);
        }
    }
    out
}

/// The designator as drawn: U1 for an ordinary part, U1A and U1B for the units of a multi-unit one.
pub fn part_designator(c: &Component) -> String {
    if c.part_count > 1 && c.part >= 1 && c.part <= 26 {
        format!("{}{}", c.designator, (b'A' + (c.part - 1) as u8) as char)
    } else {
        c.designator.clone()
    }
}
