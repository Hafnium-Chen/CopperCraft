//! Records built from nothing, for a PcbDoc written from scratch and for new objects in a file
//! that has no record of that kind to copy. Each record has the length Altium writes and is zero
//! except for what every record needs: no net, polygon or component (0xFFFF), unlocked, and the
//! defaults Altium gives a new object (rules-driven mask and paste, stroke font). Callers set the
//! geometry with the typed setters.

use super::prim::{Prim, kind};
use super::record::{Record, wr};
use super::{Arc, Data, Fill, Layer, OutlineVertex, Pad, PcbDoc, PropRecord, Text, Track, Via, WideString};
use crate::ole::{Compound, Stream};

/// Main subrecord header: layer, flags (unlocked), no net, polygon or component, then 0xFF x 4.
fn main(len: usize) -> Vec<u8> {
    let mut m = vec![0, 0x0C, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF];
    m.resize(len, 0);
    m
}

fn prim(ty: u8, subs: &[Vec<u8>]) -> Prim {
    let mut raw = vec![ty];
    for s in subs {
        raw.extend_from_slice(&(s.len() as u32).to_le_bytes());
        raw.extend_from_slice(s);
    }
    Prim::from_raw(raw)
}

pub fn track() -> Track {
    Track(prim(kind::TRACK, &[main(45)]))
}

pub fn arc() -> Arc {
    Arc(prim(kind::ARC, &[main(56)]))
}

pub fn fill() -> Fill {
    Fill(prim(kind::FILL, &[main(46)]))
}

/// Ten mil in units.
const MIL10: i32 = 100_000;

/// A via with Altium's default thermal relief (4 spokes, 10 mil gap and width), mask expansion
/// from the rules, and the simple (one diameter) stack.
pub fn via() -> Via {
    let mut m = main(299);
    wr(&mut m, 32, &MIL10.to_le_bytes());
    m[36] = 4;
    wr(&mut m, 38, &MIL10.to_le_bytes());
    wr(&mut m, 42, &(2 * MIL10).to_le_bytes());
    wr(&mut m, 46, &(2 * MIL10).to_le_bytes());
    wr(&mut m, 54, &(MIL10 * 4 / 10).to_le_bytes());
    Via(prim(kind::VIA, &[m]))
}

/// Make `v` a simple-stack via: every entry of its per-layer diameter table is its diameter.
pub fn simple_via(v: &mut Via) {
    let d = v.diameter().to_le_bytes();
    let m = v.0.sub_mut(0);
    if m.len() >= 75 + 32 * 4 {
        m[74] = 0;
        for k in 0..32 {
            wr(m, 75 + k * 4, &d);
        }
    }
}

/// A pad named `name`: simple stack, mask and paste from the rules, and the 651 byte
/// size-and-shape block (so rounded rectangles and slots have somewhere to go).
pub fn pad(name: &str) -> Pad {
    let n = &name.as_bytes()[..name.len().min(255)];
    let mut sub0 = vec![n.len() as u8];
    sub0.extend_from_slice(n);
    let mut m = main(170);
    m[101] = 1;
    m[102] = 1;
    Pad(prim(kind::PAD, &[sub0, vec![0], b"\x04|&|0".to_vec(), vec![0], m, vec![0; 651]]))
}

/// Pad stack mode: 0 one shape on every layer, 1 top, middle and bottom.
pub fn set_pad_mode(p: &mut Pad, mode: u8) {
    wr(p.0.sub_mut(4), 62, &[mode]);
}

/// A slotted hole: the hole shape byte and the slot length (units) of the size-and-shape block.
pub fn set_pad_slot(p: &mut Pad, length: i32, rotation: f64) {
    let s = p.0.sub_mut(5);
    if s.len() >= 275 {
        s[262] = 2;
        wr(s, 263, &length.to_le_bytes());
        wr(s, 267, &rotation.to_le_bytes());
    }
}

fn utf16_64(s: &str) -> Vec<u8> {
    let mut b: Vec<u8> = s.encode_utf16().take(31).flat_map(u16::to_le_bytes).collect();
    b.resize(64, 0);
    b
}

/// A stroke font text with string `text`, whose UTF-16 copy is entry `wide` of WideStrings6.
/// `special` marks a component's designator (`Some(true)`) or comment (`Some(false)`).
pub fn text(text: &str, wide: u32, special: Option<bool>) -> Text {
    let mut m = main(232);
    wr(&mut m, 25, &1u16.to_le_bytes());
    m[40] = u8::from(special == Some(false));
    m[41] = u8::from(special == Some(true));
    wr(&mut m, 46, &utf16_64("Arial"));
    wr(&mut m, 115, &wide.to_le_bytes());
    wr(&mut m, 161, &utf16_64("Arial"));
    let mut t = Text(prim(kind::TEXT, &[m, vec![0]]));
    let narrow: String = text.chars().map(|c| if c.is_ascii() { c } else { '?' }).collect();
    t.set_text(&narrow);
    t
}

/// WideStrings6 entry `index` holding `text`.
pub fn wide_string(index: u32, text: &str) -> WideString {
    let mut raw = index.to_le_bytes().to_vec();
    raw.extend_from_slice(&[0; 4]);
    let mut w = WideString::from_raw(raw);
    w.set_text(text);
    w
}

/// One copper or plane layer of a new board, top to bottom.
#[derive(Debug, Clone, PartialEq)]
pub struct CopperLayer {
    /// One byte Altium id: 1 top, 2..=31 mid layers, 32 bottom, 39..=54 planes.
    pub id: u8,
    pub name: String,
    /// Copper thickness, units.
    pub thickness: i32,
    /// The dielectric below this layer (ignored for the last).
    pub dielectric: Dielectric,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Dielectric {
    pub height: i32,
    pub constant: f64,
    pub material: String,
}

impl Default for Dielectric {
    fn default() -> Self {
        Dielectric { height: 126_000, constant: 4.8, material: "FR-4".into() }
    }
}

/// A length the way Altium writes it in property records (`10mil`, `0.5mil`).
pub fn mil(units: i32) -> String {
    let s = format!("{:.4}", f64::from(units) / 10_000.0);
    format!("{}mil", s.trim_end_matches('0').trim_end_matches('.'))
}

/// The legacy layer names Altium keeps after the 74 drawing layers.
const SYSTEM_LAYERS: [&str; 8] = ["Connections", "Background", "DRC Error Markers", "Selections", "Visible Grid 1", "Visible Grid 2", "Pad Holes", "Via Holes"];

/// Board6 properties for a board with `copper` (top to bottom) and `outline`: the legacy layer
/// table (`LAYERn...` for every layer 1..=82, copper chained by `PREV`/`NEXT`), the outline
/// vertices and the origin.
pub fn board_record(copper: &[CopperLayer], outline: &[OutlineVertex]) -> PropRecord {
    let mut kv: Vec<(String, String)> = vec![("RECORD".into(), "Board".into()), ("ORIGINX".into(), "0mil".into()), ("ORIGINY".into(), "0mil".into())];
    for id in 1..=82u8 {
        let pos = copper.iter().position(|c| c.id == id);
        let name = match pos {
            Some(k) => copper[k].name.clone(),
            None if id <= 74 => Layer::from_id(id).name(),
            None => SYSTEM_LAYERS[usize::from(id - 75)].into(),
        };
        let link = |k: Option<usize>| k.and_then(|k| copper.get(k)).map_or(0, |c| c.id).to_string();
        let (prev, next) = match pos {
            Some(k) => (link(k.checked_sub(1)), link(Some(k + 1))),
            None => ("0".into(), "0".into()),
        };
        let l = format!("LAYER{id}");
        kv.push((format!("{l}NAME"), name));
        kv.push((format!("{l}PREV"), prev));
        kv.push((format!("{l}NEXT"), next));
        kv.push((format!("{l}MECHENABLED"), if id == 57 { "TRUE" } else { "FALSE" }.into()));
        let c = pos.map(|k| &copper[k]);
        kv.push((format!("{l}COPTHICK"), mil(c.map_or(14_000, |c| c.thickness))));
        let d = c.map(|c| c.dielectric.clone()).unwrap_or_default();
        kv.push((format!("{l}DIELTYPE"), if pos.is_some_and(|k| k + 1 < copper.len()) { if pos == Some(0) { "1" } else { "2" } } else { "0" }.into()));
        kv.push((format!("{l}DIELCONST"), format!("{:.3}", d.constant)));
        kv.push((format!("{l}DIELHEIGHT"), mil(d.height)));
        kv.push((format!("{l}DIELMATERIAL"), d.material));
    }
    kv.push(("LAYERSETSCOUNT".into(), "1".into()));
    for (i, v) in outline.iter().enumerate() {
        kv.push((format!("KIND{i}"), u8::from(v.arc.is_some()).to_string()));
        kv.push((format!("VX{i}"), mil(v.x)));
        kv.push((format!("VY{i}"), mil(v.y)));
        let a = v.arc.as_ref();
        kv.push((format!("CX{i}"), mil(a.map_or(0, |a| a.cx))));
        kv.push((format!("CY{i}"), mil(a.map_or(0, |a| a.cy))));
        kv.push((format!("SA{i}"), format!("{:.6}", a.map_or(0.0, |a| a.start_angle))));
        kv.push((format!("EA{i}"), format!("{:.6}", a.map_or(0.0, |a| a.end_angle))));
        kv.push((format!("R{i}"), mil(a.map_or(0, |a| a.radius))));
    }
    PropRecord::from_pairs(&kv)
}

/// Every stream a PcbDoc must have (KiCad's importer reports a missing one), in Altium's order.
pub const STREAMS: [&str; 19] = [
    "Board6",
    "Classes6",
    "Nets6",
    "Components6",
    "ComponentBodies6",
    "Dimensions6",
    "Polygons6",
    "Rules6",
    "Arcs6",
    "Pads6",
    "Vias6",
    "Tracks6",
    "Texts6",
    "Fills6",
    "Regions6",
    "ShapeBasedRegions6",
    "WideStrings6",
    "UniqueIDPrimitiveInformation",
    "ExtendedPrimitiveInformation",
];

impl PcbDoc {
    /// An empty PcbDoc: the file headers, `board` as its Board6 record, and every other stream
    /// empty.
    pub fn blank(board: PropRecord) -> PcbDoc {
        let mut c = Compound::default();
        // "PCB 5.0 Binary File" as Altium writes it: a length of 19 and the first 20 bytes of
        // the UTF-16 text.
        let mut fh = 19u32.to_le_bytes().to_vec();
        fh.extend("PCB 5.0 Binary File".encode_utf16().flat_map(u16::to_le_bytes).take(20));
        c.streams.push(Stream { path: "/FileHeader".into(), data: fh });
        let mut six = 19u32.to_le_bytes().to_vec();
        six.extend_from_slice(b"\x13PCB 6.0 Binary File");
        six.extend_from_slice(&5.01f64.to_le_bytes());
        c.streams.push(Stream { path: "/FileHeaderSix".into(), data: six });
        let mut doc = PcbDoc::from_compound(c);
        for name in STREAMS {
            doc.insert_stream(name, Data::decode(name, &[]));
        }
        doc.board_records_mut().push(board);
        doc
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pcb::Primitive;

    #[test]
    fn blank_records_read_back() {
        let mut d = PcbDoc::blank(board_record(
            &[
                CopperLayer { id: 1, name: "Top".into(), thickness: 14_000, dielectric: Dielectric::default() },
                CopperLayer { id: 32, name: "Bottom".into(), thickness: 14_000, dielectric: Dielectric::default() },
            ],
            &[OutlineVertex { x: 0, y: 0, arc: None }, OutlineVertex { x: 100_000, y: 0, arc: None }, OutlineVertex { x: 100_000, y: 100_000, arc: None }],
        ));
        let mut t = track();
        t.set_x2(5000);
        t.set_layer_id(1);
        d.tracks_mut().push(t);
        let mut p = pad("A12");
        p.set_hole(300);
        set_pad_slot(&mut p, 900, 0.0);
        d.pads_mut().push(p);
        let mut v = via();
        v.set_diameter(1234);
        simple_via(&mut v);
        d.vias_mut().push(v);
        d.texts_mut().push(text("Hé", 0, Some(true)));
        d.wide_strings_mut().push(wide_string(0, "Hé"));
        let back = PcbDoc::from_bytes(&d.to_bytes().unwrap()).unwrap();
        assert_eq!(back.copper_layers().iter().map(|l| (l.id, l.name.as_str())).collect::<Vec<_>>(), vec![(1, "Top"), (32, "Bottom")]);
        assert_eq!(back.board_outline().len(), 3);
        assert_eq!((back.tracks()[0].x2(), back.tracks()[0].net(), back.tracks()[0].component()), (5000, None, None));
        assert_eq!(back.pads()[0].name(), "A12");
        assert_eq!(back.pads()[0].size_and_shape().map(|s| (s.hole_shape(), s.slot_size())), Some((2, 900)));
        assert_eq!(back.vias()[0].diameter(), 1234);
        assert_eq!(back.text_string(&back.texts()[0]), "Hé");
        assert_eq!(back.texts()[0].text(), "H?");
        for s in STREAMS {
            assert!(back.compound.stream(&format!("/{s}/Header")).is_some(), "{s} has a header");
        }
    }
}
