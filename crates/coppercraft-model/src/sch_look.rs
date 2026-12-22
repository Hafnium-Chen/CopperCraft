//! How a schematic is drawn: the sizes, offsets and symbol shapes the app canvas and the sheet
//! pictures (PDF, PNG) share, so the screen and a printed sheet agree. Each value is Altium's
//! default where Altium has one; the colours are in `coppercraft_render::sch_palette`.

use crate::geom::{Coord, Point};
use crate::sch::{PowerPort, PowerStyle};

pub use crate::sch::{LABEL_H, NET_LABEL_H};

/// One Altium schematic unit (10 mil); its "Small" line width.
pub const UNIT: Coord = 254_000;
/// Wires, pins and object outlines: Altium's Small width.
pub const LINE_W: Coord = UNIT;
pub const BUS_W: Coord = 3 * UNIT;
pub const HARNESS_W: Coord = 6 * UNIT;
pub const JUNCTION_R: Coord = 3 * UNIT;

pub const PIN_NUMBER_H: Coord = 1_524_000;
pub const PIN_NAME_H: Coord = 5 * UNIT;
pub const PORT_TEXT_H: Coord = 8 * UNIT;
pub const POWER_TEXT_H: Coord = 8 * UNIT;
pub const SHEET_NAME_H: Coord = 10 * UNIT;
pub const SHEET_FILE_H: Coord = 8 * UNIT;
pub const ENTRY_TEXT_H: Coord = 8 * UNIT;
/// Free text and symbol text are never drawn smaller than this.
pub const TEXT_MIN_H: Coord = 5 * UNIT;
/// Gap between a text and the object edge it labels (port name, sheet name and file).
pub const TEXT_GAP: Coord = UNIT;

/// Where a pin's number goes and which corner of the text sits there ((0, 0) bottom left).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PinNumber {
    pub at: Point,
    pub anchor: (f64, f64),
}

/// The number of a pin from `a` to `b` (sheet frame): halfway along, one unit above a
/// horizontal pin, two units left of a vertical one.
pub fn pin_number(a: Point, b: Point) -> PinNumber {
    let mid = Point { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 };
    if a.x == b.x {
        PinNumber { at: Point { x: mid.x - 2 * UNIT, y: mid.y }, anchor: (1.0, 0.5) }
    } else {
        PinNumber { at: Point { x: mid.x, y: mid.y + UNIT }, anchor: (0.5, 0.0) }
    }
}

/// A power port's symbol in sheet coordinates: its lines, an optional ring (centre, radius) and
/// where its net name goes.
#[derive(Debug, Clone, PartialEq)]
pub struct PowerLook {
    pub lines: Vec<[Point; 2]>,
    pub ring: Option<(Point, Coord)>,
    pub label: Point,
    pub anchor: (f64, f64),
}

/// Map a distance along and across the port, in mils, to sheet coordinates.
fn power_transform(pp: &PowerPort) -> impl Fn(f64, f64) -> Point {
    let (sn, cs) = pp.angle.to_radians().sin_cos();
    let at = pp.at;
    move |l, side| at + Point { x: ((l * cs - side * sn) * 25_400.0) as Coord, y: ((l * sn + side * cs) * 25_400.0) as Coord }
}

fn power_label_at(pp: &PowerPort, dir: impl Fn(f64, f64) -> Point) -> (Point, (f64, f64)) {
    let distance = match pp.style {
        PowerStyle::PowerGround | PowerStyle::SignalGround | PowerStyle::Earth | PowerStyle::GostPowerGround | PowerStyle::GostEarth => 230.0,
        PowerStyle::Circle => 180.0,
        _ => 140.0,
    };
    let below = (pp.angle.rem_euclid(360.0) - 270.0).abs() < 45.0;
    (dir(distance, 0.0) + pp.label, (0.5, if below { 1.0 } else { 0.0 }))
}

/// Where the net name is drawn, without building the symbol's line segments.
pub fn power_label(pp: &PowerPort) -> (Point, (f64, f64)) {
    power_label_at(pp, power_transform(pp))
}

pub fn power_port(pp: &PowerPort) -> PowerLook {
    let dir = power_transform(pp);
    let mut lines = vec![[pp.at, dir(100.0, 0.0)]];
    let mut ring = None;
    match pp.style {
        PowerStyle::PowerGround => {
            for (i, half) in [100.0, 65.0, 30.0].iter().enumerate() {
                let l = 100.0 + i as f64 * 30.0;
                lines.push([dir(l, -half), dir(l, *half)]);
            }
        }
        PowerStyle::Circle => {
            ring = Some((dir(125.0, 0.0), 635_000));
        }
        PowerStyle::Arrow => {
            lines.push([dir(65.0, -55.0), dir(120.0, 0.0)]);
            lines.push([dir(120.0, 0.0), dir(65.0, 55.0)]);
            lines[0][1] = dir(120.0, 0.0);
        }
        PowerStyle::Bar => {
            lines.push([dir(100.0, -100.0), dir(100.0, 100.0)]);
        }
        PowerStyle::Wave => {
            let wave = [(100.0, -100.0), (125.0, -50.0), (100.0, 0.0), (75.0, 50.0), (100.0, 100.0)];
            lines.extend(wave.windows(2).map(|span| [dir(span[0].0, span[0].1), dir(span[1].0, span[1].1)]));
        }
        PowerStyle::SignalGround => {
            let a = dir(100.0, -85.0);
            let b = dir(100.0, 85.0);
            let point = dir(195.0, 0.0);
            lines.extend([[a, b], [b, point], [point, a]]);
        }
        PowerStyle::Earth => {
            lines.push([dir(100.0, -100.0), dir(100.0, 100.0)]);
            for side in [-65.0, 0.0, 65.0] {
                lines.push([dir(100.0, side), dir(160.0, side - 40.0)]);
            }
        }
        // The GOST (Russian drawing standard) set: a narrower head whose tip is the stem's end.
        // These shapes are approximations until checked against an Altium sample.
        PowerStyle::GostArrow => {
            lines.push([dir(70.0, -30.0), dir(100.0, 0.0)]);
            lines.push([dir(100.0, 0.0), dir(70.0, 30.0)]);
        }
        PowerStyle::GostBar => {
            lines.push([dir(100.0, -50.0), dir(100.0, 50.0)]);
        }
        PowerStyle::GostPowerGround => {
            for (i, half) in [100.0, 60.0, 20.0].iter().enumerate() {
                let l = 100.0 + i as f64 * 40.0;
                lines.push([dir(l, -half), dir(l, *half)]);
            }
        }
        PowerStyle::GostEarth => {
            lines.push([dir(100.0, -100.0), dir(100.0, 100.0)]);
            for side in [-80.0, -40.0, 0.0, 40.0, 80.0] {
                lines.push([dir(100.0, side), dir(140.0, side - 30.0)]);
            }
        }
    }
    let (label, anchor) = power_label_at(pp, dir);
    PowerLook { lines, ring, label, anchor }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_numbers_sit_above_or_beside_the_pin() {
        let mil = |x: i64, y: i64| Point { x: x * 25_400, y: y * 25_400 };
        assert_eq!(pin_number(mil(0, 0), mil(200, 0)), PinNumber { at: mil(100, 10), anchor: (0.5, 0.0) });
        assert_eq!(pin_number(mil(0, 0), mil(0, -200)), PinNumber { at: mil(-20, -100), anchor: (1.0, 0.5) });
    }

    #[test]
    fn every_power_style_has_a_file_key_and_the_gost_ones_follow_altiums_numbering() {
        for style in PowerStyle::ALL {
            assert_eq!(serde_json::to_string(&style).unwrap(), format!("\"{}\"", style.key()));
        }
        assert_eq!(PowerStyle::ALL[7], PowerStyle::GostArrow);
        assert_eq!(PowerStyle::ALL[10], PowerStyle::GostBar);
        assert!(PowerStyle::GostEarth.is_ground() && !PowerStyle::GostBar.is_ground());
    }

    #[test]
    fn power_port_styles_have_distinct_geometry_at_the_same_connection_point() {
        let styles = PowerStyle::ALL;
        let mut drawn = Vec::new();
        for style in styles {
            let port = PowerPort { style, ..Default::default() };
            let geometry = power_port(&port);
            assert_eq!(geometry.lines[0][0], port.at);
            assert!(!drawn.iter().any(|prior: &PowerLook| prior.lines == geometry.lines && prior.ring == geometry.ring));
            drawn.push(geometry);
        }
    }

    #[test]
    fn a_ground_hangs_its_name_below() {
        let pp = PowerPort { at: Point::ZERO, net: "GND".into(), style: PowerStyle::PowerGround, angle: 270.0, show_net: true, label: Point::ZERO, ..Default::default() };
        let l = power_port(&pp);
        assert_eq!(l.lines.len(), 4);
        assert_eq!(l.anchor, (0.5, 1.0));
        assert!(l.label.y < -200 * 25_400 && l.label.x.abs() < 10);
    }

    #[test]
    fn a_moved_power_label_is_hit_where_it_draws() {
        use crate::Id;
        use crate::geom::pt;
        use crate::sch::{Item, Kind, Sheet, sheet_texts};

        let pp = PowerPort { at: pt(500_000, 100_000), net: "GND".into(), style: PowerStyle::Earth, angle: 270.0, show_net: true, label: pt(300_000, 400_000), ..Default::default() };
        let look = power_port(&pp);
        let sheet = Sheet { items: vec![Item { id: Id(1), origin: None, kind: Kind::PowerPort(pp) }.into()], ..Default::default() };
        let labels = sheet_texts(&sheet);
        assert_eq!(labels.len(), 1);
        assert_eq!(labels[0].rect.max.y, look.label.y);
        assert!((labels[0].rect.centre().x - look.label.x).abs() <= 1);
    }
}

/// `#RRGGBB` or `RRGGBB` (exactly six hex digits) as a number; the one hex colour parser.
pub fn parse_hex6(s: &str) -> Option<u32> {
    let t = s.trim().trim_start_matches('#');
    (t.len() == 6 && t.is_ascii()).then(|| u32::from_str_radix(t, 16).ok()).flatten()
}
