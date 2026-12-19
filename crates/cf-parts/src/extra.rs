//! More real parts: a dual op-amp with units, an HC-49 SMD crystal and the JST SH connectors.
//! Dimensions come from the manufacturers' drawings as far as the footprint generators know them,
//! and were compared with KiCad's stock footprints; none of these parts is marked verified.

use super::generate::{Items, Side, ic_symbol, label, line, part};
use super::{LINE, Part, mms, pin, smd, two_pin_symbol};
use cf_model::Param;
use cf_model::geom::mil;
use cf_model::sch::{PinType, Shape, Symbol};

fn unit_pin(number: &str, name: &str, at: (f64, f64), angle: f64, len: f64, ty: PinType, unit: u32) -> cf_model::sch::Pin {
    let mut p = pin(number, name, super::mils(at.0, at.1), angle, mil(len));
    p.electrical = ty;
    p.part = unit;
    p
}

/// A dual op-amp in SOIC-8 with three units: A (pins 1, 2, 3), B (pins 7, 6, 5) and the supply
/// pins (8, 4). Symbol shapes are shared by all units, so every unit is drawn as the same triangle;
/// each unit's own pins sit in the same places. Units are numbered from 1 in `Pin::part`.
pub fn lm358() -> Part {
    let amp = |inv: &str, non: &str, out: &str, unit: u32| {
        vec![
            unit_pin(inv, "IN-", (-200.0, 100.0), 180.0, 200.0, PinType::Input, unit),
            unit_pin(non, "IN+", (-200.0, -100.0), 180.0, 200.0, PinType::Input, unit),
            unit_pin(out, "OUT", (200.0, 0.0), 0.0, 200.0, PinType::Output, unit),
        ]
    };
    let mut pins = amp("2", "3", "1", 1);
    pins.extend(amp("6", "5", "7", 2));
    pins.push(unit_pin("8", "V+", (0.0, 100.0), 90.0, 100.0, PinType::Power, 3));
    pins.push(unit_pin("4", "V-", (0.0, -100.0), 270.0, 100.0, PinType::Power, 3));
    let mut symbol = Symbol {
        pins,
        shapes: vec![
            Shape::Polygon { points: vec![super::mils(-200.0, 200.0), super::mils(-200.0, -200.0), super::mils(200.0, 0.0)], width: LINE, filled: false },
            line((-170.0, 100.0), (-130.0, 100.0)),
            line((-170.0, -100.0), (-130.0, -100.0)),
            line((-150.0, -80.0), (-150.0, -120.0)),
        ],
    };
    label(&mut symbol, 220.0);
    let mut p = part("LM358DR", "U", "Dual operational amplifier, 3 to 32 V single supply, SOIC-8. Units: A (1, 2, 3), B (5, 6, 7), supply (4, 8)", "LM358", symbol, super::generate::soic(8, 1.27));
    p.mpn = "LM358DR".into();
    p.manufacturer = "Texas Instruments".into();
    p
}

/// Number of units of a symbol (1 for single-part symbols).
pub fn unit_count(symbol: &Symbol) -> u32 {
    symbol.pins.iter().map(|p| p.part).max().unwrap_or(1).max(1)
}

fn crystal2_symbol() -> Symbol {
    let shapes = vec![
        Shape::Line { a: super::mils(-40.0, 60.0), b: super::mils(-40.0, -60.0), width: LINE * 2 },
        Shape::Line { a: super::mils(40.0, 60.0), b: super::mils(40.0, -60.0), width: LINE * 2 },
        Shape::Rect { a: super::mils(-20.0, 50.0), b: super::mils(20.0, -50.0), width: LINE, filled: false },
        line((-100.0, 0.0), (-40.0, 0.0)),
        line((40.0, 0.0), (100.0, 0.0)),
    ];
    let mut s = two_pin_symbol(shapes, ["1", "2"], ["1", "2"], 100.0);
    label(&mut s, 80.0);
    s
}

/// HC-49/SMD (HC-49/US surface mount) crystal, two pads 4.5 x 2.0 mm centred 8.5 mm apart.
pub fn hc49_smd() -> Part {
    let mut it = Items::default();
    for (n, x) in [("1", -4.25), ("2", 4.25)] {
        it.add(smd(n, mms(x, 0.0), mms(4.5, 2.0)));
    }
    it.line((-5.96, 2.61), (5.96, 2.61));
    it.line((-5.96, -2.61), (5.96, -2.61));
    it.line((-6.76, -2.61), (-6.76, 2.61));
    part("XTAL-HC49-SMD", "Y", "Crystal, HC-49/SMD, 2 pads", "16M", crystal2_symbol(), it.finish("Crystal_SMD_HC49-SD", "", 3.4))
}

/// JST SH 1.0 mm connector, side entry, surface mount (SM02B-SRSS-TB to SM06B-SRSS-TB), with the two mounting tabs as pin MP.
pub fn jst_sh(pins: usize) -> Option<Part> {
    if !(2..=6).contains(&pins) {
        return None;
    }
    let mut it = Items::default();
    let half = (pins as f64 - 1.0) / 2.0;
    for i in 0..pins {
        it.add(smd(&(i + 1).to_string(), mms(i as f64 - half, 2.0), mms(0.6, 1.55)));
    }
    for s in [-1.0, 1.0] {
        it.add(smd("MP", mms(s * (half + 1.3), -1.875), mms(1.2, 1.8)));
    }
    it.line((-(half + 2.1), -3.2), (half + 2.1, -3.2));
    let names: Vec<String> = (1..=pins).map(|i| i.to_string()).collect();
    let mut list: Vec<(&str, &str, Side)> = names.iter().map(|s| (s.as_str(), s.as_str(), Side::Left)).collect();
    list.push(("MP", "MP", Side::Bottom));
    let mut p = part(
        &format!("JST-SH-{pins}"),
        "J",
        &format!("JST SH, {pins} pins, 1.0 mm pitch, SMD side entry, SM{pins:02}B-SRSS-TB (MP are the mounting tabs)"),
        "",
        ic_symbol(&list),
        it.finish(&format!("JST_SH_SM{pins:02}B-SRSS-TB_1x{pins:02}-1MP_P1.00mm_Horizontal"), "", 4.2),
    );
    p.mpn = format!("SM{pins:02}B-SRSS-TB");
    p.manufacturer = "JST".into();
    p.params.push(Param { name: "Value".into(), value: format!("SH {pins}P") });
    Some(p)
}

pub fn all() -> Vec<Part> {
    let mut v = vec![lm358(), hc49_smd()];
    v.extend((2..=6).filter_map(jst_sh));
    v
}
