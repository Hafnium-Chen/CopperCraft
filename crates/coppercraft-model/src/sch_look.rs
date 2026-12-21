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

pub fn power_port(pp: &PowerPort) -> PowerLook {
    // `l` mils along the port's direction, `side` mils across it.
    let (sn, cs) = pp.angle.to_radians().sin_cos();
    let dir = |l: f64, side: f64| pp.at + Point { x: ((l * cs - side * sn) * 25_400.0) as Coord, y: ((l * sn + side * cs) * 25_400.0) as Coord };
    let mut lines = vec![[pp.at, dir(100.0, 0.0)]];
    let mut ring = None;
    let label = match pp.style {
        PowerStyle::PowerGround | PowerStyle::SignalGround | PowerStyle::Earth => {
            for (i, half) in [100.0, 65.0, 30.0].iter().enumerate() {
                let l = 100.0 + i as f64 * 30.0;
                lines.push([dir(l, -half), dir(l, *half)]);
            }
            dir(230.0, 0.0)
        }
        PowerStyle::Circle => {
            ring = Some((dir(125.0, 0.0), 635_000));
            dir(180.0, 0.0)
        }
        _ => {
            lines.push([dir(100.0, -100.0), dir(100.0, 100.0)]);
            dir(140.0, 0.0)
        }
    };
    let below = (pp.angle.rem_euclid(360.0) - 270.0).abs() < 45.0;
    PowerLook { lines, ring, label: label + pp.label, anchor: (0.5, if below { 1.0 } else { 0.0 }) }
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
    fn a_ground_hangs_its_name_below() {
        let pp = PowerPort { at: Point::ZERO, net: "GND".into(), style: PowerStyle::PowerGround, angle: 270.0, show_net: true, label: Point::ZERO };
        let l = power_port(&pp);
        assert_eq!(l.lines.len(), 4);
        assert_eq!(l.anchor, (0.5, 1.0));
        assert!(l.label.y < -200 * 25_400 && l.label.x.abs() < 10);
    }
}
