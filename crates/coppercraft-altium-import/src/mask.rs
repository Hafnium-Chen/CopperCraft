//! Solder mask and paste openings as Altium has them.

use crate::pcb::nm;
use coppercraft_altium::pcb::{self as ap, PcbDoc, Primitive};
use coppercraft_model::expansion::Expansions;
use coppercraft_model::pcb::{Board, Component, Expansion, Item, Kind, Layer, RuleKind, Sides, ViaMask};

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

/// Altium keeps in each pad and via the expansion it last worked out from the rules, and its own
/// fab files use that where the rule is now switched off. No enabled rule gives it here, so each
/// takes it as its own. Returns what to tell the user.
pub(crate) fn keep_worked_out(d: &PcbDoc, b: &mut Board) -> Option<String> {
    let off: Vec<_> = b.rules.iter().filter(|r| !r.enabled() && [RuleKind::SolderMaskExpansion, RuleKind::PasteMaskExpansion].contains(&r.kind())).collect();
    let has = |k: RuleKind| off.iter().any(|r| r.kind() == k);
    let (mask, paste) = (has(RuleKind::SolderMaskExpansion), has(RuleKind::PasteMaskExpansion));
    if off.is_empty() {
        return None;
    }
    let names = off.iter().map(|r| r.name()).collect::<Vec<_>>().join(", ");
    let rules = Expansions::of(b);
    // What item `i` takes, of the mask and the paste.
    let of = |i: &Item, part: Option<&Component>| -> Option<Expansion> {
        let k = i.origin.as_ref()?.index as usize;
        let (m, p) = match &i.kind {
            Kind::Pad(p) if matches!(p.layer, Layer::Copper(_) | Layer::MultiLayer) => d.pads().get(k)?.expansions(),
            Kind::Via(v) if !v.mask.open.is_none() => (d.vias().get(k)?.mask_expansion().0, 0),
            _ => return None,
        };
        let now = rules.of_item(i, part);
        let take = |off: bool, now: Option<_>, v: i32| (off && now.is_none()).then(|| nm(v));
        let e = Expansion { mask: take(mask, now.mask, m), paste: take(paste, now.paste, p).filter(|&p| p != 0), ..Default::default() };
        (!e.is_empty()).then_some(e)
    };
    let free: Vec<_> = b.items.iter().map(|i| of(i, None)).collect();
    let parts: Vec<Vec<_>> = b.components.iter().map(|c| c.footprint.items.iter().map(|i| of(i, Some(c))).collect()).collect();
    let mut n = 0;
    let mut set = |i: &mut Item, e: Expansion| {
        n += 1;
        match &mut i.kind {
            Kind::Pad(p) => (p.expansion.mask, p.expansion.paste) = (p.expansion.mask.or(e.mask), p.expansion.paste.or(e.paste)),
            Kind::Via(v) => v.mask.expansion = e.mask,
            _ => {}
        }
    };
    for (i, e) in free.into_iter().enumerate().filter_map(|(i, e)| Some((i, e?))) {
        set(&mut b.items[i], e);
    }
    for (c, i, e) in parts.into_iter().enumerate().flat_map(|(c, v)| v.into_iter().enumerate().filter_map(move |(i, e)| Some((c, i, e?)))) {
        set(&mut b.components[c].footprint.items[i], e);
    }
    (n > 0).then(|| format!("rules switched off in Altium ({names}) set the solder mask or paste of {n} pad(s) and via(s). Altium's fab files still use what it last worked out from them, so each now has that as its own expansion, and switching the rule on does not change it"))
}
