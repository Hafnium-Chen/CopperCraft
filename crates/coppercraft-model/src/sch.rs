//! Schematic sheets. Coordinates are nanometres in sheet space, Y up, origin bottom left.

use crate::{Id, Origin, Param};
use coppercraft_geom::{Arc, Point, Placement};
use crate::sch_look::{TEXT_H, text_height};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Sheet {
    pub id: Id,
    pub name: String,
    /// The source file name, e.g. "Power_Sheet5.SchDoc".
    pub file: String,
    /// Width and height of the drawing area.
    pub size: Point,
    pub items: Vec<crate::Shared<Item>>,
    #[serde(default)]
    pub params: Vec<Param>,
    /// The sheet template drawing its border and title block ([`crate::frame`]); empty for the
    /// default.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub template: String,
    /// The sheet's system font, which pin names and numbers are drawn in (Altium's Document
    /// Options > System Font); the default is the schematic's stroke look.
    #[serde(default, skip_serializing_if = "Font::is_default")]
    pub system_font: Font,
    /// Show the ports' cross references (Reports > Port Cross Reference), worked out when drawn.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub port_xrefs: bool,
    /// Zone counts, margin width and border colour that replace the template's own.
    #[serde(default, skip_serializing_if = "SheetFrame::is_default")]
    pub frame: SheetFrame,
    /// Which revision of the Altium importer made this sheet, 0 for one it did not make (or one
    /// made before revisions). Write-back refuses a sheet whose importer read less than it now
    /// writes.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub imported: u32,
    /// Guide lines the cursor can snap to (Altium's Snap Guides), kept sorted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub guides: Vec<Guide>,
    /// On a device sheet, what its file had for each object that came from the file, by the
    /// object's id here: Update Schematics in Sheet finds the object again by it, and tells a
    /// value set here from one the file changed.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub device_items: std::collections::BTreeMap<Id, DeviceItem>,
    /// The unit Altium shows the sheet in, by Altium's number (0 mil, 1 mm, 4 its default of
    /// 10 mil). It decides how near a wire must end to a pin to connect. `None` for a sheet made
    /// here or imported before this was read: the export then goes by where things are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_unit: Option<u8>,
}

/// One object of a device sheet as its file had it when the sheet was last read.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DeviceItem {
    /// The object's id in the file.
    pub id: Id,
    /// The rest is a component's, as in the file: its parameters, footprints, description, type
    /// and pin numbers in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub params: Vec<Param>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub footprints: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "PartAttrs::is_default")]
    pub attrs: PartAttrs,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pins: Vec<String>,
}

/// A guide line across a sheet: a vertical line at x or a horizontal line at y.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Guide {
    /// True for a vertical line (at `at` on x), false for a horizontal one (at `at` on y).
    pub vertical: bool,
    pub at: crate::geom::Coord,
}

/// Per-sheet overrides of the frame the template draws (Altium's Page Options: X Region
/// Count, Y Region Count, Margin Width and the border colour). Zero or `None` keeps the
/// template's value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SheetFrame {
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub x_zones: u32,
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub y_zones: u32,
    /// The zone strip between the outer line and the drawing border, nanometres.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub margin: i64,
    /// 0xRRGGBB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border_color: Option<u32>,
    /// The paper's colour, 0xRRGGBB (Altium's Sheet Color); `None` is the usual cream.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet_color: Option<u32>,
    /// Leave out the border lines (Altium's Show Border, off).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hide_border: bool,
    /// Leave out the zone ticks, numbers and letters (Altium's Show Reference Zones, off).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hide_zones: bool,
}

fn is_zero_u32(v: &u32) -> bool { *v == 0 }

impl SheetFrame {
    pub fn is_default(&self) -> bool { *self == Self::default() }
}

/// A text's font and height as a schematic object records it; the default (size 0, stroke) draws
/// the object's usual look from [`crate::sch_look`].
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Font {
    #[serde(default, skip_serializing_if = "is_zero")]
    pub size: i64,
    #[serde(default, skip_serializing_if = "crate::pcb::TextFont::is_default")]
    pub face: crate::pcb::TextFont,
}

impl Font {
    pub fn is_default(&self) -> bool {
        *self == Font::default()
    }

    /// The text height: the recorded size, else the default.
    pub fn height(&self) -> i64 {
        if self.size > 0 { self.size } else { TEXT_H }
    }
}

/// Altium's four line widths.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LineWidth { Smallest, Small, Medium, Large }

impl LineWidth {
    pub const ALL: [LineWidth; 4] = [Self::Smallest, Self::Small, Self::Medium, Self::Large];
    pub fn label(self) -> &'static str {
        match self { Self::Smallest => "Smallest", Self::Small => "Small", Self::Medium => "Medium", Self::Large => "Large" }
    }
    pub fn parse(s: &str) -> Option<Self> { Self::ALL.into_iter().find(|w| w.label().eq_ignore_ascii_case(s.trim())) }
    /// Drawn width in nanometres: Altium's 1, 10, 30 and 50 mil lines.
    pub fn nm(self) -> i64 {
        match self { Self::Smallest => 25_400, Self::Small => 254_000, Self::Medium => 762_000, Self::Large => 1_270_000 }
    }
}

/// Width and colour of a wire or bus. `None` means the default: Small and the
/// theme's wire colour for a wire, Large and the bus colour for a bus.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineStyle {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<LineWidth>,
    /// 0xRRGGBB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<u32>,
}

impl LineStyle {
    pub fn is_default(&self) -> bool { *self == Self::default() }
    /// The drawn width in nanometres, `default` when none is set.
    pub fn width_nm(&self, default: i64) -> i64 { self.width.map_or(default, LineWidth::nm) }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: Id,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
    /// The colours and line style the object was drawn with; the default draws it in the
    /// schematic's own colours.
    #[serde(default, skip_serializing_if = "Style::is_default")]
    pub style: Style,
    pub kind: Kind,
}

/// How a line is broken up (Altium's line style).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dash {
    #[default]
    Solid,
    Dashed,
    Dotted,
    DashDot,
}

impl Dash {
    /// Altium's `LINESTYLE` number: 0 solid, 1 dashed, 2 dotted, 3 dash-dotted.
    pub fn from_altium(n: i64) -> Dash {
        match n {
            1 => Dash::Dashed,
            2 => Dash::Dotted,
            3 => Dash::DashDot,
            _ => Dash::Solid,
        }
    }

    pub fn to_altium(self) -> i64 {
        self as i64
    }
}

/// Colours (`0xRRGGBB`) and line style of one drawn object. `None` is the schematic's usual colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Style {
    /// Lines and text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<u32>,
    /// The inside of a closed shape.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<u32>,
    #[serde(default, skip_serializing_if = "Dash::is_solid")]
    pub dash: Dash,
    /// A closed shape that is drawn as an outline only.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hollow: bool,
}

impl Dash {
    pub fn is_solid(&self) -> bool {
        *self == Dash::Solid
    }
}

impl Style {
    pub fn is_default(&self) -> bool {
        *self == Style::default()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Kind {
    Component(Component),
    Wire { points: Vec<Point>, #[serde(default, skip_serializing_if = "LineStyle::is_default")] style: LineStyle },
    Bus { points: Vec<Point>, #[serde(default, skip_serializing_if = "LineStyle::is_default")] style: LineStyle },
    BusEntry { a: Point, b: Point },
    Junction { at: Point },
    NetLabel(Label),
    PowerPort(PowerPort),
    Port(Port),
    SheetSymbol(SheetSymbol),
    NoErc {
        at: Point,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        violation: Option<String>,
    },
    Text(Text),
    Shape(Shape),
    HarnessConnector(HarnessConnector),
    /// A thick wire carrying several named signals between harness connectors.
    SignalHarness {
        points: Vec<Point>,
        /// The harness name, like a net label on it. Same-named harnesses are one harness.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        name: String,
    },
    /// A box of word-wrapped text (Altium's Text Frame); a note is a yellow one with a folded corner.
    TextFrame(TextFrame),
    /// Altium's Parameter Set directive: parameters for the net of the wire it touches at `at`.
    /// A `ClassName` parameter puts that net in the PCB net class of that name.
    ParameterSet(ParameterSet),
    /// Altium's Compile Mask: objects wholly inside the box are left out of the netlist and ERC.
    CompileMask { a: Point, b: Point },
    /// Altium's Blanket: an area whose parameter set (`ClassName`, `DifferentialPairs`, `Impedance`)
    /// applies to every net with a wire or label inside it.
    Blanket(Blanket),
    /// A picture (Altium's Image): the PNG lives in the project's image store under `hash`.
    Image(Image),
}

impl Kind {
    /// Altium's name for the object kind, as Properties, Find Similar and the object lists show it.
    pub fn title(&self) -> &'static str {
        match self {
            Kind::Component(_) => "Component",
            Kind::Wire { .. } => "Wire",
            Kind::Bus { .. } => "Bus",
            Kind::BusEntry { .. } => "Bus Entry",
            Kind::Junction { .. } => "Junction",
            Kind::NetLabel(_) => "Net Label",
            Kind::PowerPort(_) => "Power Port",
            Kind::Port(_) => "Port",
            Kind::SheetSymbol(_) => "Sheet Symbol",
            Kind::NoErc { .. } => "No ERC",
            Kind::Text(_) => "Text",
            Kind::Shape(sh) => match sh {
                Shape::Line { .. } => "Line",
                Shape::Polyline { .. } => "Polyline",
                Shape::Polygon { .. } => "Polygon",
                Shape::Rect { .. } => "Rectangle",
                Shape::RoundRect { .. } => "Round Rectangle",
                Shape::Arc { .. } => "Arc",
                Shape::Ellipse { .. } => "Ellipse",
                Shape::Bezier { .. } => "Bezier",
                Shape::Text(_) => "Text",
            },
            Kind::HarnessConnector(_) => "Harness Connector",
            Kind::SignalHarness { .. } => "Signal Harness",
            Kind::TextFrame(f) if f.note => "Note",
            Kind::TextFrame(_) => "Text Frame",
            Kind::ParameterSet(_) => "Parameter Set",
            Kind::CompileMask { .. } => "Compile Mask",
            Kind::Blanket(_) => "Blanket",
            Kind::Image(_) => "Image",
        }
    }
}

/// A polygon on the sheet (a rectangle is four points) carrying parameters for the nets inside.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Blanket {
    pub points: Vec<Point>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub params: Vec<Param>,
    /// Where the parameter directive touches the outline and which way (degrees, 90 is up) its
    /// stem points; None puts it at the middle of the first edge, pointing out of the area.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<(Point, f64)>,
    /// Names of `params` the directive keeps off the sheet (Altium's ISHIDDEN), kept for export.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden: Vec<String>,
}

/// Whether a parameter set of this name is Altium's Differential Pair directive.
fn diff_pair_name(name: &str) -> bool {
    name.eq_ignore_ascii_case("DIFFPAIR") || name.eq_ignore_ascii_case("Differential Pair")
}

impl Blanket {
    /// Whether the directive attached to it is a Differential Pair one.
    pub fn is_diff_pair(&self) -> bool {
        diff_pair_name(&self.name)
    }

    pub fn bbox(&self) -> coppercraft_geom::Rect {
        self.points.iter().copied().collect()
    }

    /// The outline cut into dashes (`on` then `off` long, nm), for drawing it dashed.
    pub fn dashes(&self, on: i64, off: i64) -> Vec<(Point, Point)> {
        let mut out = vec![];
        let n = self.points.len();
        for i in 0..n {
            let (a, b) = (self.points[i], self.points[(i + 1) % n]);
            let len = (((b.x - a.x) as f64).powi(2) + ((b.y - a.y) as f64).powi(2)).sqrt();
            if len < 1.0 || n < 2 {
                continue;
            }
            let at = |d: f64| coppercraft_geom::pt(a.x + ((b.x - a.x) as f64 * d / len) as i64, a.y + ((b.y - a.y) as f64 * d / len) as i64);
            let mut d = 0.0;
            while d < len {
                out.push((at(d), at((d + on as f64).min(len))));
                d += (on + off) as f64;
            }
        }
        out
    }

    /// Whether `p` is inside the polygon (edges count as inside).
    pub fn contains(&self, p: Point) -> bool {
        let n = self.points.len();
        if n < 3 || !self.bbox().contains(p) {
            return false;
        }
        let mut inside = false;
        for i in 0..n {
            let (a, b) = (self.points[i], self.points[(i + 1) % n]);
            let cross = (b.x - a.x) as i128 * (p.y - a.y) as i128 - (b.y - a.y) as i128 * (p.x - a.x) as i128;
            let within = p.x >= a.x.min(b.x) && p.x <= a.x.max(b.x) && p.y >= a.y.min(b.y) && p.y <= a.y.max(b.y);
            if cross == 0 && within {
                return true;
            }
            if (a.y > p.y) != (b.y > p.y) {
                let right = if b.y > a.y { cross > 0 } else { cross < 0 };
                if right {
                    inside = !inside;
                }
            }
        }
        inside
    }
}

/// A picture on a sheet. `hash` is the SHA-256 (hex) of the PNG bytes in `Project::images`, so
/// the sheet file stays small and the same picture used twice is stored once.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Image {
    pub a: Point,
    pub b: Point,
    pub hash: String,
    /// Keep the picture's proportions (fit inside the box) instead of stretching it.
    #[serde(default)]
    pub keep_aspect: bool,
    #[serde(default)]
    pub border: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextFrame {
    pub a: Point,
    pub b: Point,
    pub text: String,
    pub size: i64,
    #[serde(default)]
    pub border: bool,
    #[serde(default)]
    pub fill: bool,
    /// Drawn as a note: yellow paper, folded corner, `author` at the bottom.
    #[serde(default)]
    pub note: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub author: String,
    /// The font: `Stroke` is the schematic's default look, or a bundled TrueType family.
    #[serde(default, skip_serializing_if = "crate::pcb::TextFont::is_default")]
    pub font: crate::pcb::TextFont,
    /// The text's colour as `0xRRGGBB` (the item's colour is the box's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<u32>,
    /// Alignment, wrapping and colours (Altium's text frame Properties).
    #[serde(default, skip_serializing_if = "FrameStyle::is_default")]
    pub style: FrameStyle,
}

/// Where a text frame sets its lines between its left and right edges.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrameAlign {
    #[default]
    Left,
    Centre,
    Right,
}

/// How a text frame looks beyond its text: alignment, whether long lines wrap, and the border and
/// fill colours as 0xRRGGBB (None: the sheet's drawing colours).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FrameStyle {
    #[serde(default)]
    pub align: FrameAlign,
    /// Long lines run on instead of wrapping at the right edge.
    #[serde(default)]
    pub no_wrap: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border_color: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill_color: Option<u32>,
    /// The border line (Altium's Border Width). None is Small (10 mil).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border_width: Option<LineWidth>,
    /// Clip To Area: with word wrap off, a line wider than the frame is cut at the right edge
    /// instead of running past it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub clip: bool,
    /// The text is underlined.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub underline: bool,
    /// A note folded away to a small marker at its upper left corner (Altium's Collapsed).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub collapsed: bool,
}

/// The side of the marker a collapsed note is drawn as (200 mil).
const COLLAPSED_NOTE: i64 = 5_080_000;

impl FrameStyle {
    pub fn is_default(&self) -> bool {
        *self == FrameStyle::default()
    }
}

impl TextFrame {
    /// Its box, lower left and upper right.
    pub fn corners(&self) -> (Point, Point) {
        let (a, b) = (self.a, self.b);
        (Point { x: a.x.min(b.x), y: a.y.min(b.y) }, Point { x: a.x.max(b.x), y: a.y.max(b.y) })
    }

    /// Whether this is a note folded away to its marker, so its text is not drawn.
    pub fn is_collapsed(&self) -> bool {
        self.note && self.style.collapsed
    }

    /// The box it covers on the sheet, lower left and upper right: its own, or the marker of a
    /// collapsed note.
    pub fn shown_box(&self) -> (Point, Point) {
        let (lo, hi) = self.corners();
        if !self.is_collapsed() {
            return (lo, hi);
        }
        (Point { x: lo.x, y: lo.y.max(hi.y - COLLAPSED_NOTE) }, Point { x: hi.x.min(lo.x + COLLAPSED_NOTE), y: hi.y })
    }

    /// The outline to fill and draw, and the turned-down corner of a note.
    pub fn outline(&self) -> (Vec<Point>, Option<[Point; 3]>) {
        let (lo, hi) = self.shown_box();
        let p = |x, y| Point { x, y };
        if !self.note {
            return (vec![lo, p(hi.x, lo.y), hi, p(lo.x, hi.y)], None);
        }
        let fold = (hi.x - lo.x).min(hi.y - lo.y).min(2_540_000) / 2;
        (vec![lo, p(hi.x - fold, lo.y), p(hi.x, lo.y + fold), hi, p(lo.x, hi.y)], Some([p(hi.x - fold, lo.y), p(hi.x - fold, lo.y + fold), p(hi.x, lo.y + fold)]))
    }

    /// The fill and border colours: the chosen ones, else a note's yellow paper or `plain`, the
    /// sheet's drawing colours.
    pub fn box_colours(&self, plain: (u32, u32)) -> (u32, u32) {
        let usual = if self.note { (0xFF_F5A8, 0x8A_7A00) } else { plain };
        (self.style.fill_color.unwrap_or(usual.0), self.style.border_color.unwrap_or(usual.1))
    }

    /// The margin beside and above the text: a third of its size, less when the box is so low
    /// that the first line would otherwise not fit.
    pub fn margin(&self) -> (crate::geom::Coord, crate::geom::Coord) {
        let (lo, hi) = self.corners();
        let pad = self.size / 3;
        (pad, pad.min(((hi.y - lo.y - self.size) / 2).max(0)))
    }

    /// Where each wrapped line that fits goes: the point and the fraction of its width left of it.
    /// The first line is drawn even in a box lower than the text, as Altium draws it.
    pub fn line_places(&self, lines: usize) -> impl Iterator<Item = (Point, f64)> + '_ {
        let (lo, hi) = self.corners();
        let (px, py) = self.margin();
        let (x, ax) = match self.style.align {
            FrameAlign::Left => (lo.x + px, 0.0),
            FrameAlign::Centre => ((lo.x + hi.x) / 2, 0.5),
            FrameAlign::Right => (hi.x - px, 1.0),
        };
        (0..lines as crate::geom::Coord).map(move |i| (i, hi.y - py - i * self.size * 3 / 2)).take_while(move |&(i, y)| i == 0 || y - self.size >= lo.y).map(move |(_, y)| (Point { x, y }, ax))
    }
}

impl ParameterSet {
    /// Altium's Differential Pair directive, drawn as a pair of lines that swell apart.
    pub fn is_diff_pair(&self) -> bool {
        diff_pair_name(&self.name)
    }

    /// The type of the parameter called `name`, String unless one is set.
    pub fn type_of(&self, name: &str) -> ParamType {
        self.types.iter().find(|t| t.0.eq_ignore_ascii_case(name)).map_or(ParamType::String, |t| *t.1)
    }

    /// Give the parameter called `name` a type.
    pub fn set_type(&mut self, name: &str, to: ParamType) {
        self.types.retain(|n, _| !n.eq_ignore_ascii_case(name));
        if to != ParamType::String {
            self.types.insert(name.to_string(), to);
        }
    }

    /// Forget what is kept about parameters that are gone.
    pub fn tidy(&mut self) {
        let ParameterSet { params, hidden, types, .. } = self;
        hidden.retain(|h| params.iter().any(|q| &q.name == h));
        types.retain(|n, _| params.iter().any(|q| q.name.eq_ignore_ascii_case(n)));
    }
}

/// What the value of a parameter is, as Altium has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParamType {
    #[default]
    String,
    Boolean,
    Integer,
    Float,
}

impl ParamType {
    /// Whether `value` can be read as this type.
    pub fn fits(self, value: &str) -> bool {
        let value = value.trim();
        match self {
            ParamType::String => true,
            ParamType::Boolean => ["true", "false"].iter().any(|b| value.eq_ignore_ascii_case(b)),
            ParamType::Integer => value.parse::<i64>().is_ok(),
            ParamType::Float => value.parse::<f64>().is_ok_and(f64::is_finite),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ParameterSet {
    /// The tip that touches a wire.
    pub at: Point,
    pub angle: f64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub params: Vec<Param>,
    /// Names of the parameters Altium keeps off the printed page (its Hidden switch).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden: Vec<String>,
    /// The parameters that are not a String, by name.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub types: std::collections::BTreeMap<String, ParamType>,
}

impl Shape {
    /// The box the shape covers (a text's anchor point only).
    pub fn bbox(&self) -> coppercraft_geom::Rect {
        match self {
            Shape::Line { a, b, .. } | Shape::Rect { a, b, .. } | Shape::RoundRect { a, b, .. } => coppercraft_geom::Rect::new(*a, *b),
            Shape::Polyline { points, .. } | Shape::Polygon { points, .. } | Shape::Bezier { points, .. } => points.iter().copied().collect(),
            Shape::Arc { arc, .. } => arc.bbox(),
            Shape::Ellipse { centre, radius, .. } => coppercraft_geom::Rect::new(*centre - *radius, *centre + *radius),
            Shape::Text(t) => coppercraft_geom::Rect::new(t.at, t.at),
        }
    }

    /// Move every point through `f` and turn angled parts by `turn` degrees (a quarter turn swaps
    /// an ellipse's radii).
    pub fn map(&mut self, f: &dyn Fn(Point) -> Point, turn: f64) {
        let across = (turn.rem_euclid(180.0) - 90.0).abs() < 1e-9;
        let swap = |r: &mut Point| if across { *r = coppercraft_geom::pt(r.y, r.x) };
        match self {
            Shape::Line { a, b, .. } | Shape::Rect { a, b, .. } => (*a, *b) = (f(*a), f(*b)),
            Shape::RoundRect { a, b, radius, .. } => {
                (*a, *b) = (f(*a), f(*b));
                swap(radius);
            }
            Shape::Polyline { points, .. } | Shape::Polygon { points, .. } | Shape::Bezier { points, .. } => points.iter_mut().for_each(|p| *p = f(*p)),
            Shape::Arc { arc, .. } => {
                arc.centre = f(arc.centre);
                arc.start = (arc.start + turn).rem_euclid(360.0);
            }
            Shape::Ellipse { centre, radius, .. } => {
                *centre = f(*centre);
                swap(radius);
            }
            Shape::Text(t) => (t.at, t.angle) = (f(t.at), (t.angle + turn).rem_euclid(360.0)),
        }
    }
}

/// The outline of a rounded rectangle between corners `a` and `b`, corner radii `r`.
pub fn round_rect(a: Point, b: Point, r: Point) -> Vec<Point> {
    let (lo, hi) = (coppercraft_geom::pt(a.x.min(b.x), a.y.min(b.y)), coppercraft_geom::pt(a.x.max(b.x), a.y.max(b.y)));
    let (rx, ry) = (r.x.clamp(0, (hi.x - lo.x) / 2), r.y.clamp(0, (hi.y - lo.y) / 2));
    let mut out = vec![];
    for (c, start) in [(coppercraft_geom::pt(hi.x - rx, hi.y - ry), 0.0), (coppercraft_geom::pt(lo.x + rx, hi.y - ry), 90.0), (coppercraft_geom::pt(lo.x + rx, lo.y + ry), 180.0), (coppercraft_geom::pt(hi.x - rx, lo.y + ry), 270.0)] {
        for i in 0..=8 {
            let t = (start + f64::from(i) * 90.0 / 8.0_f64).to_radians();
            out.push(c + coppercraft_geom::pt((rx as f64 * t.cos()).round() as i64, (ry as f64 * t.sin()).round() as i64));
        }
    }
    out
}

/// A Bezier drawn as a polyline: points come as start, two controls, end, two controls, end...
/// Anything else is drawn through its points.
pub fn bezier(points: &[Point]) -> Vec<Point> {
    if points.len() < 4 || !(points.len() - 1).is_multiple_of(3) {
        return points.to_vec();
    }
    let mut out = vec![points[0]];
    for seg in points.windows(4).step_by(3) {
        let [p0, p1, p2, p3] = [seg[0], seg[1], seg[2], seg[3]].map(|p| (p.x as f64, p.y as f64));
        for i in 1..=16 {
            let t = f64::from(i) / 16.0;
            let u = 1.0 - t;
            let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
            let x = w[0] * p0.0 + w[1] * p1.0 + w[2] * p2.0 + w[3] * p3.0;
            let y = w[0] * p0.1 + w[1] * p1.1 + w[2] * p2.1 + w[3] * p3.1;
            out.push(coppercraft_geom::pt(x.round() as i64, y.round() as i64));
        }
    }
    out
}

/// The lines a text frame shows: its text word-wrapped to `width` for text `size` high
/// (an average letter is 0.6 of the height wide). Blank lines stay.
pub fn wrap_text(text: &str, size: i64, width: i64) -> Vec<String> {
    let per = ((width as f64) / (size.max(1) as f64 * 0.6)).floor().max(1.0) as i64;
    wrap_by(text, per, |s| s.chars().count() as i64)
}

/// `text` word-wrapped so no line is wider than `width` as `measure` measures it (a single word
/// wider than that gets a line of its own). Blank lines stay.
pub fn wrap_by(text: &str, width: i64, measure: impl Fn(&str) -> i64) -> Vec<String> {
    let mut out = vec![];
    for para in text.split('\n') {
        let mut line = String::new();
        for word in para.split_whitespace() {
            if !line.is_empty() && measure(&format!("{line} {word}")) > width {
                out.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
        out.push(line);
    }
    out
}

/// The ids of the items wholly inside a compile mask on `sheet`, which the netlist and ERC skip.
pub fn masked(sheet: &Sheet) -> std::collections::HashSet<Id> {
    let masks: Vec<coppercraft_geom::Rect> = sheet.items.iter().filter_map(|i| if let Kind::CompileMask { a, b } = i.kind { Some(coppercraft_geom::Rect::new(a, b)) } else { None }).collect();
    if masks.is_empty() {
        return Default::default();
    }
    let inside = |pts: &[Point]| !pts.is_empty() && masks.iter().any(|m| pts.iter().all(|&p| m.contains(p)));
    sheet
        .items
        .iter()
        .filter(|i| match &i.kind {
            Kind::Component(c) => {
                let mut pts: Vec<Point> = c.symbol.pins.iter().map(|p| c.placement.apply(p.hot())).collect();
                pts.push(c.placement.at);
                inside(&pts)
            }
            Kind::Wire { points, .. } | Kind::Bus { points, .. } | Kind::SignalHarness { points, .. } => inside(points),
            Kind::BusEntry { a, b } => inside(&[*a, *b]),
            Kind::Junction { at } | Kind::NoErc { at, .. } => inside(&[*at]),
            Kind::NetLabel(l) => inside(&[l.at]),
            Kind::PowerPort(p) => inside(&[p.at]),
            Kind::Port(p) => inside(&[p.at]),
            Kind::ParameterSet(p) => inside(&[p.at]),
            Kind::SheetSymbol(x) => inside(&[x.at, coppercraft_geom::pt(x.at.x + x.size.x, x.at.y - x.size.y)]),
            Kind::HarnessConnector(x) => inside(&[x.at, coppercraft_geom::pt(x.at.x + x.size.x, x.at.y - x.size.y)]),
            Kind::Text(_) | Kind::Shape(_) | Kind::TextFrame(_) | Kind::CompileMask { .. } | Kind::Blanket(_) | Kind::Image(_) => false,
        })
        .map(|i| i.id)
        .collect()
}

/// A box that ends a signal harness and fans it out into named entries (Altium's Harness Connector).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HarnessConnector {
    /// Top-left corner, like a sheet symbol.
    pub at: Point,
    pub size: Point,
    /// The harness type it carries ([`HarnessType::name`]), e.g. "SPI".
    pub type_name: String,
    /// The side the signal harness leaves from; the entries sit on the opposite side.
    pub side: Side,
    pub entries: Vec<HarnessEntry>,
    /// Where the harness leaves the exit edge: the distance from its top (left/right exits) or
    /// its left end (top/bottom exits). None is the middle of the edge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HarnessEntry {
    /// The signal's name; it joins the same-named entry on the connectors the harness joins.
    pub name: String,
    /// Distance from the connector's top (left/right entries) or left edge (top/bottom).
    pub offset: i64,
}

/// A named bundle of signals, e.g. SPI = SCK, MOSI, MISO, CS.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct HarnessType {
    pub name: String,
    pub signals: Vec<String>,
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
    /// Which parameters draw on the sheet and where (Altium's visible parameters). None is the
    /// automatic layout: designator above, comment below. With a list, exactly those draw.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shown: Option<Vec<crate::params::ParamText>>,
    /// Altium's part Type and the lock on its position.
    #[serde(default, skip_serializing_if = "PartAttrs::is_default")]
    pub attrs: PartAttrs,
}

/// What kind of part a component is, as Altium's component Type: it decides how the BOM and the
/// board treat it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PartType {
    #[default]
    Standard,
    Mechanical,
    Graphical,
    /// A net tie that is also a line in the BOM (Altium: Net Tie (in BOM)).
    NetTieInBom,
    NetTie,
    StandardNoBom,
    Jumper,
}

impl PartType {
    pub const ALL: [PartType; 7] = [PartType::Standard, PartType::Mechanical, PartType::Graphical, PartType::NetTieInBom, PartType::NetTie, PartType::StandardNoBom, PartType::Jumper];

    /// Is a part of this type listed in the BOM? Altium leaves out Graphical, Net Tie and
    /// Standard (No BOM) parts, and lists Mechanical ones (a heatsink is bought, though it has
    /// no pads).
    pub fn in_bom(self) -> bool {
        !matches!(self, PartType::Graphical | PartType::NetTie | PartType::StandardNoBom)
    }

    /// Does Update PCB put a part of this type on the board? Not Graphical and Mechanical ones,
    /// which Altium too adds to neither side; one already on the board stays there.
    pub fn on_board(self) -> bool {
        !matches!(self, PartType::Graphical | PartType::Mechanical)
    }

    /// Does the part join the nets on its pads on purpose? The board check then lets the copper
    /// inside its footprint touch across those nets.
    pub fn is_net_tie(self) -> bool {
        matches!(self, PartType::NetTie | PartType::NetTieInBom)
    }

    /// The type whose name is `text`, as the Properties panel spells it (case and spacing free).
    pub fn named(text: &str) -> Option<PartType> {
        let plain = |t: &str| t.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase();
        PartType::ALL.into_iter().find(|t| plain(t.label()) == plain(text))
    }

    pub fn label(self) -> &'static str {
        match self {
            PartType::Standard => "Standard",
            PartType::Mechanical => "Mechanical",
            PartType::Graphical => "Graphical",
            PartType::NetTieInBom => "Net Tie (in BOM)",
            PartType::NetTie => "Net Tie",
            PartType::StandardNoBom => "Standard (No BOM)",
            PartType::Jumper => "Jumper",
        }
    }
}

/// The Properties-panel attributes of a placed component that do not draw: its Type, whether
/// its position is locked against moves, and its Design Item ID.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PartAttrs {
    #[serde(default)]
    pub kind: PartType,
    #[serde(default)]
    pub locked: bool,
    /// Altium's Design Item ID: the part's id in its source library. Empty means it is the
    /// library reference.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub design_item_id: String,
    /// What the part is in the other channels of a sheet used more than once, where each use has
    /// its own designator, as in KiCad: by the key of the part there (the sheet symbols above it
    /// and the part, by item id, as `12/40/7`). Without an entry a channel's part is named after the
    /// drawn one.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub channels: std::collections::BTreeMap<String, ChannelPart>,
}

/// A part in one channel of a repeated sheet.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ChannelPart {
    pub designator: String,
    /// Which part of a multi-part component it is there, from 1.
    pub part: u32,
}

impl Component {
    /// The Design Item ID: the one set on the part, else its library reference.
    pub fn design_item_id(&self) -> &str {
        if self.attrs.design_item_id.is_empty() { &self.lib_ref } else { &self.attrs.design_item_id }
    }
}

impl PartAttrs {
    pub fn is_default(&self) -> bool {
        *self == PartAttrs::default()
    }
}

/// A symbol drawn in its own frame: pins and graphics before the component's placement.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Symbol {
    pub pins: Vec<Pin>,
    pub shapes: Vec<Shape>,
    /// How each shape was drawn, by position in `shapes`; shapes past the end (or all of them,
    /// when empty) are drawn in the symbol colours.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub styles: Vec<Style>,
    /// The pins of Altium's other display modes, kept only when the modes do not agree.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modes: Option<DisplayModes>,
}

/// The pin numbers of a symbol's display modes: 0 is Normal, 1 is Alternate 1 and so on. The pins
/// of the mode that is shown are the symbol's own.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct DisplayModes {
    pub shown: u32,
    /// Each other mode and its pins, in order. Pairs, not a map: a sheet item cannot be read back
    /// with numbers as keys.
    pub others: Vec<(u32, Vec<String>)>,
}

impl Symbol {
    /// The style of shape `i`.
    pub fn style(&self, i: usize) -> Style {
        self.styles.get(i).copied().unwrap_or_default()
    }

    /// Remove shape `i`, and its style.
    pub fn remove_shape(&mut self, i: usize) -> Shape {
        if i < self.styles.len() {
            self.styles.remove(i);
        }
        self.shapes.remove(i)
    }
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
    /// Altium's per-pin switches for printing the number and the name beside the pin.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hide_number: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hide_name: bool,
    /// Which part of a multi-part symbol; 0 means every part.
    pub part: u32,
    /// Altium's custom font sizes for this pin's number and name; 0 is the sheet's system font.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub number_size: i64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub name_size: i64,
    /// Altium's "Connect To" net of a hidden pin (its HiddenNetName parameter). None is no such
    /// setting, and the pin's own name is used. Altium keeps the text on a shown pin too, where it
    /// does nothing, so it is kept for export whatever `hidden` says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hidden_net: Option<String>,
    /// KiCad's "unconnected" pin: with KiCad's net rules it stays alone, whatever is drawn to it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_connect: bool,
    /// The name in the library of a KiCad pin that is set to another of its functions, whose name
    /// is then `name`. KiCad names nets by this one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own_name: Option<String>,
}

impl Pin {
    /// The net a hidden pin joins by name: its Connect To net, else its own name. None for a
    /// shown pin and for a hidden pin with neither, which connects to nothing.
    pub fn power_net(&self) -> Option<&str> {
        if !self.hidden || self.no_connect {
            return None;
        }
        Some(self.hidden_net.as_deref().unwrap_or(&self.name)).filter(|n| !n.is_empty())
    }
    /// How high its name is drawn: its own size, else that of `font`, the sheet's system font.
    pub fn name_height(&self, font: &Font) -> i64 {
        if self.name_size > 0 { self.name_size } else { font.height() }
    }
    /// How high its number is drawn, as [`Self::name_height`].
    pub fn number_height(&self, font: &Font) -> i64 {
        if self.number_size > 0 { self.number_size } else { font.height() }
    }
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
    /// The output of a supply (a regulator's VOUT): it sources a power net.
    PowerOutput,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Label {
    pub at: Point,
    pub text: String,
    pub angle: f64,
    /// Text height; 0 is the default ([`TEXT_H`]).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub size: i64,
    /// The font: `Stroke` is the schematic's default look, or a bundled TrueType family.
    #[serde(default, skip_serializing_if = "crate::pcb::TextFont::is_default")]
    pub font: crate::pcb::TextFont,
    /// Which point of the text sits on `at` (Altium's Justification).
    #[serde(default, skip_serializing_if = "is_bottom_left")]
    pub justify: Justify,
}

pub(crate) fn is_bottom_left(j: &Justify) -> bool {
    *j == Justify::BottomLeft
}

impl Label {
    /// The height the label's text is drawn at.
    pub fn height(&self) -> i64 {
        if self.size > 0 { self.size } else { TEXT_H }
    }

    /// How the text is drawn so it always reads left to right or bottom to top, as in Altium:
    /// the angle it is drawn at (0 or 90) and its anchor as fractions of its width and height.
    /// A label turned 180 (or 270) keeps its anchor point and runs to the left (or down)
    /// from it, so a label on a left-facing pin stays clear of the part.
    pub fn readable(&self) -> (f64, (f64, f64)) {
        let a = self.angle.rem_euclid(360.0);
        let (x, y) = justify_anchor(self.justify);
        if (a - 180.0).abs() < 1.0 {
            (0.0, (1.0 - x, y))
        } else if (a - 270.0).abs() < 1.0 {
            (90.0, (1.0 - x, y))
        } else {
            (a, (x, y))
        }
    }

    /// Where the bottom of the text's line box (descenders included) sits. A TrueType face
    /// stands it on the connection point, as Altium does (imported labels are these). The
    /// default stroke font lifts it just over half a wire's width, so that underscores, which
    /// reach the bottom of the box, stay clear of the wire. The canvas and the PDF both place
    /// labels from here and from [`Self::baseline`]. Text justified by its middle or top is
    /// centred on, or hangs from, the point itself.
    pub fn box_bottom(&self) -> Point {
        if self.readable().1.1 > 0.0 {
            return self.at;
        }
        let gap = if self.font.is_stroke() { 190_500 } else { 0 };
        self.at + Point { x: 0, y: gap }.rotated(self.readable().0)
    }

    /// Where the text's baseline sits, a descent above [`Self::box_bottom`].
    pub fn baseline(&self) -> Point {
        if self.readable().1.1 > 0.0 {
            return self.at;
        }
        let (angle, anchor) = self.readable();
        text_baseline(self.box_bottom(), anchor, self.height(), angle)
    }

    /// The box the label's text covers, down to its connection point.
    pub fn rect(&self) -> coppercraft_geom::Rect {
        let (angle, anchor) = self.readable();
        let mut r = text_rect(&parse_overbar(&self.text).0, self.baseline(), anchor, self.height(), angle);
        r.add(self.at);
        r
    }
}

fn is_zero(v: &i64) -> bool {
    *v == 0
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
    GostArrow,
    GostPowerGround,
    GostEarth,
    GostBar,
}

impl PowerStyle {
    /// Every style in the order Altium's SchDoc STYLE number counts them.
    pub const ALL: [PowerStyle; 11] = [
        PowerStyle::Circle,
        PowerStyle::Arrow,
        PowerStyle::Bar,
        PowerStyle::Wave,
        PowerStyle::PowerGround,
        PowerStyle::SignalGround,
        PowerStyle::Earth,
        PowerStyle::GostArrow,
        PowerStyle::GostPowerGround,
        PowerStyle::GostEarth,
        PowerStyle::GostBar,
    ];

    /// The name the Style dropdown shows.
    pub fn label(self) -> &'static str {
        match self {
            PowerStyle::Circle => "Circle",
            PowerStyle::Arrow => "Arrow",
            PowerStyle::Bar => "Bar",
            PowerStyle::Wave => "Wave",
            PowerStyle::PowerGround => "Power Ground",
            PowerStyle::SignalGround => "Signal Ground",
            PowerStyle::Earth => "Earth",
            PowerStyle::GostArrow => "GOST Arrow",
            PowerStyle::GostPowerGround => "GOST Power Ground",
            PowerStyle::GostEarth => "GOST Earth",
            PowerStyle::GostBar => "GOST Bar",
        }
    }

    /// The `style` value commands and files use.
    pub fn key(self) -> &'static str {
        match self {
            PowerStyle::Circle => "circle",
            PowerStyle::Arrow => "arrow",
            PowerStyle::Bar => "bar",
            PowerStyle::Wave => "wave",
            PowerStyle::PowerGround => "power_ground",
            PowerStyle::SignalGround => "signal_ground",
            PowerStyle::Earth => "earth",
            PowerStyle::GostArrow => "gost_arrow",
            PowerStyle::GostPowerGround => "gost_power_ground",
            PowerStyle::GostEarth => "gost_earth",
            PowerStyle::GostBar => "gost_bar",
        }
    }

    /// Whether the symbol hangs below its connection point (a ground) rather than standing above it.
    pub fn is_ground(self) -> bool {
        matches!(self, PowerStyle::PowerGround | PowerStyle::SignalGround | PowerStyle::Earth | PowerStyle::GostPowerGround | PowerStyle::GostEarth)
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct PowerPort {
    pub at: Point,
    pub net: String,
    pub style: PowerStyle,
    pub angle: f64,
    pub show_net: bool,
    /// Where the net name sits, as a move from its usual spot (`sch.labels.tidy` sets it).
    #[serde(default, skip_serializing_if = "label_unmoved")]
    pub label: Point,
    /// The font of its text.
    #[serde(default, skip_serializing_if = "Font::is_default")]
    pub font: Font,
}

fn label_unmoved(p: &Point) -> bool {
    *p == Point::ZERO
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PortIo {
    #[default]
    Unspecified,
    Output,
    Input,
    Bidirectional,
    /// An off sheet connector: joins the same-named connector on every other sheet, even in a hierarchical design.
    OffSheet,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Port {
    pub at: Point,
    pub name: String,
    pub io: PortIo,
    pub width: i64,
    pub height: i64,
    /// Horizontal ports connect at either end; vertical ones at top or bottom.
    pub vertical: bool,
    /// The font of its text.
    #[serde(default, skip_serializing_if = "Font::is_default")]
    pub font: Font,
    /// Which ends are pointed. Automatic follows the I/O type.
    #[serde(default, skip_serializing_if = "PortStyle::is_auto")]
    pub style: PortStyle,
    /// Where the name sits inside the box.
    #[serde(default, skip_serializing_if = "PortAlign::is_center")]
    pub align: PortAlign,
    /// The name's colour, 0xRRGGBB; `None` is the usual one. The border and fill colours are the
    /// item's [`Style`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_color: Option<u32>,
}

/// The ends of a port or off sheet connector that are drawn as arrow points (Altium's port Style).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PortStyle {
    /// Input points right, output points left, bidirectional both, an off sheet connector right, unspecified none.
    #[default]
    Auto,
    None,
    Left,
    Right,
    LeftRight,
}

impl PortStyle {
    pub fn is_auto(&self) -> bool {
        *self == PortStyle::Auto
    }
}

/// Where a port's name sits inside its box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PortAlign {
    Left,
    #[default]
    Center,
    Right,
}

impl PortAlign {
    pub fn is_center(&self) -> bool {
        *self == PortAlign::Center
    }
}

impl PortAlign {
    /// Altium's ALIGNMENT value: 0 Center, 1 Left, 2 Right (a record without one is Center).
    pub fn from_code(n: i64) -> Self {
        match n {
            1 => Self::Left,
            2 => Self::Right,
            _ => Self::Center,
        }
    }

    pub fn code(self) -> i64 {
        match self {
            Self::Center => 0,
            Self::Left => 1,
            Self::Right => 2,
        }
    }
}

impl Port {
    /// A port just long enough for its name (about 70 mil a character at the 100 mil text size, plus
    /// the ends), at least 400 mil, rounded up to 100 mil so its far end lands on the grid.
    pub fn fit_width(name: &str) -> i64 {
        ((parse_overbar(name).0.chars().count() as i64 * 70 + 299) / 100 * 100).max(400) * 25_400
    }

    /// Altium's port STYLE value: 0 none, 1 point left, 2 point right, 3 both, plus 4 for a vertical port.
    pub fn style_code(&self) -> i64 {
        let (l, r) = self.points();
        l as i64 | (r as i64) << 1 | if self.vertical { 4 } else { 0 }
    }

    /// The style with Automatic resolved from the I/O type: (point at the left end, point at the right end).
    pub fn points(&self) -> (bool, bool) {
        match self.style {
            PortStyle::None => (false, false),
            PortStyle::Left => (true, false),
            PortStyle::Right => (false, true),
            PortStyle::LeftRight => (true, true),
            PortStyle::Auto => match self.io {
                PortIo::Input | PortIo::OffSheet => (false, true),
                PortIo::Output => (true, false),
                PortIo::Bidirectional => (true, true),
                PortIo::Unspecified => (false, false),
            },
        }
    }

    /// The outline in sheet coordinates: a box with the pointed ends the style asks for, and
    /// turned up for a vertical port.
    pub fn shape(&self) -> Vec<Point> {
        let (w, h) = (self.width, self.height / 2);
        let d = h.min(w / 2);
        let (l, r) = self.points();
        let mut v: Vec<(i64, i64)> = vec![];
        if l { v.extend([(0, 0), (d, h)]) } else { v.extend([(0, h)]) }
        if r { v.extend([(w - d, h), (w, 0), (w - d, -h)]) } else { v.extend([(w, h), (w, -h)]) }
        if l { v.push((d, -h)) } else { v.push((0, -h)) }
        v.into_iter().map(|(x, y)| self.at + if self.vertical { Point { x: -y, y: x } } else { Point { x, y } }).collect()
    }

    /// Where the name is drawn: its anchor point, the angle and the horizontal anchor (0 left, 1 right).
    pub fn text_place(&self, gap: i64) -> (Point, f64, f64) {
        let d = (self.height / 2).min(self.width / 2);
        let (l, r) = self.points();
        let (x, anchor) = match self.align {
            PortAlign::Left => (gap + if l { d } else { 0 }, 0.0),
            PortAlign::Center => (self.width / 2, 0.5),
            PortAlign::Right => (self.width - gap - if r { d } else { 0 }, 1.0),
        };
        let at = self.at + if self.vertical { Point { x: 0, y: x } } else { Point { x, y: 0 } };
        (at, if self.vertical { 90.0 } else { 0.0 }, anchor)
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct SheetSymbol {
    /// Top-left corner, as Altium places them.
    pub at: Point,
    pub size: Point,
    pub name: String,
    pub file: String,
    pub entries: Vec<SheetEntry>,
    /// The fonts of its name and file name.
    #[serde(default, skip_serializing_if = "Font::is_default")]
    pub name_font: Font,
    #[serde(default, skip_serializing_if = "Font::is_default")]
    pub file_font: Font,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    #[default]
    Left,
    Right,
    Top,
    Bottom,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct SheetEntry {
    pub name: String,
    pub side: Side,
    /// Distance from the symbol's top (left/right sides) or left edge (top/bottom).
    pub offset: i64,
    pub io: PortIo,
    /// The font of its text.
    #[serde(default, skip_serializing_if = "Font::is_default")]
    pub font: Font,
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
    /// The font: `Stroke` is the schematic's default look, or a bundled TrueType family.
    #[serde(default, skip_serializing_if = "crate::pcb::TextFont::is_default")]
    pub font: crate::pcb::TextFont,
}

impl Text {
    /// Where its letters go, for [`label_rect`].
    pub fn place(&self) -> LabelPlace {
        LabelPlace { text: self.text.clone(), at: self.at, anchor: justify_anchor(self.justify), size: text_height(self.size), angle: self.angle, flipped: false }
    }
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

/// Split a net or pin name into plain text and overbar ranges, as fractions of its letters. A
/// leading `~` overbars the whole name (`~RESET`), `~{WR}` a part (`A~{B}C`). Altium's forms bar a
/// letter at a time: a backslash after each (`E\N\`), or a slash before each from the start of the
/// name (`/E/N`, at least two, so `/RESET`, `I/O` and `A/B/C` are plain names).
pub fn parse_overbar(name: &str) -> (String, Vec<(f64, f64)>) {
    let mut text = String::new();
    let mut ranges: Vec<(usize, usize)> = vec![];
    if !name.starts_with('/') && !name.contains(['~', '\\']) {
        return (name.into(), vec![]);
    }
    let cs: Vec<char> = name.chars().collect();
    let slashed = cs.chunks_exact(2).take_while(|p| p[0] == '/' && !p[1].is_whitespace() && !matches!(p[1], '/' | '\\' | '~')).count();
    let mut i = 0;
    if slashed >= 2 {
        text.extend(cs[..slashed * 2].iter().skip(1).step_by(2));
        ranges.push((0, slashed));
        i = slashed * 2;
    }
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
        } else if cs.get(i + 1) == Some(&'\\') {
            // Altium's own form: a backslash after each barred character (`E\N\`).
            let start = text.chars().count();
            text.push(cs[i]);
            match ranges.last_mut() {
                Some(last) if last.1 == start => last.1 += 1,
                _ => ranges.push((start, start + 1)),
            }
            i += 2;
        } else {
            text.push(cs[i]);
            i += 1;
        }
    }
    let n = text.chars().count().max(1) as f64;
    (text, ranges.into_iter().map(|(a, b)| (a as f64 / n, b as f64 / n)).collect())
}

/// Whether the symbol has a body outline to write pin names inside: a rectangle, or a closed
/// outline (polygon, closed polyline or a loop of lines, like an op-amp's triangle) at least
/// 300 mil across both ways, so a diode's or transistor's small arrows do not count.
pub fn has_body(symbol: &Symbol) -> bool {
    const BIG: i64 = 300 * 25_400;
    let big = |pts: &[Point]| {
        let (xs, ys) = (pts.iter().map(|p| p.x), pts.iter().map(|p| p.y));
        let w = xs.clone().max().unwrap_or(0) - xs.min().unwrap_or(0);
        let h = ys.clone().max().unwrap_or(0) - ys.min().unwrap_or(0);
        w >= BIG && h >= BIG
    };
    let mut segs: Vec<(Point, Point)> = vec![];
    for s in &symbol.shapes {
        match s {
            Shape::Rect { .. } | Shape::RoundRect { .. } => return true,
            Shape::Polygon { points, .. } if points.len() >= 3 && big(points) => return true,
            Shape::Polyline { points, .. } if points.len() >= 4 && points.first() == points.last() && big(points) => return true,
            Shape::Polyline { points, .. } => segs.extend(points.windows(2).map(|w| (w[0], w[1]))),
            Shape::Line { a, b, .. } => segs.push((*a, *b)),
            _ => {}
        }
    }
    // Lines that close a loop: drop segments with a loose end until none are left to drop.
    loop {
        let degree = |p: Point| segs.iter().filter(|(a, b)| *a == p || *b == p).count();
        let before = segs.len();
        let keep: Vec<bool> = segs.iter().map(|(a, b)| degree(*a) >= 2 && degree(*b) >= 2).collect();
        let mut k = keep.into_iter();
        segs.retain(|_| k.next().unwrap_or(false));
        if segs.len() == before {
            break;
        }
    }
    let pts: Vec<Point> = segs.iter().flat_map(|(a, b)| [*a, *b]).collect();
    segs.len() >= 3 && big(&pts)
}

/// The label for `pin` placed with `pl`, or None when the name adds nothing (empty, the same as
/// the number) or the symbol has no body to put it in.
pub fn pin_label(symbol: &Symbol, pin: &Pin, pl: &crate::geom::Placement) -> Option<PinLabel> {
    pin_name_label(pin, pl).filter(|_| has_body(symbol))
}

/// [`pin_label`] whether or not the symbol has a body yet, as the symbol editor shows it.
pub fn pin_name_label(pin: &Pin, pl: &crate::geom::Placement) -> Option<PinLabel> {
    if pin.hidden || pin.hide_name || pin.name.is_empty() || (pin.name == pin.number && !pin.hide_number) || pin.name == "~" || pin.name == "*" {
        return None;
    }
    let (body, hot) = (pl.apply(pin.at), pl.apply(pin.hot()));
    let (dx, dy) = (body.x - hot.x, body.y - hot.y);
    // 70 mil inside the body, as Altium prints it.
    let gap = 1_778_000;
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
mod overbar_tests {
    use super::*;

    #[test]
    fn a_slash_or_backslash_with_each_letter_overbars_it() {
        let fault = ("FAULT_NOTFAULT".to_string(), vec![(0.0, 5.0 / 14.0)]);
        for name in ["/F/A/U/L/T_NOTFAULT", "F\\A\\U\\L\\T\\_NOTFAULT", "~{FAULT}_NOTFAULT"] {
            assert_eq!(parse_overbar(name), fault, "{name}");
        }
        assert_eq!(parse_overbar("/C/S"), ("CS".into(), vec![(0.0, 1.0)]));
        for name in ["I/O", "R/W", "PA5/SPI1_SCK", "/RESET", "A/B/C", "/", "//", "", "~", "/CPU/SDA"] {
            assert_eq!(parse_overbar(name), (name.to_string(), vec![]), "{name}");
        }
    }

    #[test]
    fn overbar_markup_takes_no_room() {
        let label = |text: &str| Label { at: Point::ZERO, text: text.into(), angle: 0.0, size: 0, justify: Justify::BottomLeft, font: Default::default() };
        let power = |net: &str| Sheet { items: vec![Item { id: Id(1), origin: None, style: Default::default(), kind: Kind::PowerPort(PowerPort { net: net.into(), show_net: true, ..Default::default() }) }.into()], ..Default::default() };
        for name in ["/F/A/U/L/T", "F\\A\\U\\L\\T\\", "~{FAULT}", "~FAULT"] {
            assert_eq!(label(name).rect(), label("FAULT").rect(), "{name}");
            assert_eq!(sheet_texts(&power(name))[0].rect, sheet_texts(&power("FAULT"))[0].rect, "{name}");
            assert_eq!(Port::fit_width(name), Port::fit_width("FAULT"), "{name}");
        }
    }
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
        assert_eq!(parse_overbar("E\\N\\"), ("EN".into(), vec![(0.0, 1.0)]));
    }

    #[test]
    fn a_name_equal_to_a_hidden_number_is_still_printed() {
        let pin = Pin { number: "2".into(), name: "2".into(), at: Point::ZERO, length: 2_540_000, angle: 180.0, electrical: PinType::Passive, hidden: false, hide_number: true, hide_name: false, part: 0, number_size: 0, name_size: 0, hidden_net: None, no_connect: false, own_name: None };
        let s = Symbol { pins: vec![pin.clone()], shapes: vec![Shape::Rect { a: Point::ZERO, b: Point { x: 7_620_000, y: 7_620_000 }, width: 0, filled: false }], ..Default::default() };
        let pl = crate::geom::Placement::default();
        assert_eq!(pin_label(&s, &pin, &pl).map(|l| l.text), Some("2".into()));
        assert!(pin_label(&s, &Pin { hide_number: false, ..pin }, &pl).is_none());
    }

    #[test]
    fn a_text_frame_lower_than_its_text_still_prints_one_line() {
        let f = TextFrame { a: Point::ZERO, b: Point { x: 10_000_000, y: 2_000_000 }, text: "NF".into(), size: 3_500_000, border: false, fill: false, note: false, author: String::new(), font: Default::default(), color: None, style: FrameStyle { align: FrameAlign::Centre, ..Default::default() } };
        let at: Vec<_> = f.line_places(3).collect();
        assert_eq!((at.len(), at[0].0.x, at[0].1), (1, 5_000_000, 0.5));
    }

    #[test]
    fn a_triangle_body_gets_pin_names_but_small_arrows_do_not() {
        let mil = |x: i64, y: i64| Point { x: x * 25_400, y: y * 25_400 };
        let line = |a, b| Shape::Line { a, b, width: 254_000 };
        let pin = Pin { number: "3".into(), name: "IN+".into(), at: mil(-200, 100), length: 200 * 25_400, angle: 180.0, electrical: PinType::Input, hidden: false, hide_number: false, hide_name: false, part: 0, number_size: 0, name_size: 0, hidden_net: None, no_connect: false, own_name: None };
        let mut s = Symbol { pins: vec![pin.clone()], ..Default::default() };
        s.shapes = vec![line(mil(-200, 300), mil(-200, -300)), line(mil(-200, -300), mil(300, 0)), line(mil(300, 0), mil(-200, 300))];
        let l = pin_label(&s, &pin, &crate::geom::Placement::default()).expect("op-amp triangle of lines is a body");
        assert_eq!(l.text, "IN+");
        assert!(l.at.x > pin.at.x, "inside the body");
        // An open pair of lines is not a body, nor is a small filled arrow. The symbol editor
        // shows the name all the same.
        s.shapes.pop();
        assert_eq!(pin_name_label(&pin, &crate::geom::Placement::default()), Some(l));
        assert!(pin_label(&s, &pin, &crate::geom::Placement::default()).is_none());
        s.shapes = vec![Shape::Polygon { points: vec![mil(0, 0), mil(40, 20), mil(0, 40)], width: 0, filled: true }];
        assert!(!has_body(&s));
        s.shapes = vec![Shape::Polygon { points: vec![mil(-200, 300), mil(-200, -300), mil(300, 0)], width: 254_000, filled: false }];
        assert!(has_body(&s));

        // A pin whose name Altium keeps off the page gets no label.
        s.shapes = vec![line(mil(-200, 300), mil(-200, -300)), line(mil(-200, -300), mil(300, 0)), line(mil(300, 0), mil(-200, 300))];
        let quiet = Pin { hide_name: true, ..pin.clone() };
        assert!(pin_name_label(&quiet, &crate::geom::Placement::default()).is_none());
        assert!(pin_label(&s, &quiet, &crate::geom::Placement::default()).is_none());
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
    /// Text height and angle (upright: within -90..90 degrees).
    pub size: i64,
    pub angle: f64,
    /// Turned half round inside its box, as Altium keeps a part's text set at 180 degrees.
    pub flipped: bool,
}

/// Text of a symbol turned with its part, kept readable as Altium does: text that would read
/// upside down turns half a turn and keeps its anchor corner. Returns (angle, anchor).
pub fn upright(angle: f64, anchor: (f64, f64)) -> (f64, (f64, f64)) {
    let a = angle.rem_euclid(360.0);
    if a > 90.5 && a <= 270.5 { (a - 180.0, (1.0 - anchor.0, 1.0 - anchor.1)) } else { (a, anchor) }
}

pub fn label_offset(c: &Component, name: &str) -> Point {
    let v = crate::param(&c.params, name).and_then(|s| s.split_once(',')).and_then(|(x, y)| Some((x.trim().parse().ok()?, y.trim().parse().ok()?)));
    v.map_or(Point { x: 0, y: 0 }, |(x, y)| Point { x, y })
}

/// The extents of a placed component that text must stay clear of: body shapes, pins out to
/// their wire ends, and room for the pin numbers drawn above horizontal pins.
pub fn component_extent(c: &Component) -> coppercraft_geom::Rect {
    let mut r = coppercraft_geom::Rect::EMPTY;
    let f = |q: Point| c.placement.apply(q);
    for p in c.symbol.pins.iter().filter(|p| !p.hidden && (p.part == 0 || p.part == c.part)) {
        let (a, h) = (f(p.at), f(p.hot()));
        r.add(a);
        r.add(h);
        if a.y == h.y {
            r.add(Point { x: h.x, y: h.y + PIN_NUMBER_ROOM });
        }
    }
    r = r.union(body_box(c));
    if r.is_empty() { coppercraft_geom::Rect::new(c.placement.at, c.placement.at) } else { r }
}

/// Room for the pin number drawn beside a pin.
const PIN_NUMBER_ROOM: i64 = 1_900_000;

/// The box of a placed component's body: its drawn shapes, without the pins.
fn body_box(c: &Component) -> coppercraft_geom::Rect {
    let mut r = coppercraft_geom::Rect::EMPTY;
    for s in &c.symbol.shapes {
        let pts: Vec<Point> = match s {
            Shape::Line { a, b, .. } | Shape::Rect { a, b, .. } | Shape::RoundRect { a, b, .. } => vec![*a, *b],
            Shape::Polyline { points, .. } | Shape::Polygon { points, .. } | Shape::Bezier { points, .. } => points.clone(),
            Shape::Ellipse { centre, radius, .. } => vec![*centre - *radius, *centre + *radius],
            Shape::Arc { arc, .. } => { let b = arc.bbox(); vec![b.min, b.max] }
            Shape::Text(_) => continue,
        };
        for q in pts {
            r.add(c.placement.apply(q));
        }
    }
    r
}

/// What a placed component covers, piece by piece: its body, and each pin with its number. The
/// empty corners beside the pins of a chip are in none of them, so its name can stand there.
fn component_boxes(c: &Component) -> Vec<coppercraft_geom::Rect> {
    let extent = component_extent(c);
    let pins = c.symbol.pins.iter().filter(|p| !p.hidden && (p.part == 0 || p.part == c.part)).map(|p| {
        let (a, h) = (c.placement.apply(p.at), c.placement.apply(p.hot()));
        let mut r = coppercraft_geom::Rect::new(a, h);
        // Numbers stand above level pins and to the left of upright ones.
        r.add(if a.y == h.y { Point { x: h.x, y: h.y + PIN_NUMBER_ROOM } } else { Point { x: (h.x - PIN_NUMBER_ROOM).max(extent.min.x), y: h.y } });
        r
    });
    let boxes: Vec<_> = std::iter::once(body_box(c)).filter(|b| !b.is_empty()).chain(pins).collect();
    if boxes.is_empty() { vec![extent] } else { boxes }
}

/// Whether text covering `mine` lands on the body or a pin of `c`.
fn meets_component(c: &Component, mine: coppercraft_geom::Rect) -> bool {
    rects_meet(mine, shrink(component_extent(c), 100_000)) && component_boxes(c).into_iter().any(|b| rects_meet(mine, shrink(b, 100_000)))
}

/// Draw a connector on the symbol edge and position its name just inside the symbol,
/// clear of the connector outline.
pub struct EntryLook {
    outline: [Point; 6],
    corners: usize,
    pub text_at: Point,
    pub angle: f64,
    pub anchor: (f64, f64),
}

impl EntryLook {
    pub fn outline(&self) -> &[Point] {
        &self.outline[..self.corners]
    }
}

pub fn entry_look(ss: &SheetSymbol, e: &SheetEntry, text_h: i64) -> EntryLook {
    let (x, y) = (ss.at.x, ss.at.y);
    // Edge point, inward direction, and whether the name runs along y.
    let (edge, inward) = match e.side {
        Side::Left => (Point { x, y: y - e.offset }, (1, 0)),
        Side::Right => (Point { x: x + ss.size.x, y: y - e.offset }, (-1, 0)),
        Side::Top => (Point { x: x + e.offset, y }, (0, -1)),
        Side::Bottom => (Point { x: x + e.offset, y: y - ss.size.y }, (0, 1)),
    };
    let len = (text_h * 4 / 5).max(1_270_000);
    let half = (text_h / 4).max(381_000);
    let along = |l: i64, s: i64| Point { x: edge.x + inward.0 * l - inward.1 * s, y: edge.y + inward.1 * l + inward.0 * s };
    let pad = 762_000;
    let text_at = along(len + pad, 0);
    let (angle, anchor) = match e.side {
        Side::Left => (0.0, (0.0, 0.5)),
        Side::Right => (0.0, (1.0, 0.5)),
        Side::Top => (90.0, (1.0, 0.5)),
        Side::Bottom => (90.0, (0.0, 0.5)),
    };
    let tip = len / 3;
    let (profile, corners) = match e.io {
        PortIo::Input => ([(0, -half), (len - tip, -half), (len, 0), (len - tip, half), (0, half), (0, 0)], 5),
        PortIo::Output => ([(0, 0), (tip, -half), (len, -half), (len, half), (tip, half), (0, 0)], 5),
        PortIo::Bidirectional => ([(0, 0), (tip, -half), (len - tip, -half), (len, 0), (len - tip, half), (tip, half)], 6),
        PortIo::Unspecified | PortIo::OffSheet => ([(0, -half), (len, -half), (len, half), (0, half), (0, 0), (0, 0)], 4),
    };
    EntryLook { outline: profile.map(|(depth, across)| along(depth, across)), corners, text_at, angle, anchor }
}

/// The designator and the comment (Value) of a placed component, upright and clear of its body
/// and pins: above and below an IC, beside a small part standing on end. Dragged offsets apply.
pub fn component_labels(c: &Component) -> (LabelPlace, Option<LabelPlace>) {
    styled_labels(c, plain_labels(c), || {
        let bare = Component { shown: None, ..c.clone() };
        plain_labels(&bare)
    })
}

/// Lays the hand-set places, sizes and angles over `drawn`; `auto` is where autoposition would
/// put the text of an imported part.
fn styled_labels(c: &Component, drawn: (LabelPlace, Option<LabelPlace>), auto: impl Fn() -> (LabelPlace, Option<LabelPlace>)) -> (LabelPlace, Option<LabelPlace>) {
    use crate::part_text::{COMMENT_TEXT, DESIGNATOR_TEXT, styled};
    let d = if drawn.0.text.is_empty() { drawn.0 } else { styled(c, DESIGNATOR_TEXT, drawn.0, || Some(auto().0)) };
    (d, drawn.1.map(|k| styled(c, COMMENT_TEXT, k, || auto().1)))
}

fn plain_labels(c: &Component) -> (LabelPlace, Option<LabelPlace>) {
    let d = label_offset(c, DESIGNATOR_OFFSET);
    if let Some(shown) = &c.shown {
        let find = |n: &str, off: Point| shown.iter().find(|t| t.name.eq_ignore_ascii_case(n)).and_then(|t| crate::params::shown_label(c, t)).map(|mut l| {
            l.at = l.at + off;
            l
        });
        let designator = find("Designator", d).unwrap_or(LabelPlace { text: String::new(), at: c.placement.at, anchor: (0.0, 0.0), size: TEXT_H, angle: 0.0, flipped: false });
        return (designator, find("Comment", label_offset(c, COMMENT_OFFSET)));
    }
    let r = component_extent(c);
    let gap = 600_000;
    let beside = (c.placement.rotation.rem_euclid(180.0) - 90.0).abs() < 1.0 && c.symbol.pins.len() <= 3;
    let (dpos, danchor, cpos, canchor) = if beside {
        let at = Point { x: r.max.x + 1_270_000, y: r.centre().y };
        (at + SIDE_GAP, (0.0, 0.0), at - SIDE_GAP, (0.0, 1.0))
    } else {
        (Point { x: r.centre().x, y: r.max.y + gap }, (0.5, 0.0), Point { x: r.centre().x, y: r.min.y - gap }, (0.5, 1.0))
    };
    let k = label_offset(c, COMMENT_OFFSET);
    let designator = LabelPlace { text: part_designator(c), at: dpos + d, anchor: danchor, size: TEXT_H, angle: 0.0, flipped: false };
    let comment = crate::params::comment(c).filter(|v| !v.is_empty()).map(|v| LabelPlace { text: v, at: cpos + k, anchor: canchor, size: TEXT_H, angle: 0.0, flipped: false });
    (designator, comment)
}

/// What automatic part text keeps clear of on a sheet: part bodies and pins, their designators and
/// comments, wires, net labels, power ports and free text. Build it once per sheet and ask
/// [`LabelRoom::labels`] for each part.
pub struct LabelRoom {
    /// Each box with the address of the part it belongs to (0 for other objects, wires included),
    /// so a part's own boxes are skipped.
    boxes: coppercraft_geom::RectGrid,
}

/// 400 mil: a part, its text and a wire stub land in one or a few cells.
const SHEET_GRID_CELL: i64 = 10_160_000;

fn addr(c: &Component) -> usize {
    std::ptr::from_ref(c) as usize
}

impl LabelRoom {
    pub fn new(sheet: &Sheet) -> LabelRoom {
        let mut boxes = vec![];
        for i in &sheet.items {
            match &i.kind {
                Kind::Component(o) => {
                    boxes.push((addr(o), component_extent(o)));
                    let (d, v) = component_labels(o);
                    let shown = crate::params::component_params(o).into_iter().map(|x| x.1);
                    boxes.extend(std::iter::once(d).chain(v).chain(shown).filter(|l| !l.text.is_empty()).map(|l| (addr(o), label_rect(&l))));
                }
                Kind::Wire { points, .. } => boxes.extend(points.windows(2).map(|w| (0, seg_box(w[0], w[1])))),
                Kind::NetLabel(l) => boxes.push((0, l.rect())),
                Kind::PowerPort(pp) => {
                    let (at, anchor) = crate::sch_look::power_label(pp);
                    boxes.push((0, power_box(pp)));
                    if pp.show_net {
                        boxes.push((0, power_rect(pp, at, anchor)));
                    }
                }
                Kind::Port(p) => boxes.push((0, port_box(p))),
                Kind::NoErc { at, .. } => boxes.push((0, no_erc_box(*at))),
                Kind::Text(x) => boxes.push((0, label_rect(&x.place()))),
                _ => {}
            }
        }
        LabelRoom { boxes: coppercraft_geom::RectGrid::from_entries(SHEET_GRID_CELL, boxes) }
    }

    /// Whether `r` (a text box of `c`) keeps clear of the wires, the other parts and their text,
    /// and the labels and texts of the sheet.
    pub fn clear(&self, c: &Component, r: coppercraft_geom::Rect) -> bool {
        let (me, m) = (addr(c), shrink(r, 100_000));
        !self.boxes.any_candidate(m, |owner, bounds| owner != me && rects_meet(m, bounds))
    }

    /// [`component_labels`] for a part of this sheet: automatic text (no `shown` list) that would
    /// land on a wire, another part or another text goes to the first clear side instead, as
    /// Altium's autoposition does: designator above and comment below, else both above, both
    /// below, both at a corner of a chip's body beside its upright pins, both right, both left.
    /// Dragged offsets apply to the side chosen.
    pub fn labels(&self, c: &Component) -> (LabelPlace, Option<LabelPlace>) {
        styled_labels(c, self.automatic(c), || {
            let bare = Component { shown: None, ..c.clone() };
            self.automatic(&bare)
        })
    }

    fn automatic(&self, c: &Component) -> (LabelPlace, Option<LabelPlace>) {
        let base = plain_labels(c);
        if c.shown.is_some() {
            return base;
        }
        let clear = |l: &LabelPlace| l.text.is_empty() || self.clear(c, label_rect(l));
        // The side is chosen as if nothing was dragged, so dragging a label never makes it jump.
        let (d0, k0) = (label_offset(c, DESIGNATOR_OFFSET), label_offset(c, COMMENT_OFFSET));
        let undragged = |l: &LabelPlace, off: Point| LabelPlace { at: l.at - off, ..l.clone() };
        if clear(&undragged(&base.0, d0)) && base.1.as_ref().is_none_or(|k| clear(&undragged(k, k0))) {
            return base;
        }
        let r = component_extent(c);
        let (gap, line) = (600_000, (CAP * EM * TEXT_H as f64) as i64 + 2 * SIDE_GAP.y);
        let mid = r.centre();
        let (top, bottom) = (Point { x: mid.x, y: r.max.y + gap }, Point { x: mid.x, y: r.min.y - gap });
        let (right, left) = (Point { x: r.max.x + 1_270_000, y: mid.y }, Point { x: r.min.x - 1_270_000, y: mid.y });
        let up = Point { x: 0, y: if base.1.is_some() { line } else { 0 } };
        // (designator at, anchor, comment at, anchor) for each side, in the order tried.
        let down = Point { x: 0, y: line };
        let body = if c.symbol.pins.len() > 3 { body_box(c) } else { coppercraft_geom::Rect::EMPTY };
        let corners = [(body.min.x, 0.0), (body.max.x, 1.0)].into_iter().filter(|_| !body.is_empty()).flat_map(|(x, side)| {
            let (above, below) = (Point { x, y: body.max.y + gap }, Point { x, y: body.min.y - gap });
            [(above + up, (side, 0.0), above, (side, 0.0)), (below, (side, 1.0), below - down, (side, 1.0))]
        }).filter(|&(da, dn, ka, kn)| {
            let own = |l: LabelPlace| meets_component(c, label_rect(&l).inflate(NAME_GAP));
            !own(LabelPlace { at: da, anchor: dn, ..base.0.clone() }) && !base.1.clone().is_some_and(|k| own(LabelPlace { at: ka, anchor: kn, ..k }))
        });
        let sides = [
            (top + up, (0.5, 0.0), top, (0.5, 0.0)),
            (bottom, (0.5, 1.0), bottom - down, (0.5, 1.0)),
        ].into_iter().chain(corners).chain([
            (right + SIDE_GAP, (0.0, 0.0), right - SIDE_GAP, (0.0, 1.0)),
            (left + SIDE_GAP, (1.0, 0.0), left - SIDE_GAP, (1.0, 1.0)),
        ]);
        for (da, dn, ka, kn) in sides {
            let d = LabelPlace { at: da, anchor: dn, ..base.0.clone() };
            let k = base.1.clone().map(|v| LabelPlace { at: ka, anchor: kn, ..v });
            if clear(&d) && k.as_ref().is_none_or(clear) {
                return (LabelPlace { at: da + d0, ..d }, k.map(|k| LabelPlace { at: ka + k0, ..k }));
            }
        }
        // A comment that only repeats the library name (a header or connector's "HDR-1x02-2.54")
        // is dropped when no side has room for it, rather than drawn over wires and pins.
        if base.1.as_ref().is_some_and(|k| k.text.eq_ignore_ascii_case(&c.lib_ref)) {
            for (da, dn) in [(top, (0.5, 0.0)), (bottom, (0.5, 1.0)), (right, (0.0, 0.0)), (left, (1.0, 0.0))] {
                let d = LabelPlace { at: da, anchor: dn, ..base.0.clone() };
                if clear(&d) {
                    return (LabelPlace { at: da + d0, ..d }, None);
                }
            }
        }
        base
    }
}

/// [`LabelRoom::labels`] for one part; build a [`LabelRoom`] once to place many.
pub fn component_labels_in(sheet: &Sheet, c: &Component) -> (LabelPlace, Option<LabelPlace>) {
    LabelRoom::new(sheet).labels(c)
}

pub use crate::contact::junction_points;

/// The designator as drawn: U1 for an ordinary part, U1A and U1B for the units of a multi-unit one.
pub fn part_designator(c: &Component) -> String {
    format!("{}{}", c.designator, unit_letters(c))
}

/// Which unit of its part `c` is: A, B, and AA after Z. Nothing for a part of one unit.
pub fn unit_letters(c: &Component) -> String {
    let (mut n, mut out) = (if c.part_count > 1 { c.part } else { 0 }, String::new());
    while n > 0 {
        out.insert(0, char::from(b'A' + ((n - 1) % 26) as u8));
        n = (n - 1) / 26;
    }
    out
}

/// How far a designator and value set beside a part stand above and below its middle.
const SIDE_GAP: Point = Point { x: 0, y: 300_000 };

/// How far text keeps from a no-connect mark's middle: the cross is 762 um each way, and text
/// beside it needs more room than text above or below, as pins sit 2.54 mm apart.
pub const NO_ERC_REACH: Point = Point { x: 1_524_000, y: 762_000 };

/// The box the capitals of a placed label cover, at the widths of Arial's letters.
pub fn label_rect(l: &LabelPlace) -> coppercraft_geom::Rect {
    label_rect_wide(l, (text_ems(&l.text) * EM * l.size as f64) as i64)
}

/// [`label_rect`] for letters that measure `width` in the font they are drawn in.
pub fn label_rect_wide(l: &LabelPlace, width: i64) -> coppercraft_geom::Rect {
    let at = if l.flipped { l.at } else { text_baseline(l.at, l.anchor, l.size, l.angle) };
    caps_rect(width, at, l.anchor, l.size, l.angle)
}

/// Where the baseline (or middle, or tops of the capitals) of sheet text set by `anchor` on `at`
/// goes. Text set by its bottom stands on the bottom of its line, descenders included, as Altium
/// has it, so its baseline is a descent up; text set by its middle or top has its capitals there.
/// The canvas, the PDF and the boxes text is clicked and kept apart by all follow this.
pub fn text_baseline(at: Point, anchor: (f64, f64), h: i64, angle: f64) -> Point {
    if anchor.1 != 0.0 {
        return at;
    }
    at + Point { x: 0, y: (h as f64 * EM * DESCENT).round() as i64 }.rotated(angle)
}

/// The box of a power port's name, which `sch_look` puts at `at`: in the stroke font by its
/// baseline, in a TrueType face as any other text.
fn power_rect(pp: &PowerPort, at: Point, anchor: (f64, f64)) -> coppercraft_geom::Rect {
    let h = pp.font.height();
    let at = if pp.font.face.is_stroke() { at } else { text_baseline(at, anchor, h, 0.0) };
    text_rect(&parse_overbar(&pp.net).0, at, anchor, h, 0.0)
}

/// Helvetica advance widths for ASCII 32..=126 in 1/1000 em (Arial's are the same).
const ADVANCE: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722,
    667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584,
];

/// How wide `text` is in ems of an Arial-like font.
pub fn text_ems(text: &str) -> f64 {
    text.chars().map(|c| if (' '..='~').contains(&c) { f64::from(ADVANCE[c as usize - 32]) } else { 556.0 }).sum::<f64>() / 1000.0
}

/// Capitals stand this fraction of a font's em (Arial and Helvetica).
pub const CAP: f64 = 0.716;

/// Descenders and underscores reach this fraction of the em below the baseline.
pub const DESCENT: f64 = 0.212;

/// A text size is a font height as Windows (and so Altium) gives it: the line, ascent plus
/// descent, not the em. Arial's em is this fraction of it.
pub const EM: f64 = 1.0 / 1.117;

/// The box the capitals of `text` cover in a font of size `h`, anchored as drawn: `anchor` is the
/// fraction of its width and capital height on `at`.
fn text_rect(text: &str, at: Point, anchor: (f64, f64), h: i64, angle: f64) -> coppercraft_geom::Rect {
    caps_rect((text_ems(text) * EM * h as f64) as i64, at, anchor, h, angle)
}

fn caps_rect(w: i64, at: Point, anchor: (f64, f64), h: i64, angle: f64) -> coppercraft_geom::Rect {
    let h = (CAP * EM * h as f64) as i64;
    // Turned half round about its anchor, it lies on the other side of it.
    let half = (angle.rem_euclid(360.0) - 180.0).abs() < 1.0;
    let (ax, ay) = if half { (1.0 - anchor.0, 1.0 - anchor.1) } else { anchor };
    let (x0, y0) = (at.x - (ax * w as f64) as i64, at.y - (ay * h as f64) as i64);
    let turned = (angle.rem_euclid(180.0) - 90.0).abs() < 1.0;
    if turned {
        // Turned a quarter about its anchor: at 90 degrees the letters' tops point left and it
        // reads upwards; at 270 they point right and it reads downwards.
        let (x, y) = if angle.rem_euclid(360.0) < 180.0 { (1.0 - anchor.1, anchor.0) } else { (anchor.1, 1.0 - anchor.0) };
        let (x0, y0) = (at.x - (x * h as f64) as i64, at.y - (y * w as f64) as i64);
        return coppercraft_geom::Rect::new(Point { x: x0, y: y0 }, Point { x: x0 + h, y: y0 + w });
    }
    coppercraft_geom::Rect::new(Point { x: x0, y: y0 }, Point { x: x0 + w, y: y0 + h })
}

pub fn justify_anchor(j: Justify) -> (f64, f64) {
    match j {
        Justify::BottomLeft => (0.0, 0.0),
        Justify::BottomCentre => (0.5, 0.0),
        Justify::BottomRight => (1.0, 0.0),
        Justify::MiddleLeft => (0.0, 0.5),
        Justify::MiddleCentre => (0.5, 0.5),
        Justify::MiddleRight => (1.0, 0.5),
        Justify::TopLeft => (0.0, 1.0),
        Justify::TopCentre => (0.5, 1.0),
        Justify::TopRight => (1.0, 1.0),
    }
}

/// Text on a sheet and the box each piece covers. `label` is 1 for a designator and 2 for a value
/// (the two a person can move with `sch.label.move`), 0 for everything else.
#[derive(Debug, Clone)]
pub struct SheetText {
    pub what: String,
    pub rect: coppercraft_geom::Rect,
    pub item: Id,
    pub label: u8,
}

pub fn sheet_texts(sheet: &Sheet) -> Vec<SheetText> {
    let mut out = vec![];
    let room = LabelRoom::new(sheet);
    for i in &sheet.items {
        match &i.kind {
            Kind::Component(c) => {
                let (d, v) = room.labels(c);
                if !d.text.is_empty() {
                    out.push(SheetText { what: part_designator(c), rect: label_rect(&d), item: i.id, label: 1 });
                }
                // The parameters an imported part shows are texts of its symbol.
                let placed = c.shown.is_some();
                for t in c.symbol.shapes.iter().filter_map(|s| if let Shape::Text(t) = s { Some(t) } else { None }).filter(|t| placed && !t.text.contains(".Designator") && !t.text.is_empty()) {
                    let (angle, anchor) = upright(t.angle + c.placement.rotation, justify_anchor(t.justify));
                    out.push(SheetText { what: format!("{} text {}", part_designator(c), t.text), rect: label_rect(&LabelPlace { text: t.text.clone(), at: c.placement.apply(t.at), anchor, size: text_height(t.size), angle, flipped: false }), item: i.id, label: 0 });
                }
                if let Some(v) = v {
                    out.push(SheetText { what: format!("{} value {}", part_designator(c), v.text), rect: label_rect(&v), item: i.id, label: 2 });
                }
                for (_, l) in crate::params::component_params(c) {
                    out.push(SheetText { what: format!("{} parameter {}", part_designator(c), l.text), rect: label_rect(&l), item: i.id, label: 0 });
                }
            }
            Kind::NetLabel(l) => out.push(SheetText { what: format!("net label {}", l.text), rect: l.rect(), item: i.id, label: 0 }),
            Kind::PowerPort(p) if p.show_net => {
                let (at, anchor) = crate::sch_look::power_label(p);
                out.push(SheetText { what: format!("power port {}", p.net), rect: power_rect(p, at, anchor), item: i.id, label: 3 });
            }
            Kind::Text(t) => out.push(SheetText { what: format!("text {}", t.text), rect: label_rect(&t.place()), item: i.id, label: 0 }),
            _ => {}
        }
    }
    out
}

fn shrink(r: coppercraft_geom::Rect, by: i64) -> coppercraft_geom::Rect {
    coppercraft_geom::Rect::new(Point { x: r.min.x + by, y: r.min.y + by }, Point { x: r.max.x - by, y: r.max.y - by })
}

fn rects_meet(a: coppercraft_geom::Rect, b: coppercraft_geom::Rect) -> bool {
    a.min.x < b.max.x && b.min.x < a.max.x && a.min.y < b.max.y && b.min.y < a.max.y
}

/// A wire segment's box, one nanometre larger all round, as text clearance tests it.
fn seg_box(a: Point, b: Point) -> coppercraft_geom::Rect {
    coppercraft_geom::Rect::new(Point { x: a.x.min(b.x) - 1, y: a.y.min(b.y) - 1 }, Point { x: a.x.max(b.x) + 1, y: a.y.max(b.y) + 1 })
}

fn seg_meets_rect(a: Point, b: Point, r: coppercraft_geom::Rect) -> bool {
    rects_meet(seg_box(a, b), r)
}

/// What the text `t` collides with: other text, a part body or a wire, by name.
pub fn text_hits(sheet: &Sheet, texts: &[SheetText], t: &SheetText) -> Vec<String> {
    let mine = shrink(t.rect, 100_000);
    let mut out = vec![];
    for o in texts.iter().filter(|o| !(o.item == t.item && o.label == t.label)) {
        if texts_meet(t, o) {
            out.push(o.what.clone());
        }
    }
    for i in &sheet.items {
        match &i.kind {
            Kind::Component(c) => {
                if meets_component(c, mine) {
                    out.push(format!("the body of {}", part_designator(c)));
                }
                out.extend(pin_names(sheet, c).into_iter().filter(|(_, r)| rects_meet(mine, shrink(*r, 100_000))).map(|(name, _)| format!("pin name {name} of {}", part_designator(c))));
            }
            Kind::NoErc { at, .. } if rects_meet(mine, no_erc_box(*at)) => out.push("a no-connect mark".into()),
            Kind::Wire { points, .. } if points.windows(2).any(|w| seg_meets_rect(w[0], w[1], mine)) => out.push("a wire".into()),
            Kind::PowerPort(p) if i.id != t.item && rects_meet(mine, shrink(power_box(p), 100_000)) => out.push(format!("the symbol of power port {}", p.net)),
            Kind::Port(p) if i.id != t.item && rects_meet(mine, shrink(port_box(p), 100_000)) => out.push(format!("port {}", p.name)),
            _ => {}
        }
    }
    out
}

/// How far a name at a corner of a chip keeps from the numbers of the pins beside it.
const NAME_GAP: i64 = 500_000;

/// The furthest a part's name may stand from it when it is moved out of the way (400 mil).
const NAME_REACH: i64 = 10_160_000;

/// Whether the part text `t` reads as its own part's: close to it, and no closer to another part.
pub fn beside_own_part(sheet: &Sheet, t: &SheetText) -> bool {
    let gap = |r: coppercraft_geom::Rect| {
        let (dx, dy) = ((r.min.x - t.rect.max.x).max(t.rect.min.x - r.max.x).max(0), (r.min.y - t.rect.max.y).max(t.rect.min.y - r.max.y).max(0));
        dx.max(dy)
    };
    let gaps = |own: bool| sheet.items.iter().filter(move |i| (i.id == t.item) == own).filter_map(move |i| if let Kind::Component(c) = &i.kind { Some(gap(component_extent(c))) } else { None }).min();
    gaps(true).is_none_or(|own| own <= NAME_REACH && gaps(false).is_none_or(|other| own <= other))
}

/// Whether two texts collide. A part's own designator and value must also keep a visible gap.
fn texts_meet(a: &SheetText, b: &SheetText) -> bool {
    let pair = a.item == b.item && matches!((a.label, b.label), (1, 2) | (2, 1));
    let by = if pair { -100_000 } else { 100_000 };
    rects_meet(shrink(a.rect, by), shrink(b.rect, by.max(0)))
}

/// The box a no-connect mark at `at` covers.
pub fn no_erc_box(at: Point) -> coppercraft_geom::Rect {
    coppercraft_geom::Rect::new(at - NO_ERC_REACH, at + NO_ERC_REACH)
}

/// The names drawn inside a part's body, each with the box it covers.
fn pin_names(sheet: &Sheet, c: &Component) -> Vec<(String, coppercraft_geom::Rect)> {
    let pins = c.symbol.pins.iter().filter(|p| !p.hidden && (p.part == 0 || p.part == c.part));
    let labels = pins.filter_map(|p| Some((p, pin_label(&c.symbol, p, &c.placement)?)));
    labels.map(|(p, l)| (l.text.clone(), label_rect(&LabelPlace { text: l.text, at: l.at, anchor: l.anchor, size: p.name_height(&sheet.system_font), angle: l.angle, flipped: false }))).collect()
}

/// The box a power port's symbol (stem and ground bars, arrow and so on) covers.
pub fn power_box(pp: &PowerPort) -> coppercraft_geom::Rect {
    let look = crate::sch_look::power_port(pp);
    let mut r = coppercraft_geom::Rect::EMPTY;
    for [a, b] in look.lines {
        r.add(a);
        r.add(b);
    }
    if let Some((c, radius)) = look.ring {
        r.add(c - Point { x: radius, y: radius });
        r.add(c + Point { x: radius, y: radius });
    }
    r
}

/// The box a sheet port covers.
pub fn port_box(p: &Port) -> coppercraft_geom::Rect {
    let mut r = coppercraft_geom::Rect::EMPTY;
    for q in p.shape() {
        r.add(q);
    }
    r
}

/// Text that overlaps other text, a part body, a wire or a port: the text, what it
/// hits by name, and the item hit.
pub fn text_overlaps(sheet: &Sheet) -> Vec<(SheetText, String, Id)> {
    use coppercraft_geom::RectGrid;

    let texts = sheet_texts(sheet);
    if texts.is_empty() {
        return vec![];
    }
    let text_boxes = RectGrid::from_entries(SHEET_GRID_CELL, texts.iter().enumerate().map(|(i, text)| (i, shrink(text.rect, 100_000))).collect());
    let mut item_boxes = Vec::new();
    for (i, item) in sheet.items.iter().enumerate() {
        match &item.kind {
            Kind::Component(c) => {
                item_boxes.extend(component_boxes(c).into_iter().map(|r| (i, shrink(r, 100_000))));
                item_boxes.extend(pin_names(sheet, c).into_iter().map(|(_, r)| (i, shrink(r, 100_000))));
            }
            Kind::NoErc { at, .. } => item_boxes.push((i, no_erc_box(*at))),
            Kind::Wire { points, .. } => item_boxes.extend(points.windows(2).map(|w| (i, seg_box(w[0], w[1])))),
            Kind::PowerPort(p) => item_boxes.push((i, shrink(power_box(p), 100_000))),
            Kind::Port(p) => item_boxes.push((i, shrink(port_box(p), 100_000))),
            _ => {}
        }
    }
    let item_boxes = RectGrid::from_entries(SHEET_GRID_CELL, item_boxes);
    let meeting = |grid: &RectGrid, query| {
        let mut indices = Vec::new();
        grid.any_candidate(query, |index, bounds| {
            if rects_meet(query, bounds) {
                indices.push(index);
            }
            false
        });
        indices.sort_unstable();
        indices.dedup();
        indices
    };
    let names: std::collections::HashSet<_> = texts.iter().map(|t| t.what.as_str()).collect();
    let mut out = vec![];
    for t in &texts {
        let mine = shrink(t.rect, 100_000);
        let text_hits = meeting(&text_boxes, shrink(t.rect, -200_000)).into_iter().map(|i| &texts[i])
            .filter(|o| (o.item, o.label) != (t.item, t.label) && texts_meet(t, o)).map(|o| (o.what.clone(), o.item));
        let item_hits = meeting(&item_boxes, mine).into_iter().flat_map(|i| {
            let item = &sheet.items[i];
            if let Kind::Component(c) = &item.kind {
                // The grid holds the body, pins and pin names of a part: say which were hit.
                let body = meets_component(c, mine).then(|| format!("the body of {}", part_designator(c)));
                let names = pin_names(sheet, c).into_iter().filter(|(_, r)| rects_meet(mine, shrink(*r, 100_000))).map(|(name, _)| format!("pin name {name} of {}", part_designator(c)));
                return body.into_iter().chain(names).map(|what| (what, item.id)).collect::<Vec<_>>();
            }
            let what = match &item.kind {
                Kind::NoErc { .. } => "a no-connect mark".into(),
                Kind::PowerPort(p) if item.id != t.item => format!("the symbol of power port {}", p.net),
                Kind::PowerPort(_) => return vec![],
                Kind::Port(p) if item.id != t.item => format!("port {}", p.name),
                Kind::Port(_) => return vec![],
                _ => "a wire".into(),
            };
            vec![(what, item.id)]
        });
        let mut seen = std::collections::BTreeSet::new();
        // A text pair is found in both directions. Keep the one whose name sorts first.
        for (h, other) in text_hits.chain(item_hits) {
            if (!names.contains(h.as_str()) || t.what <= h) && seen.insert(h.clone()) {
                out.push((t.clone(), h, other));
            }
        }
    }
    out
}

/// Two drawn objects (not text) that sit on top of each other, and where.
#[derive(Debug, Clone)]
pub struct Collision {
    pub what: [String; 2],
    pub items: [Id; 2],
    pub at: Point,
}

#[derive(PartialEq, Eq, PartialOrd, Ord, Clone, Copy)]
enum Drawn {
    Wire,
    Body,
    Pin,
    Port,
}

/// Wires through part bodies or pins, power and sheet port symbols on wires, pins, parts or each other, and
/// parts on parts. Wires meeting wires and pins is connection, not collision.
pub fn symbol_overlaps(sheet: &Sheet) -> Vec<Collision> {
    use coppercraft_geom::{Rect, RectGrid};

    // Shrunk so that touching edges do not count; a flat box stays as it is.
    let inner = |r: Rect| if r.max.x - r.min.x > 200_000 && r.max.y - r.min.y > 200_000 { shrink(r, 100_000) } else { r };
    // (kind, item index, box, name, connection point of a pin or port)
    let mut drawn: Vec<(Drawn, usize, Rect, String, Point)> = vec![];
    for (i, item) in sheet.items.iter().enumerate() {
        match &item.kind {
            Kind::Wire { points, .. } => drawn.extend(points.windows(2).map(|w| (Drawn::Wire, i, seg_box(w[0], w[1]), "a wire".to_string(), w[0]))),
            Kind::PowerPort(p) => drawn.push((Drawn::Port, i, inner(power_box(p)), format!("the symbol of power port {}", p.net), p.at)),
            Kind::Port(p) => drawn.push((Drawn::Port, i, inner(port_box(p)), format!("port {}", p.name), p.at)),
            Kind::Component(c) => {
                let mut body = Rect::EMPTY;
                for s in &c.symbol.shapes {
                    let pts: Vec<Point> = match s {
                        Shape::Line { a, b, .. } | Shape::Rect { a, b, .. } | Shape::RoundRect { a, b, .. } => vec![*a, *b],
                        Shape::Polyline { points, .. } | Shape::Polygon { points, .. } | Shape::Bezier { points, .. } => points.clone(),
                        Shape::Ellipse { centre, radius, .. } => vec![*centre - *radius, *centre + *radius],
                        Shape::Arc { arc, .. } => { let b = arc.bbox(); vec![b.min, b.max] }
                        Shape::Text(_) => continue,
                    };
                    for q in pts {
                        body.add(c.placement.apply(q));
                    }
                }
                let name = part_designator(c);
                if !body.is_empty() {
                    drawn.push((Drawn::Body, i, inner(body), format!("the body of {name}"), c.placement.at));
                }
                for p in c.symbol.pins.iter().filter(|p| !p.hidden && (p.part == 0 || p.part == c.part)) {
                    let (a, h) = (c.placement.apply(p.at), c.placement.apply(p.hot()));
                    // The pin's line short of its ends, where wires and ports may touch it.
                    let len = (h.x - a.x).abs() + (h.y - a.y).abs();
                    if len <= 400_000 {
                        continue;
                    }
                    let step = Point { x: (h.x - a.x).signum() * 100_000, y: (h.y - a.y).signum() * 100_000 };
                    drawn.push((Drawn::Pin, i, seg_box(a + step, h - step), format!("pin {name}.{}", p.number), h));
                }
            }
            _ => {}
        }
    }
    let grid = RectGrid::from_entries(SHEET_GRID_CELL, drawn.iter().enumerate().map(|(n, d)| (n, d.2)).collect());
    let mut seen = std::collections::BTreeSet::new();
    let mut out = vec![];
    for (n, a) in drawn.iter().enumerate() {
        let mut near = vec![];
        grid.any_candidate(a.2, |m, bounds| {
            if m > n && rects_meet(a.2, bounds) {
                near.push(m);
            }
            false
        });
        near.sort_unstable();
        near.dedup();
        for m in near {
            let b = &drawn[m];
            let (first, second) = if a.0 <= b.0 { (a, b) } else { (b, a) };
            let collides = first.1 != second.1
                && match (first.0, second.0) {
                    (Drawn::Wire, Drawn::Wire) | (Drawn::Pin, Drawn::Pin) => false,
                    // A port may sit straight on a pin.
                    (Drawn::Pin, Drawn::Port) => first.4 != second.4,
                    _ => true,
                };
            if collides && seen.insert((first.1, second.1)) {
                let overlap = Point { x: (a.2.min.x.max(b.2.min.x) + a.2.max.x.min(b.2.max.x)) / 2, y: (a.2.min.y.max(b.2.min.y) + a.2.max.y.min(b.2.max.y)) / 2 };
                out.push(Collision { what: [first.3.clone(), second.3.clone()], items: [sheet.items[first.1].id, sheet.items[second.1].id], at: overlap });
            }
        }
    }
    for item in &sheet.items {
        if let Kind::Component(c) = &item.kind {
            pin_name_collisions(sheet, c, item.id, &mut out);
        }
    }
    out
}

/// Pin names of one part that sit on each other or across an outline of its body.
fn pin_name_collisions(sheet: &Sheet, c: &Component, id: Id, out: &mut Vec<Collision>) {
    let names: Vec<_> = pin_names(sheet, c).into_iter().map(|(n, r)| (n, shrink(r, 100_000))).collect();
    let des = part_designator(c);
    let outlines = c.symbol.shapes.iter().filter_map(|s| match s {
        Shape::Rect { a, b, .. } => Some(coppercraft_geom::Rect::new(c.placement.apply(*a), c.placement.apply(*b))),
        _ => None,
    });
    let outlines: Vec<_> = outlines.collect();
    for (i, (name, r)) in names.iter().enumerate() {
        let inside = |o: &coppercraft_geom::Rect| o.contains(r.min) && o.contains(r.max);
        let other = names[i + 1..].iter().find(|o| rects_meet(*r, o.1)).map(|o| format!("pin name {} of {des}", o.0));
        let across = outlines.iter().any(|o| rects_meet(*r, *o) && !inside(o)).then(|| format!("the body outline of {des}"));
        if let Some(hit) = other.or(across) {
            out.push(Collision { what: [format!("pin name {name} of {des}"), hit], items: [id, id], at: r.centre() });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use coppercraft_geom::pt;

    #[test]
    fn port_shapes_follow_the_io_type_and_style() {
        let mut p = Port { at: pt(0, 0), width: 1000, height: 200, io: PortIo::Input, ..Default::default() };
        // Input points right: a pentagon whose tip is the right end.
        let s = p.shape();
        assert_eq!((s.len(), s.iter().map(|q| q.x).max()), (5, Some(1000)));
        assert!(s.contains(&pt(1000, 0)) && !s.contains(&pt(0, 0)));
        p.io = PortIo::Bidirectional;
        assert_eq!(p.shape().len(), 6);
        p.io = PortIo::Unspecified;
        assert_eq!(p.shape().len(), 4);
        // An explicit style wins over the I/O type, and an off sheet connector points right.
        p.style = PortStyle::Left;
        assert!(p.shape().contains(&pt(0, 0)));
        p.style = PortStyle::Auto;
        p.io = PortIo::OffSheet;
        assert!(p.shape().contains(&pt(1000, 0)));
        // Vertical ports turn up, and right aligned text ends before the tip.
        p.vertical = true;
        assert!(p.shape().contains(&pt(0, 1000)));
        p.align = PortAlign::Right;
        let (at, angle, anchor) = p.text_place(10);
        assert_eq!((angle, anchor, at.x), (90.0, 1.0, 0));
        assert_eq!(at.y, 1000 - 10 - 100);
    }

    fn wires(ws: &[(Point, Point)]) -> Sheet {
        let items = ws.iter().enumerate().map(|(i, (a, b))| Item { id: Id(i as u64 + 1), origin: None, style: Default::default(), kind: Kind::Wire { points: vec![*a, *b], style: Default::default() } }).map(Into::into).collect();
        Sheet { items, ..Default::default() }
    }

    #[test]
    fn directional_entry_profiles_share_the_same_edge_connection() {
        let symbol = SheetSymbol { at: pt(10_000_000, 20_000_000), size: pt(5_000_000, 5_000_000), ..Default::default() };
        let offset = 2_500_000;
        for (side, at, inward) in [
            (Side::Left, symbol.at - pt(0, offset), pt(1, 0)),
            (Side::Right, symbol.at + pt(symbol.size.x, -offset), pt(-1, 0)),
            (Side::Top, symbol.at + pt(offset, 0), pt(0, -1)),
            (Side::Bottom, symbol.at + pt(offset, -symbol.size.y), pt(0, 1)),
        ] {
            for (io, outside_tip, inside_tip, corners) in [
                (PortIo::Unspecified, false, false, 4),
                (PortIo::Input, false, true, 5),
                (PortIo::Output, true, false, 5),
                (PortIo::Bidirectional, true, true, 6),
            ] {
                let entry = SheetEntry { side, offset, io, ..Default::default() };
                let drawing = entry_look(&symbol, &entry, 1_000_000);
                let polygon = drawing.outline();
                let depth = |p: Point| (p - at).dot(inward);
                assert_eq!(polygon.len(), corners);
                assert_eq!(polygon.iter().map(|p| depth(*p)).min(), Some(0));
                assert_eq!(polygon.contains(&at), outside_tip);
                let back = polygon.iter().map(|p| depth(*p)).max().unwrap();
                assert_eq!(polygon.iter().filter(|p| depth(**p) == back).count(), if inside_tip { 1 } else { 2 });
            }
        }
    }

    #[test]
    fn a_side_labelled_parts_designator_and_value_keep_a_gap() {
        let mil = |x: i64, y: i64| pt(x * 25_400, y * 25_400);
        let pin = |n: &str, at, angle| Pin { number: n.into(), name: n.into(), at, length: 100 * 25_400, angle, electrical: PinType::Passive, hidden: false, hide_number: false, hide_name: false, part: 0, number_size: 0, name_size: 0, hidden_net: None, no_connect: false, own_name: None };
        let symbol = Symbol { pins: vec![pin("1", mil(-100, 0), 180.0), pin("2", mil(100, 0), 0.0)], shapes: vec![Shape::Rect { a: mil(-100, 40), b: mil(100, -40), width: 254_000, filled: false }], ..Default::default() };
        let mut c = Component { designator: "C10".into(), part: 1, part_count: 1, placement: Default::default(), symbol, lib_ref: "CAP".into(), description: String::new(), params: vec![Param { name: "Comment".into(), value: "100n".into() }], footprints: vec![], unique_id: String::new(), shown: None, attrs: Default::default() };
        c.placement.rotation = 90.0;
        let (d, v) = component_labels(&c);
        let v = v.expect("a value");
        assert!(label_rect(&d).min.y - label_rect(&v).max.y >= 500_000);
        let mut sheet = Sheet::default();
        sheet.items.push(Item { id: Id(1), origin: None, style: Default::default(), kind: Kind::Component(c) }.into());
        assert!(text_overlaps(&sheet).is_empty());
    }

    /// A chip with pins on every side, all wired: its name goes to the corner beside the top or
    /// bottom pins, touching nothing, rather than among the nets on its right (#809).
    #[test]
    fn a_crowded_chips_name_stands_at_a_corner_of_its_body() {
        let mil = |x: i64, y: i64| pt(x * 25_400, y * 25_400);
        let pin = |n: usize, at, angle| Pin { number: n.to_string(), name: String::new(), at, length: 200 * 25_400, angle, electrical: PinType::Passive, hidden: false, hide_number: false, hide_name: false, part: 0, number_size: 0, name_size: 0, hidden_net: None, no_connect: false, own_name: None };
        let pins = vec![pin(1, mil(0, 500), 90.0), pin(2, mil(100, 500), 90.0), pin(3, mil(0, -500), 270.0), pin(4, mil(600, 0), 0.0), pin(5, mil(-600, 0), 180.0)];
        let ends: Vec<Point> = pins.iter().map(Pin::hot).collect();
        let symbol = Symbol { pins, shapes: vec![Shape::Rect { a: mil(-600, 500), b: mil(600, -500), width: 254_000, filled: false }], ..Default::default() };
        let c = Component { designator: "U1".into(), part: 1, part_count: 1, placement: Default::default(), symbol, lib_ref: "HUB".into(), description: String::new(), params: vec![Param { name: "Comment".into(), value: "USB2514B".into() }], footprints: vec![], unique_id: String::new(), shown: None, attrs: Default::default() };
        // Upright wires from the top and bottom pins, and long level ones either side.
        let mut sheet = wires(&[(ends[0], ends[0] + mil(0, 400)), (ends[1], ends[1] + mil(0, 400)), (ends[2], ends[2] - mil(0, 400)), (ends[3], ends[3] + mil(2000, 0)), (ends[4], ends[4] - mil(2000, 0))]);
        sheet.items.push(Item { id: Id(99), origin: None, style: Default::default(), kind: Kind::Component(c.clone()) }.into());
        let Some(Kind::Component(on_sheet)) = sheet.items.last().map(|i| &i.kind) else { unreachable!() };
        let (d, k) = component_labels_in(&sheet, on_sheet);
        let (d, k, body) = (label_rect(&d), label_rect(&k.expect("a comment")), body_box(&c));
        for r in [d, k] {
            assert!(r.min.x >= body.min.x && r.max.x <= body.max.x, "over or under the body: {r:?}");
            assert!((0..200 * 25_400).contains(&(r.min.y - body.max.y).max(body.min.y - r.max.y)), "close to it: {r:?}");
        }
        assert!(text_overlaps(&sheet).is_empty(), "{:?}", text_overlaps(&sheet));
    }

    #[test]
    fn indexed_text_overlaps_match_the_single_query_scan() {
        let label = |text: &str, x| Label { at: pt(x, 0), text: text.into(), angle: 0.0, size: TEXT_H, justify: Default::default(), font: Default::default() };
        let a = label("A", -150_000);
        let row = a.rect().centre().y;
        let mut sheet = wires(&[(pt(-300_000_000, row), pt(300_000_000, row)), (pt(-500_000, row), pt(500_000, row))]);
        for (i, label) in [a, label("AB", 0), label("Away", 140_000_000)].into_iter().enumerate() {
            sheet.items.push(Item { id: Id(10 + i as u64), origin: None, style: Default::default(), kind: Kind::NetLabel(label) }.into());
        }
        let texts = sheet_texts(&sheet);
        let mut expected = Vec::new();
        for t in &texts {
            let mut seen = std::collections::BTreeSet::new();
            for hit in text_hits(&sheet, &texts, t) {
                if (!texts.iter().any(|other| other.what == hit) || t.what <= hit) && seen.insert(hit.clone()) {
                    expected.push((t.item, hit));
                }
            }
        }
        assert!(expected.iter().any(|(_, h)| h == "net label AB"));
        assert!(expected.iter().any(|(_, h)| h == "a wire"));
        let indexed: Vec<_> = text_overlaps(&sheet).into_iter().map(|(t, h, _)| (t.item, h)).collect();
        assert_eq!(indexed, expected);
    }

    #[test]
    fn junctions_find_tees_on_long_wires_and_either_side_of_the_origin() {
        const M: i64 = 254_000;
        // A wire long enough to span many grid cells, with tees part way along, one on each side
        // of zero, and one exactly on a cell edge.
        let long = (pt(-40_000 * M, 0), pt(40_000 * M, 0));
        let s = wires(&[long, (pt(-1_234 * M, 0), pt(-1_234 * M, 500 * M)), (pt(800 * M, 0), pt(800 * M, -500 * M)), (pt(SHEET_GRID_CELL * 3, 0), pt(SHEET_GRID_CELL * 3, 100 * M))]);
        let mut got = junction_points(&s);
        let mut expected = vec![pt(-1_234 * M, 0), pt(800 * M, 0), pt(SHEET_GRID_CELL * 3, 0)];
        got.sort_by_key(|p| p.x);
        expected.sort_by_key(|p| p.x);
        assert_eq!(got, expected);
        // A corner of two wires is not a junction; a third wire at the corner makes one.
        let corner = wires(&[(pt(0, 0), pt(100 * M, 0)), (pt(100 * M, 0), pt(100 * M, 100 * M))]);
        assert!(junction_points(&corner).is_empty());
        let three = wires(&[(pt(0, 0), pt(100 * M, 0)), (pt(100 * M, 0), pt(100 * M, 100 * M)), (pt(100 * M, 0), pt(200 * M, 0))]);
        assert_eq!(junction_points(&three), vec![pt(100 * M, 0)]);
    }

    #[test]
    fn buckets_meet_what_a_full_scan_meets() {
        let r = |x0: i64, y0: i64, x1: i64, y1: i64| coppercraft_geom::Rect::new(pt(x0, y0), pt(x1, y1));
        let c = SHEET_GRID_CELL;
        let boxes = vec![(1, r(0, 0, c / 2, c / 2)), (2, r(-3 * c, -3 * c, -2 * c, -2 * c)), (3, r(-100 * c, 5 * c, 100 * c, 5 * c + 2)), (4, coppercraft_geom::Rect::EMPTY)];
        let b = coppercraft_geom::RectGrid::from_entries(c, boxes.clone());
        let queries = [r(c / 4, c / 4, c, c), r(-2 * c - 5, -2 * c - 5, -c, -c), r(50 * c, 5 * c, 50 * c + 10, 5 * c + 1), r(c / 2, 0, c, c), r(-1000 * c, -1000 * c, 1000 * c, 1000 * c), r(7 * c, 7 * c, 8 * c, 8 * c)];
        for q in queries {
            for skip in 0..5 {
                let full = boxes.iter().any(|(o, x)| *o != skip && rects_meet(q, *x));
                assert_eq!(b.any_candidate(q, |id, bounds| id != skip && rects_meet(q, bounds)), full, "{q:?} skipping {skip}");
            }
        }
    }
}

#[cfg(test)]
mod port_width_tests {
    use super::Port;

    #[test]
    fn a_port_is_as_long_as_its_name_needs() {
        const MIL: i64 = 25_400;
        assert_eq!(Port::fit_width("A"), 400 * MIL);
        assert_eq!(Port::fit_width("Port1"), 600 * MIL);
        assert_eq!(Port::fit_width("SPI_CLOCK_OUT"), 1200 * MIL);
    }
}
