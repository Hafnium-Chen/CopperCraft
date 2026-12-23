//! The layer stack in the Board6 record. Altium keeps it several times over: the current one as
//! `V9_STACK_LAYERn_*` rows, copies of those rows as `V9_CACHE_LAYERn_*` (same `ID`) and
//! `LAYER_V8_n*` (same `LAYERID`), and the older `LAYERn*` keys chained by `LAYERnNEXT`, where a
//! copper layer also holds the dielectric below it, with the solder masks in `TOP*` and
//! `BOTTOM*`. In 42 public boards the copies always agreed (579 rows in 39 with V9 keys; two more
//! have `LAYER_V8_n*` and no V9 ones). [`Stack::read`] takes the V9 rows, else the V8 ones, else the
//! `LAYERn*` keys, and notes every key a value is kept under, so an edit can go to all of them.

use super::{Layer, PropRecord, units};
use std::collections::HashMap;

/// What a row's dielectric is, by Altium's `DIELTYPE`.
pub const CORE: u8 = 1;
pub const PREPREG: u8 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowKind {
    /// A signal layer or an internal plane.
    Copper(Layer),
    Dielectric,
    /// Solder mask, overlay or paste.
    Side(Layer),
    /// A row whose layer id is none of these.
    Other,
}

/// A value and the keys it is kept under, the one it is read from first. No value when the file
/// does not give one.
#[derive(Debug, Clone, PartialEq)]
pub struct Field<T> {
    pub value: Option<T>,
    pub keys: Vec<String>,
    /// Copies that hold something else, so they are not known to be the same thing.
    pub stale: Vec<String>,
}

impl<T> Field<T> {
    fn none() -> Field<T> {
        Field { value: None, keys: vec![], stale: vec![] }
    }
    /// The keys to write an edit to, and the copies to leave alone.
    pub fn places(&self) -> (&[String], &[String]) {
        (&self.keys, &self.stale)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub kind: RowKind,
    pub name: Field<String>,
    /// Copper thickness, or dielectric or mask height, in Altium units.
    pub thickness: Field<i32>,
    pub constant: Field<f64>,
    pub material: Field<String>,
    pub ply: Field<u8>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Stack {
    /// Top to bottom.
    pub rows: Vec<Row>,
    /// Read from the `V9_STACK_LAYERn_*` or `LAYER_V8_n*` keys.
    pub newer: bool,
}

/// The record's values by key, line breaks and padding trimmed: Altium wraps this record, and the
/// break lands in whichever value it follows.
struct Keys(HashMap<String, String>);

impl Keys {
    fn get(&self, k: &str) -> Option<&str> {
        self.0.get(&format!("%UTF8%{k}")).or_else(|| self.0.get(k)).map(|v| v.trim())
    }
    /// `main`, and those of `copies` the file has.
    fn field<T: PartialEq>(&self, main: Option<String>, copies: impl IntoIterator<Item = String>, parse: impl Fn(&str) -> Option<T>) -> Field<T> {
        let copies: Vec<String> = copies.into_iter().filter(|k| self.get(k).is_some()).collect();
        let read = |k: &String| parse(self.get(k)?);
        let value = main.iter().chain(&copies).find_map(read);
        let (same, stale): (Vec<_>, Vec<_>) = copies.into_iter().partition(|k| read(k) == value);
        Field { value, keys: main.into_iter().chain(same).collect(), stale }
    }
    fn chain(&self) -> Vec<u8> {
        let mut out = vec![];
        let mut id = u8::from(self.get("LAYER1NAME").is_some() || self.get("LAYER1NEXT").is_some());
        while id != 0 && !out.contains(&id) && out.len() < 64 {
            out.push(id);
            id = self.get(&format!("LAYER{id}NEXT")).and_then(|v| v.parse().ok()).unwrap_or(0);
        }
        out
    }
}

fn text(v: &str) -> Option<String> {
    Some(v.to_string()).filter(|v| !v.is_empty())
}

fn number<T: std::str::FromStr>(v: &str) -> Option<T> {
    v.parse().ok()
}

fn row_kind(id: u32) -> RowKind {
    if id >> 16 == 0x0104 {
        return RowKind::Dielectric;
    }
    match Layer::from_v7_id(id) {
        l if l.is_copper() => RowKind::Copper(l),
        l @ (Layer::TopOverlay | Layer::BottomOverlay | Layer::TopPaste | Layer::BottomPaste | Layer::TopSolder | Layer::BottomSolder) => RowKind::Side(l),
        _ => RowKind::Other,
    }
}

/// The older keys of a solder mask.
fn mask_prefix(l: Layer) -> Option<&'static str> {
    match l {
        Layer::TopSolder => Some("TOP"),
        Layer::BottomSolder => Some("BOTTOM"),
        _ => None,
    }
}

impl Stack {
    pub fn read(b: &PropRecord) -> Stack {
        let mut map = HashMap::new();
        for (k, v) in b.pairs() {
            // The first of a repeated key is the one that counts.
            map.entry(k).or_insert(v);
        }
        let keys = Keys(map);
        // Two copper layers make a stack; less is no use, and the older keys may know better.
        for rows in [newer_rows(&keys, true), newer_rows(&keys, false)] {
            let s = Stack { rows, newer: true };
            if s.copper().count() >= 2 {
                return s;
            }
        }
        Stack { rows: older_rows(&keys), newer: false }
    }

    pub fn copper(&self) -> impl Iterator<Item = (Layer, &Row)> {
        self.rows.iter().filter_map(|r| match r.kind {
            RowKind::Copper(l) => Some((l, r)),
            _ => None,
        })
    }

    /// The copper layers the older keys chain together, top to bottom.
    pub fn older_copper(b: &PropRecord) -> Vec<Layer> {
        Keys(b.pairs().into_iter().collect()).chain().into_iter().map(Layer::from_id).collect()
    }
}

/// The rows of the V9 keys or, with `v9` false, the V8 ones, which list the board's other layers too.
fn newer_rows(keys: &Keys, v9: bool) -> Vec<Row> {
    let get = |k: String| keys.get(&k);
    // Where the copies of each row are, by its guid and by its layer id.
    let cached: HashMap<&str, usize> = (0..512).map_while(|j| Some((get(format!("V9_CACHE_LAYER{j}_ID"))?, j))).collect();
    let v8: HashMap<&str, usize> = (0..512).map_while(|j| Some((get(format!("LAYER_V8_{j}LAYERID"))?, j))).collect();
    let prefix = |i: usize| if v9 { format!("V9_STACK_LAYER{i}_") } else { format!("LAYER_V8_{i}") };
    let chain = keys.chain();
    let rows: Vec<(usize, &str, RowKind)> = (0..512)
        .map_while(|i| {
            let id = get(format!("{}LAYERID", prefix(i)))?;
            Some((i, id, id.parse().map_or(RowKind::Other, row_kind)))
        })
        .filter(|&(_, _, kind)| match kind {
            RowKind::Copper(l) => v9 || l.id().is_some_and(|n| chain.contains(&n)),
            RowKind::Other => v9,
            _ => true,
        })
        .collect();
    let mut out = vec![];
    for (at, &(i, id, kind)) in rows.iter().enumerate() {
        let main = prefix(i);
        let mut copies: Vec<String> = vec![];
        if v9 {
            copies.extend(get(format!("{main}ID")).and_then(|g| cached.get(g)).map(|j| format!("V9_CACHE_LAYER{j}_")));
            copies.extend(v8.get(id).map(|j| format!("LAYER_V8_{j}")));
        }
        let old = match kind {
            RowKind::Copper(l) | RowKind::Side(l) => l.id().map(|n| format!("LAYER{n}")),
            _ => None,
        };
        // The older keys hold one dielectric per gap, so they stand for a ply only when it is alone.
        let below = match (kind, at.checked_sub(1).map(|k| rows[k].2), rows.get(at + 1).map(|r| r.2)) {
            (RowKind::Dielectric, Some(RowKind::Copper(l)), Some(RowKind::Copper(_))) => l.id().map(|n| format!("LAYER{n}DIEL")),
            (RowKind::Side(l), ..) => mask_prefix(l).map(str::to_string),
            _ => None,
        };
        let k = |s: &str| (Some(format!("{main}{s}")), copies.iter().map(|c| format!("{c}{s}")).collect::<Vec<_>>());
        let with = |(m, mut c): (Option<String>, Vec<String>), old: Option<String>| {
            c.extend(old);
            (m, c)
        };
        let older = |p: &Option<String>, s: &str| p.as_ref().map(|p| format!("{p}{s}"));
        let (name, copper) = (with(k("NAME"), older(&old, "NAME")), matches!(kind, RowKind::Copper(_)));
        let thickness = if copper { with(k("COPTHICK"), older(&old, "COPTHICK")) } else { with(k("DIELHEIGHT"), older(&below, "HEIGHT")) };
        let (constant, material, ply) = (with(k("DIELCONST"), older(&below, "CONST")), with(k("DIELMATERIAL"), older(&below, "MATERIAL")), with(k("DIELTYPE"), older(&below, "TYPE")));
        out.push(Row {
            kind,
            name: keys.field(name.0, name.1, text),
            thickness: keys.field(thickness.0, thickness.1, units::parse_length),
            constant: keys.field(constant.0, constant.1, number),
            material: keys.field(material.0, material.1, text),
            ply: keys.field(ply.0, ply.1, number),
        });
    }
    out
}

fn older_rows(keys: &Keys) -> Vec<Row> {
    let chain = keys.chain();
    let dielectric = |kind, p: String| Row {
        kind,
        name: Field::none(),
        thickness: keys.field(Some(format!("{p}HEIGHT")), [], units::parse_length),
        constant: keys.field(Some(format!("{p}CONST")), [], number),
        material: keys.field(Some(format!("{p}MATERIAL")), [], text),
        ply: keys.field(Some(format!("{p}TYPE")), [], number),
    };
    let mut out = vec![];
    if chain.is_empty() {
        return out;
    }
    out.push(dielectric(RowKind::Side(Layer::TopSolder), "TOP".into()));
    for (i, &id) in chain.iter().enumerate() {
        out.push(Row {
            kind: RowKind::Copper(Layer::from_id(id)),
            name: keys.field(Some(format!("LAYER{id}NAME")), [], text),
            thickness: keys.field(Some(format!("LAYER{id}COPTHICK")), [], units::parse_length),
            constant: Field::none(),
            material: Field::none(),
            ply: Field::none(),
        });
        if i + 1 < chain.len() {
            out.push(dielectric(RowKind::Dielectric, format!("LAYER{id}DIEL")));
        }
    }
    out.push(dielectric(RowKind::Side(Layer::BottomSolder), "BOTTOM".into()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOP: u32 = 0x0100_0001;
    const PLANE: u32 = 0x0101_0001;
    const BOTTOM: u32 = 0x0100_FFFF;

    fn v9(rows: &[(u32, &str, &[(&str, &str)])]) -> Vec<(String, String)> {
        let mut kv = vec![];
        for (i, (id, name, more)) in rows.iter().enumerate() {
            let mut put = |k: &str, v: String| kv.push((format!("V9_STACK_LAYER{i}_{k}"), v));
            put("ID", format!("{{G{i}}}"));
            put("NAME", (*name).into());
            put("LAYERID", id.to_string());
            more.iter().for_each(|(k, v)| put(k, (*v).into()));
        }
        kv
    }

    #[test]
    fn v9_rows_with_two_plies_and_their_copies() {
        let mut kv = v9(&[
            (0x0103_000A, "Top Solder", &[("DIELHEIGHT", "0.5mil"), ("DIELMATERIAL", "Resist"), ("DIELCONST", "3.5")]),
            (TOP, "Top", &[("COPTHICK", "1.4mil")]),
            (0x0104_0001, "PP", &[("DIELHEIGHT", "4mil"), ("DIELMATERIAL", "FR-4\r"), ("DIELTYPE", "2")]),
            (PLANE, "GND", &[("COPTHICK", "0.7mil")]),
            (0x0104_0002, "A", &[("DIELHEIGHT", "4mil")]),
            (0x0104_0003, "B", &[("DIELHEIGHT", "5mil")]),
            (BOTTOM, "Bottom", &[]),
        ]);
        kv.push(("V9_CACHE_LAYER0_ID".into(), "{G2}".into()));
        kv.push(("V9_CACHE_LAYER0_DIELHEIGHT".into(), "4mil".into()));
        kv.push(("LAYER1DIELHEIGHT".into(), "4mil".into()));
        kv.push(("LAYER39DIELHEIGHT".into(), "9mil".into()));
        kv.push(("TOPHEIGHT".into(), "0.5mil".into()));
        let s = Stack::read(&PropRecord::from_pairs(&kv));
        assert!(s.newer);
        assert_eq!(s.copper().map(|c| c.0).collect::<Vec<_>>(), [Layer::Top, Layer::Plane(1), Layer::Bottom]);
        assert_eq!(s.rows[0].kind, RowKind::Side(Layer::TopSolder));
        assert_eq!(s.rows[0].thickness, Field { value: Some(5_000), keys: vec!["V9_STACK_LAYER0_DIELHEIGHT".into(), "TOPHEIGHT".into()], stale: vec![] });
        assert_eq!((s.rows[2].material.value.as_deref(), s.rows[2].ply.value), (Some("FR-4"), Some(PREPREG)));
        assert_eq!(s.rows[2].thickness.keys, ["V9_STACK_LAYER2_DIELHEIGHT", "V9_CACHE_LAYER0_DIELHEIGHT", "LAYER1DIELHEIGHT"]);
        // Two plies share one older key, which belongs to neither.
        assert_eq!(s.rows[4].thickness.keys, ["V9_STACK_LAYER4_DIELHEIGHT"]);
        assert_eq!(s.rows[6].thickness.value, None);
    }

    #[test]
    fn v8_rows_when_there_are_no_v9_ones_and_a_copy_that_differs_is_set_apart() {
        let mut kv: Vec<(String, String)> = vec![];
        let rows: [(u32, &str, &str); 6] = [(0x0103_0008, "Paste", ""), (TOP, "Top", ""), (0x0104_0001, "D", "10mil"), (0x0100_0002, "Unused", ""), (BOTTOM, "Bottom", ""), (0x0102_0001, "Mechanical 1", "")];
        for (i, (id, name, height)) in rows.iter().enumerate() {
            kv.push((format!("LAYER_V8_{i}NAME"), (*name).into()));
            kv.push((format!("LAYER_V8_{i}LAYERID"), id.to_string()));
            kv.push((format!("LAYER_V8_{i}DIELHEIGHT"), (*height).into()));
        }
        kv.extend([("LAYER1NAME", "Top"), ("LAYER1NEXT", "32"), ("LAYER1DIELHEIGHT", "12mil"), ("LAYER32NAME", "Bottom"), ("LAYER32NEXT", "0")].map(|(k, v)| (k.into(), v.into())));
        let s = Stack::read(&PropRecord::from_pairs(&kv));
        assert_eq!(s.copper().map(|c| c.0).collect::<Vec<_>>(), [Layer::Top, Layer::Bottom]);
        assert!(s.newer && s.rows.iter().all(|r| r.kind != RowKind::Other));
        let d = &s.rows.iter().find(|r| r.kind == RowKind::Dielectric).unwrap().thickness;
        assert_eq!(*d, Field { value: Some(100_000), keys: vec!["LAYER_V8_2DIELHEIGHT".into()], stale: vec!["LAYER1DIELHEIGHT".into()] });
    }

    #[test]
    fn older_keys_when_there_is_no_v9_stack() {
        let r = PropRecord::from_pairs(&[("LAYER1NAME", "Top"), ("LAYER1NEXT", "32"), ("LAYER1DIELHEIGHT", "60mil"), ("LAYER1DIELTYPE", "1"), ("LAYER32NAME", "Bot"), ("LAYER32NEXT", "0"), ("BOTTOMHEIGHT", "0.4mil")]);
        let s = Stack::read(&r);
        assert!(!s.newer);
        assert_eq!(s.rows.iter().map(|r| r.kind).collect::<Vec<_>>(), [RowKind::Side(Layer::TopSolder), RowKind::Copper(Layer::Top), RowKind::Dielectric, RowKind::Copper(Layer::Bottom), RowKind::Side(Layer::BottomSolder)]);
        assert_eq!((s.rows[2].thickness.value, s.rows[2].ply.value), (Some(600_000), Some(CORE)));
        assert_eq!((s.rows[0].thickness.value, s.rows[4].thickness.value), (None, Some(4_000)));
        assert!(Stack::read(&PropRecord::from_pairs(&[("RECORD", "Board")])).rows.is_empty());
    }
}
