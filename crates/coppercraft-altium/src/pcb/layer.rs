//! Altium layer ids.
//!
//! Binary records use a `u8` layer number (1 top, 32 bottom, 2..31 mid layers, 33..38 overlay,
//! paste and solder, 39..54 internal planes, 55 drill guide, 56 keepout, 57..72 mechanical 1..16,
//! 73 drill drawing, 74 multi layer). Newer files also carry a V7 numbering in Board6 and as a
//! `V7_LAYER` name in some property blocks, which extends the mechanical layers to 32.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Layer {
    Top,
    /// Mid layer 1..=30.
    Mid(u8),
    Bottom,
    TopOverlay,
    BottomOverlay,
    TopPaste,
    BottomPaste,
    TopSolder,
    BottomSolder,
    /// Internal plane 1..=16.
    Plane(u8),
    DrillGuide,
    KeepOut,
    /// Mechanical layer 1..=32 (only 1..=16 fit the one byte id).
    Mechanical(u8),
    DrillDrawing,
    MultiLayer,
    /// Any `u8` id this codec does not know, kept so it round-trips.
    Unknown(u8),
}

impl Layer {
    /// From the one byte layer number used by binary records.
    pub fn from_id(id: u8) -> Layer {
        match id {
            1 => Layer::Top,
            2..=31 => Layer::Mid(id - 1),
            32 => Layer::Bottom,
            33 => Layer::TopOverlay,
            34 => Layer::BottomOverlay,
            35 => Layer::TopPaste,
            36 => Layer::BottomPaste,
            37 => Layer::TopSolder,
            38 => Layer::BottomSolder,
            39..=54 => Layer::Plane(id - 38),
            55 => Layer::DrillGuide,
            56 => Layer::KeepOut,
            57..=72 => Layer::Mechanical(id - 56),
            73 => Layer::DrillDrawing,
            74 => Layer::MultiLayer,
            _ => Layer::Unknown(id),
        }
    }

    /// The one byte layer number, or `None` for mechanical layers above 16.
    pub fn id(self) -> Option<u8> {
        Some(match self {
            Layer::Top => 1,
            Layer::Mid(n) => n + 1,
            Layer::Bottom => 32,
            Layer::TopOverlay => 33,
            Layer::BottomOverlay => 34,
            Layer::TopPaste => 35,
            Layer::BottomPaste => 36,
            Layer::TopSolder => 37,
            Layer::BottomSolder => 38,
            Layer::Plane(n) => n + 38,
            Layer::DrillGuide => 55,
            Layer::KeepOut => 56,
            Layer::Mechanical(n) if n <= 16 => n + 56,
            Layer::Mechanical(_) => return None,
            Layer::DrillDrawing => 73,
            Layer::MultiLayer => 74,
            Layer::Unknown(id) => id,
        })
    }

    /// From a V7 layer id as found in `Board6` (`...LAYERID` keys). Ids up to 0xFFFF are the
    /// legacy numbers; `0x0100_00nn` is signal layer `nn`, with `0x0100_FFFF` the bottom;
    /// `0x0101_00nn` internal plane `nn`; `0x0102_00nn` mechanical layer `nn`; `0x0103_00kk` the
    /// legacy id `kk + 27`. All read off real files, which name the layer next to its id.
    pub fn from_v7_id(id: u32) -> Layer {
        match id {
            0..=0xFFFF => Layer::from_id(id as u8),
            0x0100_0001..=0x0100_001F => Layer::from_id((id & 0xFF) as u8),
            0x0100_FFFF => Layer::Bottom,
            0x0101_0001..=0x0101_0010 => Layer::Plane((id & 0xFF) as u8),
            0x0102_0001..=0x0102_0020 => Layer::Mechanical((id & 0xFF) as u8),
            0x0103_0006..=0x0103_002F => Layer::from_id(((id & 0xFF) + 27) as u8),
            _ => Layer::Unknown(0),
        }
    }

    /// From the `V7_LAYER` property value (`TOP`, `MID3`, `MECHANICAL12`, `TOPOVERLAY`, ...).
    pub fn from_v7_name(name: &str) -> Option<Layer> {
        let n = name.trim().to_ascii_uppercase();
        let num = |p: &str| n.strip_prefix(p).and_then(|r| r.parse::<u8>().ok());
        Some(match n.as_str() {
            "TOP" => Layer::Top,
            "BOTTOM" => Layer::Bottom,
            "TOPOVERLAY" => Layer::TopOverlay,
            "BOTTOMOVERLAY" => Layer::BottomOverlay,
            "TOPPASTE" => Layer::TopPaste,
            "BOTTOMPASTE" => Layer::BottomPaste,
            "TOPSOLDER" => Layer::TopSolder,
            "BOTTOMSOLDER" => Layer::BottomSolder,
            "DRILLGUIDE" => Layer::DrillGuide,
            "KEEPOUT" => Layer::KeepOut,
            "DRILLDRAWING" => Layer::DrillDrawing,
            "MULTILAYER" => Layer::MultiLayer,
            _ => {
                if let Some(k) = num("MID").filter(|k| (1..=30).contains(k)) {
                    Layer::Mid(k)
                } else if let Some(k) = num("PLANE").filter(|k| (1..=16).contains(k)) {
                    Layer::Plane(k)
                } else if let Some(k) = num("MECHANICAL").filter(|k| (1..=32).contains(k)) {
                    Layer::Mechanical(k)
                } else {
                    return None;
                }
            }
        })
    }

    /// Altium's default display name.
    pub fn name(self) -> String {
        match self {
            Layer::Top => "Top Layer".into(),
            Layer::Mid(n) => format!("Mid-Layer {n}"),
            Layer::Bottom => "Bottom Layer".into(),
            Layer::TopOverlay => "Top Overlay".into(),
            Layer::BottomOverlay => "Bottom Overlay".into(),
            Layer::TopPaste => "Top Paste".into(),
            Layer::BottomPaste => "Bottom Paste".into(),
            Layer::TopSolder => "Top Solder".into(),
            Layer::BottomSolder => "Bottom Solder".into(),
            Layer::Plane(n) => format!("Internal Plane {n}"),
            Layer::DrillGuide => "Drill Guide".into(),
            Layer::KeepOut => "Keep-Out Layer".into(),
            Layer::Mechanical(n) => format!("Mechanical {n}"),
            Layer::DrillDrawing => "Drill Drawing".into(),
            Layer::MultiLayer => "Multi-Layer".into(),
            Layer::Unknown(id) => format!("Layer {id}"),
        }
    }

    pub fn is_copper(self) -> bool {
        matches!(self, Layer::Top | Layer::Mid(_) | Layer::Bottom | Layer::Plane(_))
    }
}

impl fmt::Display for Layer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip() {
        for id in 1..=74u8 {
            let l = Layer::from_id(id);
            assert_eq!(l.id(), Some(id), "{l}");
        }
        assert_eq!(Layer::from_id(0), Layer::Unknown(0));
        assert_eq!(Layer::from_id(57), Layer::Mechanical(1));
        assert_eq!(Layer::from_id(74), Layer::MultiLayer);
        assert_eq!(Layer::Mechanical(20).id(), None);
    }

    #[test]
    fn v7() {
        assert_eq!(Layer::from_v7_id(0x0100_0001), Layer::Top);
        assert_eq!(Layer::from_v7_id(0x0100_0003), Layer::Mid(2));
        assert_eq!(Layer::from_v7_id(0x0100_FFFF), Layer::Bottom);
        assert_eq!(Layer::from_v7_id(0x0101_0002), Layer::Plane(2));
        assert_eq!(Layer::from_v7_id(0x0102_0011), Layer::Mechanical(17));
        assert_eq!(Layer::from_v7_id(16_973_832), Layer::TopPaste);
        assert_eq!(Layer::from_v7_id(16_973_830), Layer::TopOverlay);
        assert_eq!(Layer::from_v7_name("MID1"), Some(Layer::Mid(1)));
        assert_eq!(Layer::from_v7_name("mechanical12"), Some(Layer::Mechanical(12)));
        assert_eq!(Layer::from_v7_name("nope"), None);
    }
}
