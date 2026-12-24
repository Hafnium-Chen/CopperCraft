//! What one Altium file or project lost or changed against another, down to each attribute.
//!
//! This is the measure for the round trip through CopperCraft. It reads both sides with the raw
//! codecs of this crate, never through the design model, so it cannot share a blind spot with the
//! importer. Every stream of a SchDoc or PcbDoc is accounted for:
//!
//! * a record stream becomes records with named attributes, paired by unique id where there is one
//!   and otherwise by owner, kind, name and position (see [`pair`]);
//! * bytes of a binary record we have no name for are compared one by one, as `byte N`;
//! * a stream we do not parse is compared as bytes and reported as such.
//!
//! Numbers that point at another record (net, component, owner, font) are compared by what they
//! point at. Sheet attribute names are read without regard to capitals, as Altium does: that is the
//! only thing not counted. Any other difference known to mean nothing is still counted,
//! with its reason: see [`HARMLESS`].

mod fields;
mod files;
mod pair;
mod pcb;
mod prj;
mod record;
mod sch;
mod summary;

pub use files::{document, project};
pub use summary::{Change, Comparison, Example, Group, Tally};

/// Why a difference is not a loss: a short id and the reason. Anything not on this list is a loss.
pub const HARMLESS: &[(&str, &str)] = &[
    ("record order", "a board stream is a set of objects: they name each other by number, and those numbers are followed"),
    ("record number", "the number points at another place in the file, but at the same net, part, owner or font"),
    ("record count", "the count in a Header stream matches the records of its own file, and those are compared one by one"),
    ("empty stream", "a stream with no records holds nothing, and Altium's own files leave out the ones their version does not know"),
    ("number form", "the same number written another way, such as 10mil and 10.0000mil"),
    ("zero left out", "Altium leaves a zero or a false out of a sheet record, so leaving it out and writing it mean the same"),
    ("plain copy", "Altium keeps a plain copy beside a %UTF8% text, and the text itself is the same"),
    ("compression", "the compressed bytes differ, but the contents are compared on their own"),
    ("after the end", "Altium leaves old memory in a fixed-length name after the character that ends it"),
    ("section number", "a numbered project section is known by its contents; the number only counts them"),
    ("generated folder", "Altium makes the files in History, Project Logs, Project Outputs and Previews folders itself"),
];

/// The reason text of a rule of [`HARMLESS`].
pub fn reason(id: &str) -> Option<&'static str> {
    HARMLESS.iter().find(|h| h.0 == id).map(|h| h.1)
}
