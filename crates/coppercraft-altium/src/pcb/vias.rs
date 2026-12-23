//! Vias6.
//!
//! Main subrecord: header (13), x, y, diameter, hole size (i32), from layer, to layer (u8),
//! then thermal relief settings and the per layer diameter table, kept opaque.

use super::layer::Layer;
use super::prim::{Primitive, i32_field, prim_type};

prim_type!(Via, super::prim::kind::VIA, 0);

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
        // Every real record seen with flags is 308 bytes, so a shorter one is never given any.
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

    pub fn set_layers(&mut self, from: u8, to: u8) {
        self.patch(29, &[from, to]);
    }
}
