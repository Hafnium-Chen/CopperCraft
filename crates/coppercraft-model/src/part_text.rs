//! A part's designator or comment text set by hand: where it is, which way it reads, and its font
//! and size. Kept as a hidden parameter of the part, and only when something differs from the
//! default, so other files are unchanged.

use crate::geom::Point;
use crate::params::ParamText;
use crate::pcb::{self, TextFont};
use crate::sch::{Component, Justify, LabelPlace};
use serde::{Deserialize, Serialize};

pub const DESIGNATOR_TEXT: &str = "_DesignatorText";
pub const COMMENT_TEXT: &str = "_CommentText";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PartText {
    /// The anchor in the symbol's frame, so the text moves, turns and mirrors with the part.
    /// `None` is Altium's Autoposition.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<Point>,
    /// Degrees in the symbol's frame (with `at`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub angle: f64,
    #[serde(default, skip_serializing_if = "crate::sch::is_bottom_left")]
    pub justify: Justify,
    /// Autoposition turned on for a part that came with fixed text places (an Altium import).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub auto: bool,
    /// Text height in nanometres; 0 is the default.
    #[serde(default, skip_serializing_if = "is_default_size")]
    pub size: i64,
    #[serde(default, skip_serializing_if = "TextFont::is_default")]
    pub font: TextFont,
    /// The text keeps its place: it cannot be moved or turned by hand, and tidying leaves it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
}

fn is_zero(a: &f64) -> bool {
    *a == 0.0
}

fn is_default_size(s: &i64) -> bool {
    *s == 0
}

pub fn get(c: &Component, name: &str) -> PartText {
    crate::param(&c.params, name).and_then(|v| serde_json::from_str(v).ok()).unwrap_or_default()
}

pub fn set(c: &mut Component, name: &str, t: &PartText) {
    c.params.retain(|p| !p.name.eq_ignore_ascii_case(name));
    if *t != PartText::default() {
        c.params.push(crate::Param { name: name.into(), value: serde_json::to_string(t).unwrap_or_default() });
    }
}

/// Marks a board part whose designator (or comment) was placed by hand: automatic placement leaves
/// it alone until it is reset.
const BY_HAND: [&str; 2] = ["_DesignatorByHand", "_CommentByHand"];

/// A footprint string as Altium converts it: `.Designator`, `.Comment` (the value when the part has
/// no comment) and any `.Name` the part has a parameter for. Anything else is kept as typed.
pub fn special(c: &pcb::Component, text: &str) -> String {
    let Some(name) = text.trim().strip_prefix('.').filter(|n| !n.is_empty()) else { return text.to_string() };
    if name.eq_ignore_ascii_case("Designator") {
        return c.designator.clone();
    }
    let value = || name.eq_ignore_ascii_case("Comment").then(|| crate::param(&c.params, "Value")).flatten();
    crate::param(&c.params, name).or_else(value).unwrap_or(text).to_string()
}

/// Which of a board part's own texts `t` is: `Some(false)` its designator, `Some(true)` its
/// comment (the value), `None` any other text of the footprint.
pub fn board_text(c: &pcb::Component, t: &pcb::Text) -> Option<bool> {
    let is = |name| crate::param(&c.params, name).is_some_and(|v| !v.is_empty() && v == t.text);
    if t.text == c.designator || t.text == ".Designator" {
        Some(false)
    } else {
        (t.text == ".Comment" || is("Value") || is("Comment")).then_some(true)
    }
}

/// [`board_text`] for the copy on the silkscreen, the one automatic placement moves and the
/// placed-by-hand mark is about. `None` for a copy on a fab or other layer.
pub fn silk_text(c: &pcb::Component, t: &pcb::Text) -> Option<bool> {
    board_text(c, t).filter(|_| matches!(t.layer, pcb::Layer::TopOverlay | pcb::Layer::BottomOverlay))
}

pub fn by_hand(c: &pcb::Component, comment: bool) -> bool {
    crate::param(&c.params, BY_HAND[usize::from(comment)]).is_some()
}

pub fn set_by_hand(c: &mut pcb::Component, comment: bool, on: bool) {
    let name = BY_HAND[usize::from(comment)];
    c.params.retain(|p| p.name != name);
    if on {
        c.params.push(crate::Param { name: name.into(), value: "true".into() });
    }
}

/// `drawn` (the automatic or imported place) with what was set by hand laid over it.
pub(crate) fn styled(c: &Component, name: &str, drawn: LabelPlace, auto: impl FnOnce() -> Option<LabelPlace>) -> LabelPlace {
    let t = get(c, name);
    let mut l = drawn;
    if t.auto && t.at.is_none() && c.shown.is_some()
        && let Some(a) = auto()
    {
        l = a;
    }
    if t.size > 0 {
        l.size = t.size;
    }
    if let Some(at) = t.at {
        let p = ParamText { name: String::new(), at, size: l.size, angle: t.angle, justify: t.justify, show_name: false };
        // The words are the label's own; only the place comes from the stored text.
        if let Some(s) = crate::params::text_place(c, &p, l.text.clone()) {
            l = s;
        }
    }
    l
}
