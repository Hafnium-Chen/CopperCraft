//! Lossless codec for Altium schematic files (SchDoc and SchLib).
//!
//! Both file types are OLE compound files (see [`crate::ole`]) whose interesting streams are
//! *record streams*: a sequence of records, each prefixed by a little-endian `u32` whose low 24
//! bits are the payload length and whose high byte is a type flag (0 = text, 1 = binary).
//!
//! Text payloads are `|KEY=VALUE|KEY=VALUE|...` followed by a NUL byte. Binary payloads (for
//! example SchLib pins) are kept as opaque bytes.
//!
//! Losslessness is the design rule: every [`Record`] keeps its raw payload bytes and only
//! regenerates them when a field is edited through [`Record::set`]. Bytes that do not parse as
//! records at the end of a stream are kept in [`RecordStream::trailing`].

use crate::ole::Compound;
use crate::{Error, Result};
use std::path::Path;

/// Record flag byte for text records.
pub const FLAG_TEXT: u8 = 0;
/// Record flag byte for binary records.
pub const FLAG_BINARY: u8 = 1;

/// One schematic record: a flag byte plus the payload exactly as stored.
#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    /// High byte of the record header (0 text, 1 binary, other values kept verbatim).
    pub flags: u8,
    /// Raw payload bytes, including the trailing NUL of text records.
    payload: Vec<u8>,
    /// Parsed `KEY=VALUE` pairs (text records only); values are raw bytes.
    fields: Vec<(String, Vec<u8>)>,
    /// Whether the original text ended with a `|` before the NUL (kept when re-encoding).
    trailing_pipe: bool,
    /// Whether the payload ended with a NUL (kept when re-encoding).
    nul: bool,
}

impl Record {
    /// Build a record from a flag byte and raw payload, parsing text records into fields.
    pub fn from_payload(flags: u8, payload: Vec<u8>) -> Self {
        let mut rec = Record { flags, payload, fields: vec![], trailing_pipe: false, nul: false };
        if flags == FLAG_TEXT {
            rec.parse();
        }
        rec
    }

    /// Build a new text record from fields.
    pub fn new_text(fields: Vec<(String, Vec<u8>)>) -> Self {
        let mut rec = Record { flags: FLAG_TEXT, payload: vec![], fields, trailing_pipe: true, nul: true };
        rec.rebuild();
        rec
    }

    fn parse(&mut self) {
        let mut body = self.payload.as_slice();
        self.nul = body.last() == Some(&0);
        if self.nul {
            body = &body[..body.len() - 1];
        }
        self.trailing_pipe = body.last() == Some(&b'|');
        self.fields = body
            .split(|&b| b == b'|')
            .filter(|p| !p.is_empty())
            .map(|p| match p.iter().position(|&b| b == b'=') {
                Some(i) => (String::from_utf8_lossy(&p[..i]).into_owned(), p[i + 1..].to_vec()),
                None => (String::from_utf8_lossy(p).into_owned(), Vec::new()),
            })
            .collect();
    }

    fn rebuild(&mut self) {
        let mut out = Vec::new();
        for (k, v) in &self.fields {
            out.push(b'|');
            out.extend_from_slice(k.as_bytes());
            out.push(b'=');
            out.extend_from_slice(v);
        }
        if self.trailing_pipe {
            out.push(b'|');
        }
        if self.nul {
            out.push(0);
        }
        self.payload = out;
    }

    /// True for text (`|KEY=VALUE|`) records.
    pub fn is_text(&self) -> bool {
        self.flags == FLAG_TEXT
    }

    /// The raw payload as stored.
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }

    /// All fields in file order, with key case, duplicates and raw value bytes preserved.
    pub fn fields(&self) -> &[(String, Vec<u8>)] {
        &self.fields
    }

    /// Raw value of the first field whose key equals `key` ignoring ASCII case.
    pub fn get(&self, key: &str) -> Option<&[u8]> {
        self.fields.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.as_slice())
    }

    /// Text value for display: the `%UTF8%KEY` duplicate if present, else the plain value
    /// decoded as Windows-1252.
    pub fn get_str(&self, key: &str) -> Option<String> {
        if let Some(v) = self.get(&format!("%UTF8%{key}")) {
            return Some(String::from_utf8_lossy(v).into_owned());
        }
        self.get(key).map(decode_cp1252)
    }

    /// Integer value of a field (leading/trailing spaces ignored).
    pub fn get_i64(&self, key: &str) -> Option<i64> {
        self.get_str(key)?.trim().parse().ok()
    }

    /// Field `key` as the count of numbered fields such as `X1`, `X2`. The file is not trusted: the
    /// count is never more than the record has fields.
    pub fn count(&self, key: &str) -> i64 {
        self.get_i64(key).unwrap_or(0).clamp(0, self.fields.len() as i64)
    }

    /// Floating point value of a field.
    pub fn get_f64(&self, key: &str) -> Option<f64> {
        self.get_str(key)?.trim().parse().ok()
    }

    /// Boolean flag (`T` or `TRUE` is true), `None` when absent.
    pub fn get_bool(&self, key: &str) -> Option<bool> {
        let v = self.get_str(key)?;
        Some(v.eq_ignore_ascii_case("T") || v.eq_ignore_ascii_case("TRUE"))
    }

    /// Set a field, replacing the first match (case-insensitive) or appending, and re-encode
    /// this record only. Other records are untouched. Setting `KEY` also updates an existing
    /// `%UTF8%KEY` duplicate when the value is valid UTF-8 so the two never disagree.
    pub fn set(&mut self, key: &str, value: impl Into<Vec<u8>>) {
        let value = value.into();
        let utf8_key = format!("%UTF8%{key}");
        if let Some(slot) = self.fields.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case(&utf8_key)) {
            slot.1 = value.clone();
        }
        match self.fields.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case(key)) {
            Some(slot) => slot.1 = value,
            None => self.fields.push((key.to_string(), value)),
        }
        if self.fields.len() == 1 && self.payload.is_empty() {
            self.nul = true;
            self.trailing_pipe = true;
        }
        self.rebuild();
    }

    /// Set a text as Altium stores it: Windows-1252, after a `%UTF8%` copy when it is not all ASCII.
    pub fn set_text(&mut self, key: &str, text: &str) {
        let utf8_key = format!("%UTF8%{key}");
        self.fields.retain(|(k, _)| !k.eq_ignore_ascii_case(&utf8_key));
        self.set(key, encode_cp1252(text).0);
        if !text.is_ascii() {
            let at = self.fields.iter().position(|(k, _)| k.eq_ignore_ascii_case(key)).unwrap_or(0);
            self.fields.insert(at, (utf8_key, text.as_bytes().to_vec()));
            self.rebuild();
        }
    }

    /// Remove a field (and its `%UTF8%` duplicate) and re-encode this record only.
    pub fn remove(&mut self, key: &str) {
        let utf8_key = format!("%UTF8%{key}");
        self.fields.retain(|(k, _)| !k.eq_ignore_ascii_case(key) && !k.eq_ignore_ascii_case(&utf8_key));
        self.rebuild();
    }

    /// The `RECORD` number as a typed enum, `None` for records without one (binary, header).
    pub fn kind(&self) -> Option<RecordType> {
        self.get_i64("RECORD").map(|n| RecordType::from_i32(n as i32))
    }

    /// The `OWNERINDEX` field: the index of the parent record, `None` for root records.
    pub fn owner_index(&self) -> Option<usize> {
        self.get_i64("OWNERINDEX").and_then(|n| usize::try_from(n).ok())
    }

    /// For binary pin records: the leading record id (an `i32`), 2 for pins.
    pub fn binary_record_id(&self) -> Option<i32> {
        if self.flags == FLAG_BINARY && self.payload.len() >= 4 {
            Some(i32::from_le_bytes(self.payload[..4].try_into().ok()?))
        } else {
            None
        }
    }

    /// Coordinate `<name>` (such as `X`) with its `<name>_FRAC` part, in 1/100000 mil.
    /// Schematic units are 10 mil and fractions are 1/100000 of a unit, so
    /// `value = unit * 1_000_000 + frac * 10`.
    pub fn coord(&self, name: &str) -> Option<i64> {
        let units = self.get_i64(name);
        let frac = self.get_i64(&format!("{name}_FRAC"));
        if units.is_none() && frac.is_none() {
            return None;
        }
        Some(units.unwrap_or(0) * 1_000_000 + frac.unwrap_or(0) * 10)
    }

    /// `(X, Y)` of the record (`LOCATION.X` and `LOCATION.Y`) in 1/100000 mil.
    pub fn location(&self) -> Option<(i64, i64)> {
        Some((self.coord("LOCATION.X")?, self.coord("LOCATION.Y")?))
    }

    /// `(X, Y)` of the `CORNER` point (rectangles and similar) in 1/100000 mil.
    pub fn corner(&self) -> Option<(i64, i64)> {
        Some((self.coord("CORNER.X")?, self.coord("CORNER.Y")?))
    }

    /// The names of the coordinates of each vertex: `LOCATIONCOUNT` points `X1,Y1`... and then
    /// `EXTRALOCATIONCOUNT` points `EX51,EY51`..., see [`point_names`]. Altium leaves out a coordinate
    /// that is 0, so the last point can have neither. A count of more than that only claims them.
    pub fn points(&self) -> Vec<[String; 2]> {
        let n = self.count("LOCATIONCOUNT");
        let extra = (n + 1..=n + self.count("EXTRALOCATIONCOUNT")).map(|i| [format!("EX{i}"), format!("EY{i}")]);
        let mut names: Vec<_> = (1..=n).map(|i| [format!("X{i}"), format!("Y{i}")]).chain(extra).collect();
        let there = names.iter().rposition(|p| p.iter().any(|c| self.coord(c).is_some())).map_or(0, |i| i + 1);
        if there == 0 || names.len() > there + 1 {
            names.truncate(there);
        }
        names
    }

    /// Vertices of wires, polylines, polygons and buses in 1/100000 mil.
    pub fn vertices(&self) -> Vec<(i64, i64)> {
        self.points().iter().map(|p| p.each_ref().map(|c| self.coord(c).unwrap_or(0)).into()).collect()
    }
}

/// The most points Altium keeps as `X1,Y1`...
pub const PLAIN_POINTS: usize = 50;

/// The names Altium gives the coordinates of point `i`, from 1: `X1,Y1` to `X50,Y50`, then `EX51,EY51`.
pub fn point_names(i: usize) -> [String; 2] {
    let e = if i > PLAIN_POINTS { "E" } else { "" };
    [format!("{e}X{i}"), format!("{e}Y{i}")]
}

/// Convert 1/100000 mil to nanometres (1 mil = 25400 nm), rounded.
pub fn mil_e5_to_nm(v: i64) -> i64 {
    (v as i128 * 254 + if v >= 0 { 500 } else { -500 }) as i64 / 1000
}

pub(crate) fn decode_cp1252(bytes: &[u8]) -> String {
    const HIGH: [char; 32] = [
        '\u{20AC}', '\u{81}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}', '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}',
        '\u{8D}', '\u{017D}', '\u{8F}', '\u{90}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}', '\u{02DC}', '\u{2122}',
        '\u{0161}', '\u{203A}', '\u{0153}', '\u{9D}', '\u{017E}', '\u{0178}',
    ];
    bytes
        .iter()
        .map(|&b| match b {
            0x80..=0x9F => HIGH[(b - 0x80) as usize],
            _ => b as char,
        })
        .collect()
}

/// `text` as Altium's plain values hold it, one Windows-1252 byte a letter. A letter with no byte
/// becomes `?`, and `false` says so: the value then needs its `%UTF8%` twin.
pub fn encode_cp1252(text: &str) -> (Vec<u8>, bool) {
    let mut fits = true;
    let byte = |c: char| match u8::try_from(c) {
        Ok(b) => b,
        Err(_) => (0x80..=0x9F).find(|&b| decode_cp1252(&[b]).starts_with(c)).unwrap_or_else(|| {
            fits = false;
            b'?'
        }),
    };
    (text.chars().map(byte).collect(), fits)
}

/// A record stream: records in order plus any undecodable bytes at the end.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RecordStream {
    pub records: Vec<Record>,
    /// Bytes after the last well-formed record (normally empty), re-emitted verbatim.
    pub trailing: Vec<u8>,
}

impl RecordStream {
    /// Decode a stream. Never fails: bytes that do not form a complete record are kept as
    /// [`RecordStream::trailing`].
    pub fn decode(bytes: &[u8]) -> Self {
        let mut records = Vec::new();
        let mut pos = 0;
        while pos + 4 <= bytes.len() {
            let head = u32::from_le_bytes(bytes[pos..pos + 4].try_into().unwrap());
            let len = (head & 0x00FF_FFFF) as usize;
            let flags = (head >> 24) as u8;
            if pos + 4 + len > bytes.len() {
                break;
            }
            records.push(Record::from_payload(flags, bytes[pos + 4..pos + 4 + len].to_vec()));
            pos += 4 + len;
        }
        RecordStream { records, trailing: bytes[pos..].to_vec() }
    }

    /// Encode back to bytes. Fails only if an edited payload no longer fits in 24 bits.
    pub fn encode(&self) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(self.records.iter().map(|r| r.payload.len() + 4).sum::<usize>() + self.trailing.len());
        for (i, r) in self.records.iter().enumerate() {
            if r.payload.len() > 0x00FF_FFFF {
                return Err(Error::Format { stream: "record stream".into(), at: i, msg: "record payload exceeds 16 MiB".into() });
            }
            out.extend_from_slice(&(r.payload.len() as u32 | (r.flags as u32) << 24).to_le_bytes());
            out.extend_from_slice(&r.payload);
        }
        out.extend_from_slice(&self.trailing);
        Ok(out)
    }
}

/// The `RECORD` field of a text record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RecordType {
    Component,
    Pin,
    IeeeSymbol,
    Label,
    Bezier,
    Polyline,
    Polygon,
    Ellipse,
    Piechart,
    RoundRect,
    EllipticalArc,
    Arc,
    Line,
    Rectangle,
    SheetSymbol,
    SheetEntry,
    PowerPort,
    Port,
    NoErc,
    NetLabel,
    Bus,
    Wire,
    TextFrame,
    Junction,
    Image,
    Sheet,
    SheetName,
    FileName,
    Designator,
    BusEntry,
    Template,
    Parameter,
    WarningSign,
    ImplementationList,
    Implementation,
    MapDefinerList,
    MapDefiner,
    ImplParams,
    Note,
    CompileMask,
    HarnessConnector,
    HarnessEntry,
    HarnessType,
    SignalHarness,
    Blanket,
    Other(i32),
}

const TYPE_TABLE: &[(i32, RecordType)] = &[
    (1, RecordType::Component),
    (2, RecordType::Pin),
    (3, RecordType::IeeeSymbol),
    (4, RecordType::Label),
    (5, RecordType::Bezier),
    (6, RecordType::Polyline),
    (7, RecordType::Polygon),
    (8, RecordType::Ellipse),
    (9, RecordType::Piechart),
    (10, RecordType::RoundRect),
    (11, RecordType::EllipticalArc),
    (12, RecordType::Arc),
    (13, RecordType::Line),
    (14, RecordType::Rectangle),
    (15, RecordType::SheetSymbol),
    (16, RecordType::SheetEntry),
    (17, RecordType::PowerPort),
    (18, RecordType::Port),
    (22, RecordType::NoErc),
    (25, RecordType::NetLabel),
    (26, RecordType::Bus),
    (27, RecordType::Wire),
    (28, RecordType::TextFrame),
    (29, RecordType::Junction),
    (30, RecordType::Image),
    (31, RecordType::Sheet),
    (32, RecordType::SheetName),
    (33, RecordType::FileName),
    (34, RecordType::Designator),
    (37, RecordType::BusEntry),
    (39, RecordType::Template),
    (41, RecordType::Parameter),
    (43, RecordType::WarningSign),
    (44, RecordType::ImplementationList),
    (45, RecordType::Implementation),
    (46, RecordType::MapDefinerList),
    (47, RecordType::MapDefiner),
    (48, RecordType::ImplParams),
    (209, RecordType::Note),
    (211, RecordType::CompileMask),
    (215, RecordType::HarnessConnector),
    (216, RecordType::HarnessEntry),
    (217, RecordType::HarnessType),
    (218, RecordType::SignalHarness),
    (225, RecordType::Blanket),
];

impl RecordType {
    pub fn from_i32(n: i32) -> Self {
        TYPE_TABLE.iter().find(|(v, _)| *v == n).map_or(RecordType::Other(n), |(_, t)| *t)
    }

    pub fn to_i32(self) -> i32 {
        match self {
            RecordType::Other(n) => n,
            _ => TYPE_TABLE.iter().find(|(_, t)| *t == self).map_or(-1, |(v, _)| *v),
        }
    }
}

/// A component with its designator and part count, from [`SchDoc::summary`].
#[derive(Debug, Clone, PartialEq)]
pub struct ComponentInfo {
    /// Index of the component record in [`SchDoc::objects`].
    pub index: usize,
    pub designator: String,
    pub lib_reference: String,
    /// Number of parts (Altium stores `PARTCOUNT` as parts + 1; this is the corrected count).
    pub part_count: i64,
}

/// What [`SchDoc::summary`] reports.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Summary {
    /// Count of each record type, in record type order.
    pub counts: Vec<(RecordType, usize)>,
    pub components: Vec<ComponentInfo>,
}

/// A schematic sheet. Only the two record streams are decoded; everything else (`/Storage`,
/// embedded images and so on) stays in [`SchDoc::compound`] untouched.
#[derive(Debug, Clone, PartialEq)]
pub struct SchDoc {
    pub compound: Compound,
    /// `/FileHeader`: record 0 is the file header (`HEADER=...`), the rest are the objects.
    pub header: RecordStream,
    /// `/Additional` when present (harness definitions and similar).
    pub additional: Option<RecordStream>,
}

impl SchDoc {
    pub fn read(path: &Path) -> Result<Self> {
        Self::from_compound(Compound::read(path)?)
    }

    pub fn from_compound(compound: Compound) -> Result<Self> {
        let fh = compound.stream("/FileHeader").ok_or_else(|| Error::Format { stream: "/FileHeader".into(), at: 0, msg: "missing stream".into() })?;
        let header = RecordStream::decode(fh);
        let additional = compound.stream("/Additional").map(RecordStream::decode);
        Ok(SchDoc { compound, header, additional })
    }

    /// Re-encode the record streams into a copy of the compound file.
    pub fn to_compound(&self) -> Result<Compound> {
        let mut c = self.compound.clone();
        if let Some(s) = c.stream_mut("/FileHeader") {
            *s = self.header.encode()?;
        }
        if let (Some(a), Some(s)) = (&self.additional, c.stream_mut("/Additional")) {
            *s = a.encode()?;
        }
        Ok(c)
    }

    pub fn write(&self, path: &Path) -> Result<()> {
        self.to_compound()?.write(path)
    }

    /// The object records, i.e. `/FileHeader` without its leading header record. Altium's
    /// `OWNERINDEX` values index into this slice.
    pub fn objects(&self) -> &[Record] {
        self.header.records.get(1..).unwrap_or(&[])
    }

    /// Mutable access to the object records.
    pub fn objects_mut(&mut self) -> &mut [Record] {
        self.header.records.get_mut(1..).unwrap_or(&mut [])
    }

    /// Indices of the objects owned by object `owner`.
    pub fn children(&self, owner: usize) -> impl Iterator<Item = usize> + '_ {
        self.objects().iter().enumerate().filter(move |(_, r)| r.owner_index() == Some(owner)).map(|(i, _)| i)
    }

    /// Index of the designator record (type 34) of component `component`.
    pub fn designator_record(&self, component: usize) -> Option<usize> {
        self.children(component).find(|&i| self.objects()[i].kind() == Some(RecordType::Designator))
    }

    /// Change the designator text of a component, touching only that designator record.
    /// Returns false when the component has no designator record.
    pub fn set_designator(&mut self, component: usize, text: &str) -> bool {
        match self.designator_record(component) {
            Some(i) => {
                self.objects_mut()[i].set("Text", text.as_bytes().to_vec());
                true
            }
            None => false,
        }
    }

    /// Record type counts and the component list.
    pub fn summary(&self) -> Summary {
        let mut counts: std::collections::BTreeMap<RecordType, usize> = Default::default();
        let mut components = Vec::new();
        for (i, r) in self.objects().iter().enumerate() {
            let Some(kind) = r.kind() else { continue };
            *counts.entry(kind).or_default() += 1;
            if kind == RecordType::Component {
                let designator = self.designator_record(i).and_then(|d| self.objects()[d].get_str("TEXT")).unwrap_or_default();
                components.push(ComponentInfo {
                    index: i,
                    designator,
                    lib_reference: r.get_str("LIBREFERENCE").unwrap_or_default(),
                    part_count: (r.get_i64("PARTCOUNT").unwrap_or(2) - 1).max(1),
                });
            }
        }
        Summary { counts: counts.into_iter().collect(), components }
    }
}

/// A schematic library: `/FileHeader` plus one `<symbol>/Data` record stream per symbol.
/// Other streams (`/SectionKeys`, `<symbol>/PinFrac` and so on) stay in the compound file.
#[derive(Debug, Clone, PartialEq)]
pub struct SchLib {
    pub compound: Compound,
    pub header: RecordStream,
    /// `(stream path, records)` for each symbol data stream, in file order.
    pub symbols: Vec<(String, RecordStream)>,
}

impl SchLib {
    pub fn read(path: &Path) -> Result<Self> {
        Self::from_compound(Compound::read(path)?)
    }

    pub fn from_compound(compound: Compound) -> Result<Self> {
        let fh = compound.stream("/FileHeader").ok_or_else(|| Error::Format { stream: "/FileHeader".into(), at: 0, msg: "missing stream".into() })?;
        let header = RecordStream::decode(fh);
        let symbols = compound
            .streams
            .iter()
            .filter(|s| s.path.ends_with("/Data") && s.path.matches('/').count() == 2)
            .map(|s| (s.path.clone(), RecordStream::decode(&s.data)))
            .collect();
        Ok(SchLib { compound, header, symbols })
    }

    pub fn to_compound(&self) -> Result<Compound> {
        let mut c = self.compound.clone();
        if let Some(s) = c.stream_mut("/FileHeader") {
            *s = self.header.encode()?;
        }
        for (path, rs) in &self.symbols {
            if let Some(s) = c.stream_mut(path) {
                *s = rs.encode()?;
            }
        }
        Ok(c)
    }

    pub fn write(&self, path: &Path) -> Result<()> {
        self.to_compound()?.write(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ole::Stream;

    /// A count in a record is only as good as the fields that follow it.
    #[test]
    fn a_count_is_never_more_than_the_fields_of_the_record() {
        let r = Record::from_payload(0, b"|RECORD=6|LOCATIONCOUNT=30000000|X1=1|Y1=2|X2=3|Y2=4\0".to_vec());
        let start = std::time::Instant::now();
        assert_eq!(r.vertices().len(), 2);
        assert!(start.elapsed().as_secs() < 2, "looked for points that are not there");
    }

    fn text(s: &str) -> Vec<u8> {
        let mut p = s.as_bytes().to_vec();
        p.push(0);
        let mut out = (p.len() as u32).to_le_bytes().to_vec();
        out.extend(p);
        out
    }

    fn binary(payload: &[u8]) -> Vec<u8> {
        let mut out = (payload.len() as u32 | 1 << 24).to_le_bytes().to_vec();
        out.extend_from_slice(payload);
        out
    }

    #[test]
    fn text_and_binary_round_trip() {
        let mut bytes = text("|HEADER=Protel for Windows - Schematic Capture Binary File Version 5.0|WEIGHT=3");
        bytes.extend(text("|RECORD=1|Libreference=R|PARTCOUNT=2|"));
        bytes.extend(binary(&[2, 0, 0, 0, 9, 8, 7]));
        bytes.extend([1, 2, 3]); // trailing garbage
        let rs = RecordStream::decode(&bytes);
        assert_eq!(rs.records.len(), 3);
        assert_eq!(rs.trailing, [1, 2, 3]);
        assert_eq!(rs.encode().unwrap(), bytes);
        assert_eq!(rs.records[1].kind(), Some(RecordType::Component));
        assert_eq!(rs.records[1].get("LIBREFERENCE"), Some(&b"R"[..]));
        assert_eq!(rs.records[2].binary_record_id(), Some(2));
    }

    #[test]
    fn truncated_record_is_trailing() {
        let mut bytes = text("|RECORD=1");
        bytes.extend([0xFF, 0, 0, 0, 1]);
        let rs = RecordStream::decode(&bytes);
        assert_eq!(rs.records.len(), 1);
        assert_eq!(rs.encode().unwrap(), bytes);
    }

    #[test]
    fn set_reencodes_only_that_record() {
        let a = text("|RECORD=34|OWNERINDEX=0|Text=R1");
        let b = text("|RECORD=34|OWNERINDEX=1|Text=R2|");
        let bytes = [a.clone(), b.clone()].concat();
        let mut rs = RecordStream::decode(&bytes);
        rs.records[0].set("TEXT", b"R10".to_vec());
        let out = rs.encode().unwrap();
        assert_eq!(out, [text("|RECORD=34|OWNERINDEX=0|Text=R10"), b].concat());
        rs.records[1].set("New", b"x".to_vec());
        assert!(rs.encode().unwrap().ends_with(&text("|RECORD=34|OWNERINDEX=1|Text=R2|New=x|")));
    }

    #[test]
    fn utf8_duplicates_and_cp1252() {
        let rec = Record::from_payload(0, b"|TEXT=Caf\xE9 \x80|%UTF8%TEXT=Caf\xC3\xA9 \xE2\x82\xAC|\0".to_vec());
        assert_eq!(rec.get("TEXT"), Some(&b"Caf\xE9 \x80"[..]));
        assert_eq!(rec.get_str("TEXT").unwrap(), "Caf\u{e9} \u{20ac}");
        let plain = Record::from_payload(0, b"|TEXT=Caf\xE9 \x80\0".to_vec());
        assert_eq!(plain.get_str("TEXT").unwrap(), "Caf\u{e9} \u{20ac}");
        let mut rec = rec;
        rec.set("Text", "ab".as_bytes().to_vec());
        assert_eq!(rec.get_str("TEXT").unwrap(), "ab");
        assert_eq!(rec.fields().len(), 2);
    }

    #[test]
    fn points_after_the_fiftieth_are_vertices_too() {
        for n in [50, 51, 120] {
            let mut s = format!("|RECORD=27|LOCATIONCOUNT={}", n.min(50));
            for i in 1..=n {
                if i == 51 {
                    s += &format!("|EXTRALOCATIONCOUNT={}", n - 50);
                }
                let e = if i > 50 { "E" } else { "" };
                s += &format!("|{e}X{i}={i}|{e}X{i}_FRAC=7|{e}Y{i}=-{i}");
            }
            let want: Vec<_> = (1..=n).map(|i| (i * 1_000_000 + 70, -i * 1_000_000)).collect();
            assert_eq!(Record::from_payload(0, (s + "\0").into_bytes()).vertices(), want);
        }
    }

    /// Altium leaves out a coordinate that is 0, and both of a point at the origin.
    #[test]
    fn a_missing_coordinate_is_zero() {
        const U: i64 = 1_000_000;
        for (points, want) in [
            ("LOCATIONCOUNT=3|X1=5|Y1=1|Y2=1|Y3=7", vec![(5, 1), (0, 1), (0, 7)]),
            ("LOCATIONCOUNT=2|X2=-11|Y2=5", vec![(0, 0), (-11, 5)]),
            ("LOCATIONCOUNT=2|X1=-11|Y1=5", vec![(-11, 5), (0, 0)]),
            ("LOCATIONCOUNT=4|X1=3|X4=3|Y4=2", vec![(3, 0), (0, 0), (0, 0), (3, 2)]),
            // More points than one at the origin are only claimed.
            ("LOCATIONCOUNT=9|X1=3|X2=3|Y2=2|COLOR=1|LINEWIDTH=1|OWNERINDEX=1", vec![(3, 0), (3, 2)]),
        ] {
            let r = Record::from_payload(0, format!("|RECORD=6|{points}\0").into_bytes());
            assert_eq!(r.vertices(), want.iter().map(|p| (p.0 * U, p.1 * U)).collect::<Vec<_>>(), "{points}");
        }
        let plain: String = (1..=50).map(|i| format!("|X{i}={i}|Y{i}=1")).collect();
        let r = Record::from_payload(0, format!("|RECORD=27|LOCATIONCOUNT=50{plain}|EXTRALOCATIONCOUNT=3|EX51=9|EY52=8\0").into_bytes());
        assert_eq!(r.vertices()[49..], [(50 * U, U), (9 * U, 0), (0, 8 * U), (0, 0)]);
    }

    #[test]
    fn coordinates_and_vertices() {
        let r = Record::from_payload(0, b"|RECORD=27|LOCATIONCOUNT=2|X1=10|X1_FRAC=50000|Y1=-3|X2=11|Y2=4|Y2_FRAC=2\0".to_vec());
        assert_eq!(r.kind(), Some(RecordType::Wire));
        assert_eq!(r.vertices(), vec![(10_500_000, -3_000_000), (11_000_000, 4_000_020)]);
        assert_eq!(mil_e5_to_nm(1_000_000), 254_000);
        assert_eq!(RecordType::from_i32(225), RecordType::Blanket);
        assert_eq!(RecordType::from_i32(999), RecordType::Other(999));
        assert_eq!(RecordType::Wire.to_i32(), 27);
    }

    #[test]
    fn synthetic_schlib() {
        let header = text("|HEADER=Protel for Windows - Schematic Library Editing Binary File Version 5.0|WEIGHT=1");
        let mut data = text("|RECORD=1|LIBREFERENCE=RES|PARTCOUNT=2");
        data.extend(binary(&[2, 0, 0, 0, 1, 2, 3, 4]));
        let compound = Compound {
            storages: vec!["/RES".into()],
            streams: vec![
                Stream { path: "/FileHeader".into(), data: header },
                Stream { path: "/RES/Data".into(), data: data.clone() },
                Stream { path: "/RES/PinFrac".into(), data: vec![1, 2, 3] },
            ],
        };
        let lib = SchLib::from_compound(compound.clone()).unwrap();
        assert_eq!(lib.symbols.len(), 1);
        assert_eq!(lib.symbols[0].1.records.len(), 2);
        assert_eq!(lib.to_compound().unwrap(), compound);
        let again = SchLib::from_compound(Compound::from_bytes(&lib.to_compound().unwrap().to_bytes().unwrap()).unwrap()).unwrap();
        assert_eq!(again.symbols[0].1.encode().unwrap(), data);
    }
}
