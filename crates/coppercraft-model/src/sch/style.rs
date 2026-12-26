//! How schematic objects are drawn: fonts, line widths, dashes and colours.

use super::*;

pub(super) fn is_zero_u32(v: &u32) -> bool { *v == 0 }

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
