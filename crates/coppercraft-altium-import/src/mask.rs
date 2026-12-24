//! Solder mask and paste openings as Altium has them.

use crate::pcb::nm;
use coppercraft_altium::pcb::{self as ap, PcbDoc, Primitive};
use coppercraft_model::pcb::{Sides, ViaMask};

pub(crate) fn of_via(v: &ap::Via) -> ViaMask {
    let (top, bottom) = v.tented();
    ViaMask { open: Sides { top: !top, bottom: !bottom }, expansion: (v.mask_from_rule() == Some(false)).then(|| nm(v.mask_expansion().0)) }
}

/// What the solder mask settings of `d` have that a board here cannot hold.
pub(crate) fn not_kept(d: &PcbDoc) -> Vec<String> {
    let mut out = vec![];
    let uneven = d.vias().iter().filter(|v| v.tented() == (false, false) && v.mask_from_rule() == Some(false) && v.mask_expansion().0 != v.mask_expansion().1).count();
    if uneven > 0 {
        out.push(format!("{uneven} via(s) have a different solder mask expansion on the bottom than on top, which is not imported: the top's is used on both sides, so check those openings in the bottom solder mask file"));
    }
    for r in d.rules().iter().filter(|r| r.get("RULEKIND").as_deref() == Some("SolderMaskExpansion") && r.get_bool("ENABLED") != Some(false)) {
        if ["ISTENTINGTOP", "ISTENTINGBOTTOM"].iter().any(|k| r.get_bool(k) == Some(true)) {
            out.push(format!("the solder mask rule {} covers pads or vias with mask (Tented), which is not imported from a rule: check the solder mask files against Altium", r.get("NAME").unwrap_or_default()));
        }
    }
    out
}
