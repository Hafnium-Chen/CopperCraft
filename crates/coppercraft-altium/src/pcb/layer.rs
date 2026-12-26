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
    /// legacy id `kk + 27` for the overlays, paste and solder, then drill guide, keep-out, drill
    /// drawing and multi-layer (what follows is colours, not layers). All read off real files, which name the layer next to its id.
    pub fn from_v7_id(id: u32) -> Layer {
        match id {
            0..=0xFFFF => Layer::from_id(id as u8),
            0x0100_0001..=0x0100_001F => Layer::from_id((id & 0xFF) as u8),
            0x0100_FFFF => Layer::Bottom,
            0x0101_0001..=0x0101_0010 => Layer::Plane((id & 0xFF) as u8),
            0x0102_0001..=0x0102_0020 => Layer::Mechanical((id & 0xFF) as u8),
            0x0103_0006..=0x0103_000B => Layer::from_id(((id & 0xFF) + 27) as u8),
            0x0103_000C => Layer::DrillGuide,
            0x0103_000D => Layer::KeepOut,
            0x0103_000E => Layer::DrillDrawing,
            0x0103_000F => Layer::MultiLayer,
            _ => Layer::Unknown(0),
        }
    }

    /// The byte a record has for this layer: Mechanical 17 to 32 share that of 16, and the record's
    /// V7 id or `V7_LAYER` name tells them apart.
    pub fn byte(self) -> u8 {
        self.id().unwrap_or(72)
    }

    /// One number for any layer, which [`Layer::from_v7_id`] reads: the one byte id, or the V7 id
    /// of a layer without its own.
    pub fn number(self) -> Option<u32> {
        self.id().map(u32::from).or_else(|| self.v7_id())
    }

    /// The V7 layer id, as [`Layer::from_v7_id`] reads it; none for a layer this codec does not know.
    pub fn v7_id(self) -> Option<u32> {
        let id = |l: Layer| l.id().map(u32::from);
        Some(match self {
            Layer::Top | Layer::Mid(_) => 0x0100_0000 + id(self)?,
            Layer::Bottom => 0x0100_FFFF,
            Layer::Plane(n) => 0x0101_0000 + u32::from(n),
            Layer::Mechanical(n) => 0x0102_0000 + u32::from(n),
            Layer::DrillGuide => 0x0103_000C,
            Layer::KeepOut => 0x0103_000D,
            Layer::DrillDrawing => 0x0103_000E,
            Layer::MultiLayer => 0x0103_000F,
            Layer::Unknown(_) => return None,
            _ => 0x0103_0000 + id(self)? - 27,
        })
    }

    /// The layers the board's saved 2D view does not show. `set` is the newer list of layer ids by
    /// group (`Signal.All~0_Signal.Include~...,16777217=1_...`, where `All~0` shows only what
    /// `Include` lists and `All~-1` everything but what `Exclude` lists); `toggles` the older
    /// string, one `0` or `1` per one byte layer number, read when there is no `set`.
    pub fn hidden(set: Option<&str>, toggles: Option<&str>) -> Vec<Layer> {
        let all = (1..=74).map(Layer::from_id).chain((17..=32).map(Layer::Mechanical));
        let Some(set) = set.filter(|s| s.contains(".All~")) else {
            return all.filter(|l| l.id().and_then(|i| toggles?.as_bytes().get(usize::from(i) - 1)) == Some(&b'0')).collect();
        };
        let group = |l: &Layer| match l {
            Layer::Top | Layer::Mid(_) | Layer::Bottom => "Signal",
            Layer::Plane(_) => "Internal",
            Layer::Mechanical(_) => "Mechanical",
            _ => "Standard",
        };
        let value = |g: &str, key: &str| set.split('_').find_map(|p| p.strip_prefix(g)?.strip_prefix(key)?.strip_prefix('~'));
        let listed = |g: &str, key: &str| -> Vec<Layer> {
            let on = |p: &str| p.strip_suffix("=1").and_then(|id| id.parse().ok()).map(Layer::from_v7_id);
            value(g, key).map(|v| v.split(',').filter_map(on).collect()).unwrap_or_default()
        };
        let groups = ["Signal", "Internal", "Mechanical", "Standard"].map(|g| {
            let every = value(g, ".All").map(|v| v != "0");
            (g, every, listed(g, if every == Some(true) { ".Exclude" } else { ".Include" }))
        });
        all.filter(|l| groups.iter().any(|(g, every, list)| *g == group(l) && every.is_some_and(|every| every == list.contains(l)))).collect()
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
            assert_eq!(l.v7_id().map(Layer::from_v7_id), Some(l), "{l}");
        }
        assert_eq!(Layer::from_id(0), Layer::Unknown(0));
        assert_eq!(Layer::from_id(57), Layer::Mechanical(1));
        assert_eq!(Layer::from_id(74), Layer::MultiLayer);
        assert_eq!(Layer::Mechanical(20).id(), None);
        assert_eq!(Layer::Mechanical(20).v7_id(), Some(0x0102_0014));
        assert_eq!((Layer::Mechanical(20).byte(), Layer::Mechanical(20).number().map(Layer::from_v7_id)), (72, Some(Layer::Mechanical(20))));
        assert_eq!((Layer::Mid(1).v7_id(), Layer::BottomOverlay.v7_id(), Layer::Unknown(0).v7_id()), (Some(0x0100_0002), Some(0x0103_0007), None));
    }

    #[test]
    fn hidden_layers_are_read_from_either_list() {
        let set = "Signal.All~0_Signal.Include~SerializeLayerHash.Version=2,ClassName=TLayerHash,16777217=1,16842751=1_Mechanical.All~-1_Mechanical.Exclude~SerializeLayerHash.Version=2,ClassName=TLayerHash,16908302=1,16908319=1_Internal.All~-1_Standard.All~-1_Standard.Exclude~ClassName=TLayerHash,16973830=1,16973850=1_Dielectric.All~0";
        let hidden = Layer::hidden(Some(set), Some("0"));
        assert_eq!(hidden.iter().filter(|l| matches!(l, Layer::Mid(_))).count(), 30);
        let rest: Vec<_> = hidden.into_iter().filter(|l| !matches!(l, Layer::Mid(_))).collect();
        assert_eq!(rest, [Layer::TopOverlay, Layer::Mechanical(14), Layer::Mechanical(31)]);
        // The older string has no word on the layers past its end.
        assert_eq!(Layer::hidden(None, Some("101")), [Layer::Mid(1)]);
        assert_eq!(Layer::hidden(None, None), []);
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
        assert_eq!([12, 13, 14, 15, 16].map(|k| Layer::from_v7_id(0x0103_0000 + k)), [Layer::DrillGuide, Layer::KeepOut, Layer::DrillDrawing, Layer::MultiLayer, Layer::Unknown(0)]);
        assert_eq!(Layer::from_v7_name("MID1"), Some(Layer::Mid(1)));
        assert_eq!(Layer::from_v7_name("mechanical12"), Some(Layer::Mechanical(12)));
        assert_eq!(Layer::from_v7_name("nope"), None);
    }
}
