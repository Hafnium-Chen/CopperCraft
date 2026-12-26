//! Vias6.
//!
//! Main subrecord: header (13), x, y, diameter, hole size (i32), from layer, to layer (u8),
//! then thermal relief settings and the per layer diameter table, kept opaque.

use super::layer::Layer;
use super::prim::{Primitive, i32_field, prim_type};
use super::record::rd_i32;

prim_type!(Via, super::prim::kind::VIA, 0, Some(203));

impl Via {
    i32_field!(x, set_x, 13);
    i32_field!(y, set_y, 17);
    i32_field!(diameter, set_diameter, 21);
    i32_field!(hole, set_hole, 25);

    pub fn from_layer_id(&self) -> u8 {
        self.main().get(29).copied().unwrap_or(0)
    }

    pub fn to_layer_id(&self) -> u8 {
        self.main().get(30).copied().unwrap_or(0)
    }

    pub fn from_layer(&self) -> Layer {
        Layer::from_id(self.from_layer_id())
    }

    pub fn to_layer(&self) -> Layer {
        Layer::from_id(self.to_layer_id())
    }

    /// Whether the via has another diameter than [`Self::diameter`] on one of the copper layers
    /// `ids` it has a pad on: a stack mode, then 32 diameters from the top (id 1).
    pub fn uneven(&self, ids: impl IntoIterator<Item = u8>) -> bool {
        let m = self.main();
        let (Some(1..), Some(table)) = (m.get(74), m.get(75..203)) else { return false };
        let (ends, none) = (self.from_layer_id()..=self.to_layer_id(), self.unused_layer_ids());
        ids.into_iter().filter(|id| (1..=32).contains(id) && ends.contains(id) && !none.contains(id)).any(|id| rd_i32(table, 4 * (usize::from(id) - 1)) != self.diameter())
    }

    /// Mid layers (ids 2..=31) this via has no pad on: Altium's "remove unused pad shapes".
    /// After the diameter table come a 7 byte header and one flag per mid layer; a record
    /// without that header has no flags.
    pub fn unused_layer_ids(&self) -> Vec<u8> {
        match self.main().get(203..240) {
            Some(t) if t[..4] == [0x0f, 0, 3, 1] => (2..=31).filter(|id| t[7 + *id as usize - 2] == 1).collect(),
            _ => vec![],
        }
    }

    /// Set the mid layers (ids 2..=31) this via has no pad on; other ids are ignored. A record
    /// with nothing where the flags go gets the header Altium writes. False, with nothing
    /// changed, when flags would be set in a record shorter than Altium's long form or one
    /// holding something else there.
    pub fn set_unused_layer_ids(&mut self, ids: &[u8]) -> bool {
        const HEADER: [u8; 7] = [0x0f, 0, 3, 1, 0, 0, 0];
        // Every real record seen with flags is 308 or 330 bytes, so a shorter one is never given any:
        // see [`Self::set_removed_entry`].
        if !ids.is_empty() && self.main().len() < 308 {
            return false;
        }
        match self.main().get(203..240) {
            Some(t) if t[..4] == HEADER[..4] => {}
            Some(t) if t.iter().all(|&b| b == 0) => self.patch(203, &HEADER),
            _ => return false,
        }
        let flags: [u8; 30] = std::array::from_fn(|k| u8::from(ids.contains(&(k as u8 + 2))));
        self.patch(210, &flags);
        true
    }

    /// Whether the record has the entry of [`Self::set_removed_entry`].
    pub fn has_removed_entry(&self) -> bool {
        self.main().len() >= 263 && self.main()[246..254] == [1, 0, 0, 0, 9, 0, 0, 0]
    }

    /// Give the record the entry Altium writes in a via with pads removed, or take it out (`on`
    /// false): after their number (246) and size (250), 9 bytes with a layer id, the diameter and
    /// a 0. All 5922 such vias of four public boards have this one, and no other simple via does.
    /// They all go from top to bottom, so any other via is left without it.
    pub fn set_removed_entry(&mut self, on: bool) {
        const AT: usize = 254;
        const SIZE: usize = 9;
        let mut m = self.main().to_vec();
        if self.has_removed_entry() {
            m.drain(AT..AT + SIZE);
            m[246..AT].fill(0);
        }
        // The two lengths Altium has been seen to add it to, which it makes 308 and 330.
        if on && (self.from_layer_id(), self.to_layer_id()) == (1, 32) && matches!(m.len(), 299 | 321) && m[246..AT] == [0; 8] {
            (m[246], m[250]) = (1, SIZE as u8);
            let d = self.diameter().to_le_bytes();
            m.splice(AT..AT, [4, 0, 0x80, 1, d[0], d[1], d[2], d[3], 0]);
        }
        if m != self.main() {
            self.0.replace_sub(0, &m);
        }
    }

    /// The solder mask expansion on the board's (top, bottom): the via's own, or with
    /// [`Via::mask_from_rule`] the one Altium last worked out from the rules. A short record has
    /// one for both sides.
    pub fn mask_expansion(&self) -> (i32, i32) {
        let m = self.main();
        let top = if m.len() >= 58 { rd_i32(m, 54) } else { 0 };
        (top, if m.len() >= 246 && self.mask_from_rule() == Some(false) { rd_i32(m, 242) } else { top })
    }

    /// Whether the rules give the mask expansion rather than the via itself; none in a record that
    /// does not say.
    pub fn mask_from_rule(&self) -> Option<bool> {
        self.main().get(66).map(|&m| m != 2)
    }

    /// Give the via its own mask expansion on both sides, or none to follow the rules.
    pub fn set_mask_expansion(&mut self, own: Option<i32>) {
        if self.main().len() < 67 {
            return;
        }
        self.patch(66, &[if own.is_some() { 2 } else { 1 }]);
        let Some(v) = own else { return };
        self.patch(54, &v.to_le_bytes());
        if self.main().len() >= 246 {
            self.patch(242, &v.to_le_bytes());
        }
    }

    /// Say what covers the via, after a change of its mask: Altium follows the tenting flags only of
    /// one whose mask is its own, so a covered via that follows the rules takes over the expansion
    /// they last gave it.
    pub fn own_tenting(&mut self) {
        if self.tented() != (false, false) {
            self.own_mask();
        }
    }

    /// Make the mask the via's own, with the expansion the rules last gave it.
    pub fn own_mask(&mut self) {
        if self.mask_from_rule() == Some(true) {
            self.patch(66, &[2]);
        }
    }

    pub fn set_layers(&mut self, from: u8, to: u8) {
        self.patch(29, &[from, to]);
    }
}
