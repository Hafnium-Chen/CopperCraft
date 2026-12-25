//! JLCPCB pick-and-place conventions: where a part is and how far its footprint's zero orientation
//! is turned from the way JLCPCB's own part library draws it.
//!
//! Position: JLCPCB asks for "the X/Y coordinate of the component centroid"
//! (https://jlcpcb.com/help/article/pick-place-file-for-pcb-assembly, read 2026-12-20), so the CPL
//! uses the middle of the part's pads, not its origin.
//!
//! Rotation: JLCPCB publishes no table. The offsets below are the community-measured corrections
//! for KiCad footprint names (whose zero orientation our footprints share: pin 1 top left for
//! dual-row and quad packages), from matthewlai/JLCKicadTools `cpl_rotations_db.csv` (checked
//! 2026-12-20). The rules are written out here, not copied from that file, and only packages
//! this library draws are included. A package with no rule is not turned; check the assembly
//! preview in JLCPCB's order page, which shows every part's orientation, for anything custom.
//!
//! Footprints from coppercraft-parts' IPC generator (`QFN-36-1EP_EP3.7x3.7mm_6x6mm_P0.5mm`, `QFP-32_...`,
//! `MSOP-8_...`, `SON-8_...`) have names no measured rule matches, but the same zero orientation
//! as the KiCad families that were measured (coppercraft-parts' `pin_1_sits_where_ipc_7351b_zero_orientation_puts_it`
//! proves pin 1 top left, counter-clockwise). Every measured family of that shape is 270 (SOIC,
//! TSSOP, DFN, VSON, LQFP, TQFP, QFN-16 to 40, RP2040's QFN-56), so they take 270 too. BGA has
//! no measured rule and is not turned.
//!
//! The table's RP2040 rule is for footprints named `RP2040-QFN-56`; three published ones have pin 1
//! at the top of the left side, counter-clockwise, as our QFN-56 has, so ours takes the same 270.
//! It is matched by its whole name: other QFN-56 packages were not measured.
//!
//! Bottom side: JLCPCB wants `offset - rotation + 180` there (JLCKicadTools applies
//! `(-(r_kicad - offset) + 180)` to KiCad's bottom orientation, which is our rotation, Altium's).

use coppercraft_geom::{Point, pt};
use coppercraft_model::pcb::{Component, Kind};

/// Degrees (0, 90, 180 or 270) to add to a top-side part's rotation for this footprint name.
pub fn rotation_offset(name: &str) -> f64 {
    let has = |p: &str| name.starts_with(p);
    // QFN-16/20/24/28/40 only, with an optional vendor prefix as in `Vendor_QFN-20-...`.
    let qfn = name.match_indices("QFN-").any(|(i, _)| {
        let before_ok = i == 0 || name[..i].ends_with('_') || &name[..i] == "V";
        let n: String = name[i + 4..].chars().take_while(|c| c.is_ascii_digit()).collect();
        let after = name[i + 4 + n.len()..].chars().next();
        before_ok && ["16", "20", "24", "28", "40"].contains(&n.as_str()) && after.is_none_or(|c| c == '-' || c == '_')
    });
    // coppercraft-parts' generator: `QFN-<n>-1EP_EP<w>x<h>mm_...` (KiCad puts `_EP` last) or no exposed pad.
    let generated_qfn = has("QFN-") && (name.contains("-1EP_EP") || !name.contains("EP"));
    let rp2040 = name == "QFN-56-1EP_7x7mm_P0.4mm_EP3.2x3.2mm" || has("RP2040-QFN-56");
    let deg = if has("TSOT-23") || has("SOT-223") || has("SOT-89") || has("SOT-353") || has("SOT-363") || has("SOT-143") || has("SC-74-6") {
        180
    } else if has("SOT-23") {
        270
    } else if has("SOP-4_") || has("SOP-18_") {
        0
    } else if has("VSSOP-8_3.0x3.0mm_P0.65mm") || has("VSSOP-10_") {
        270
    } else if has("VSSOP-8_") {
        180
    } else if ["LQFP-", "TQFP-", "SOP-", "SOIC-", "SSOP-", "TSSOP-", "HTSSOP-", "DFN-", "TSOP-6", "VSON-8_", "UDFN-10", "USON-10", "QFP-", "MSOP-", "SON-"].iter().any(|p| has(p)) || qfn || generated_qfn || rp2040 {
        270
    } else if has("SO-14") {
        270
    } else if has("CP_EIA-") || ["8x5.4", "8x10.5", "6.3x7.7", "8x6.7", "8x10", "10x10"].iter().any(|s| name.strip_prefix("CP_Elec_").is_some_and(|r| r.starts_with(s) && !r[s.len()..].starts_with(|c: char| c.is_ascii_digit() || c == '.'))) {
        180
    } else if has("USB_C_Receptacle_HRO_TYPE-C-31-M-12") || has("JST_PH_S") || has("JST_GH_SM") {
        180
    } else if has("SW_SPST_B3") || has("TO-277") {
        90
    } else {
        0
    };
    deg as f64
}

/// The rotation JLCPCB's CPL wants for a placed part.
pub fn cpl_rotation(c: &Component) -> f64 {
    let off = rotation_offset(&c.footprint.name);
    let r = if c.bottom() { off - (c.placement.rotation + 180.0) } else { c.placement.rotation + off };
    let r = r.rem_euclid(360.0);
    if r.abs() < 1e-9 || (360.0 - r).abs() < 1e-9 { 0.0 } else { r }
}

/// The middle of the part's pads in board coordinates (its origin when it has no named pads).
pub fn centroid(c: &Component) -> Point {
    let (mut lo, mut hi) = (pt(i64::MAX, i64::MAX), pt(i64::MIN, i64::MIN));
    for i in &c.footprint.items {
        let Kind::Pad(p) = &i.kind else { continue };
        if p.name.is_empty() {
            continue;
        }
        let turned = (p.angle.rem_euclid(180.0) - 90.0).abs() < 1.0;
        let (w, h) = if turned { (p.size.y, p.size.x) } else { (p.size.x, p.size.y) };
        lo = pt(lo.x.min(p.at.x - w / 2), lo.y.min(p.at.y - h / 2));
        hi = pt(hi.x.max(p.at.x + w / 2), hi.y.max(p.at.y + h / 2));
    }
    if lo.x > hi.x {
        return c.placement.at;
    }
    c.placement.apply(pt((lo.x + hi.x) / 2, (lo.y + hi.y) / 2))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_follow_the_community_table() {
        for (name, deg) in [
            ("SOT-23-5", 270.0), ("SOT-23-3", 270.0), ("SOT-223-3_TabPin2", 180.0), ("SOT-363_SC-70-6", 180.0), ("SOT-89-3", 180.0),
            ("SOIC-8_3.9mm_P1.27mm", 270.0), ("TSSOP-16_4.4mm_P0.65mm", 270.0), ("LQFP-48_7x7mm_P0.5mm", 270.0), ("TQFP-32_7x7mm_P0.8mm", 270.0),
            ("QFN-20-1EP_4x4mm_P0.5mm", 270.0), ("QFN-56-1EP_7x7mm_P0.4mm_EP3.2x3.2mm", 270.0), ("RP2040-QFN-56", 270.0), ("QFN-56-1EP_8x8mm_P0.5mm_EP4.5x5.2mm", 0.0), ("USB_C_Receptacle_HRO_TYPE-C-31-M-12", 180.0),
            ("JST_PH_S2B-PH-K_1x02_P2.00mm_Horizontal", 180.0), ("R_0603_1608Metric", 0.0), ("D_SOD-123", 0.0), ("CP_Elec_8x10", 180.0), ("CP_Elec_8x10.5", 180.0), ("CP_Elec_5x5.4", 0.0),
            // coppercraft-parts' IPC generator names.
            ("QFN-36-1EP_EP3.7x3.7mm_6x6mm_P0.5mm", 270.0), ("QFN-16-1EP_EP1.7x1.7mm_3x3mm_P0.5mm", 270.0), ("QFP-32_7x7mm_P0.8mm", 270.0),
            ("MSOP-8_3x3mm_P0.65mm", 270.0), ("SON-8_3x3mm_P0.65mm", 270.0), ("DFN-8-1EP_EP0.9x1.6mm_2x2mm_P0.5mm", 270.0), ("SOIC-8_3.9x4.9mm_P1.27mm", 270.0),
            ("TSSOP-14_4.4x5mm_P0.65mm", 270.0), ("SOT-23-3_P0.95mm", 270.0), ("SOT-223-3_TabPin4", 180.0), ("Chip_0603_1608Metric", 0.0), ("BGA-64_8x8_7x7mm_P0.8mm", 0.0),
        ] {
            assert_eq!(rotation_offset(name), deg, "{name}");
        }
    }

    fn part(footprint: &str, rotation: f64, mirror: bool) -> Component {
        Component { part: Default::default(),
            id: coppercraft_model::Id(1), origin: None, designator: "U1".into(),
            placement: coppercraft_geom::BoardPlacement::from_xf(coppercraft_geom::Placement { at: pt(0, 0), rotation, mirror }),
            footprint: coppercraft_model::pcb::Footprint { name: footprint.into(), ..Default::default() },
            params: vec![], unique_id: String::new(), locked: false,
        }
    }

    #[test]
    fn bottom_parts_are_offset_minus_rotation() {
        assert_eq!(cpl_rotation(&part("SOT-23-5", 90.0, false)), 0.0);
        assert_eq!(cpl_rotation(&part("SOT-23-5", 0.0, true)), 270.0);
        assert_eq!(cpl_rotation(&part("SOT-23-5", 90.0, true)), 180.0);
        assert_eq!(cpl_rotation(&part("R_0603_1608Metric", 90.0, true)), 270.0);
        assert_eq!(cpl_rotation(&part("R_0603_1608Metric", 0.0, true)), 0.0);
    }
}
