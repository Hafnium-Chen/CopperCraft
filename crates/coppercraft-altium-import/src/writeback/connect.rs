//! What Altium keeps in each pad and via of the rules that apply to it: how it joins an internal
//! plane, its gap to one, and its paste and solder mask expansion. Each value has a byte that says
//! where it is from: 0 not set, 1 a rule, 2 set by hand.

use super::Owner;
use coppercraft_altium::pcb::{self as ap, PcbDoc, Primitive};
use coppercraft_model::pcb::{Board, Item, Kind};
use coppercraft_model::rules::{Rule, RuleKind, of_kind};
use coppercraft_shapes::{Copper, Info, Nets};

/// One mil in Altium's units.
const MIL: i32 = 10_000;

/// The rules of a board that its pads and vias keep values of, best priority first.
pub(super) struct Rules<'a> {
    board: &'a Board,
    nets: Nets,
    copper: Copper,
    connect: Vec<&'a Rule>,
    clearance: Vec<&'a Rule>,
    paste: Vec<&'a Rule>,
    mask: Vec<&'a Rule>,
}

/// The values of one pad or via, in Altium's units. Altium's defaults where no rule applies.
struct Values {
    direct: bool,
    width: i32,
    entries: u16,
    gap: i32,
    expansion: i32,
    clearance: i32,
    paste: i32,
    mask: i32,
    /// The mask rule covers a side.
    tents: bool,
}

impl<'a> Rules<'a> {
    pub(super) fn of(board: &'a Board) -> Rules<'a> {
        let of = |kind| of_kind(&board.rules, &kind);
        Rules {
            board,
            nets: Nets::of(board),
            copper: Copper::of(board),
            connect: of(RuleKind::PlaneConnect),
            clearance: of(RuleKind::PlaneClearance),
            paste: of(RuleKind::PasteMaskExpansion),
            mask: of(RuleKind::SolderMaskExpansion),
        }
    }

    fn values(&self, it: &Item, owner: Option<Owner>) -> Values {
        let info = Info::item(self.board, &self.nets, &self.copper, it, owner.map(|o| o.c));
        let first = |rules: &[&'a Rule]| rules.iter().copied().find(|r| r.applies(&info, None));
        let length = |rule: Option<&Rule>, key: &str, other: i32| rule.and_then(|r| r.length(key)).map_or(other, |l| ap::nm_to_units(l.0));
        let connect = first(&self.connect);
        // Newer rules have a value for pads and one for vias in place of one for both.
        let own = if matches!(it.kind, Kind::Via(_)) { "VIA." } else { "PAD." };
        let key = |k: &str| Some(format!("{own}{k}")).filter(|o| connect.is_some_and(|r| r.get(o).is_some())).unwrap_or_else(|| k.into());
        let text = |k: &str| connect.and_then(|r| r.get(&key(k)));
        Values {
            direct: text("PLANECONNECTSTYLE").is_some_and(|s| s.eq_ignore_ascii_case("Direct")),
            width: length(connect, &key("RELIEFCONDUCTORWIDTH"), 10 * MIL),
            entries: text("RELIEFENTRIES").and_then(|n| n.trim().parse().ok()).unwrap_or(4),
            gap: length(connect, &key("RELIEFAIRGAP"), 10 * MIL),
            expansion: length(connect, &key("RELIEFEXPANSION"), 20 * MIL),
            clearance: length(first(&self.clearance), "CLEARANCE", 20 * MIL),
            paste: length(first(&self.paste), "EXPANSION", 0),
            mask: length(first(&self.mask), "EXPANSION", 4 * MIL),
            tents: first(&self.mask).is_some_and(|r| !crate::mask::tents(r).is_none()),
        }
    }

    /// Give the file's last pad or via, written for `it`, the values of its rules. One set by hand stays.
    pub(super) fn fill(&self, doc: &mut PcbDoc, it: &Item, owner: Option<Owner>) {
        match &it.kind {
            Kind::Pad(p) => {
                let v = self.values(it, owner);
                let Some(t) = doc.pads_mut().last_mut() else { return };
                // Only a pad with a hole can join an internal plane, and not a bare hole: no plating, no net.
                let joins = u8::from(p.hole.as_ref().is_some_and(|h| h.plated || it.net.is_some()));
                t.patch(67, &[if joins == 0 { 0 } else { 1 + u8::from(v.direct) }]);
                t.patch(68, &v.width.to_le_bytes());
                t.patch(72, &v.entries.to_le_bytes());
                for (at, x) in [(74, v.gap), (78, v.expansion), (82, v.clearance)] {
                    t.patch(at, &x.to_le_bytes());
                }
                t.patch(96, &[joins, 1, 1, 1, 1]);
                if p.expansion.paste.is_none() {
                    t.patch(86, &v.paste.to_le_bytes());
                }
                let mask = p.expansion.mask.map_or(v.mask, ap::nm_to_units);
                t.patch(90, &mask.to_le_bytes());
                t.patch(121, &mask.to_le_bytes());
            }
            Kind::Via(via) => {
                let v = self.values(it, owner);
                let Some(t) = doc.vias_mut().last_mut() else { return };
                t.patch(31, &[if v.direct { 2 } else { 0 }]);
                t.patch(36, &v.entries.to_le_bytes());
                for (at, x) in [(32, v.width), (38, v.gap), (42, v.expansion), (46, v.clearance)] {
                    t.patch(at, &x.to_le_bytes());
                }
                t.patch(60, &[u8::from(v.direct), 1, 1, 1, 1]);
                if via.mask.expansion.is_none() {
                    // A rule that closes the mask takes no more than the via's size off it.
                    let mask = v.mask.max(-ap::nm_to_units(via.diameter));
                    t.patch(66, &[1]);
                    t.patch(54, &mask.to_le_bytes());
                    t.patch(242, &mask.to_le_bytes());
                    t.own_tenting();
                    if v.tents {
                        t.own_mask();
                    }
                }
            }
            _ => {}
        }
    }
}
