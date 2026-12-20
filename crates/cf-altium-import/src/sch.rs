//! SchDoc into a [`Sheet`]. Altium stores a component's pins and graphics in sheet space; they
//! are moved into the symbol's own frame here.

use crate::{id, origin};
use cf_altium::sch::{Record, RecordType as T, SchDoc, mil_e5_to_nm};
use cf_model::geom::{Arc, Placement, Point, mil, pt};
use cf_model::sch::*;
use cf_model::{Param, Project};

fn c(r: &Record, k: &str) -> i64 {
    r.coord(k).map(mil_e5_to_nm).unwrap_or(0)
}

fn at(r: &Record) -> Point {
    pt(c(r, "LOCATION.X"), c(r, "LOCATION.Y"))
}

fn corner(r: &Record) -> Point {
    pt(c(r, "CORNER.X"), c(r, "CORNER.Y"))
}

fn int(r: &Record, k: &str) -> i64 {
    r.get_i64(k).unwrap_or(0)
}

fn flag(r: &Record, k: &str) -> bool {
    r.get_bool(k).unwrap_or(false)
}

fn text(r: &Record, k: &str) -> String {
    r.get_str(k).unwrap_or_default()
}

fn vertices(r: &Record) -> Vec<Point> {
    r.vertices().into_iter().map(|(x, y)| pt(mil_e5_to_nm(x), mil_e5_to_nm(y))).collect()
}

/// Altium line widths: smallest, small, medium, large.
fn width(r: &Record) -> i64 {
    mil([1.0, 10.0, 30.0, 50.0][int(r, "LINEWIDTH").clamp(0, 3) as usize])
}

fn norm(a: f64) -> f64 {
    a.rem_euclid(360.0)
}

/// Sheet-space geometry into a symbol's frame: the inverse of the component's placement.
struct Frame(Placement);

impl Frame {
    const SHEET: Frame = Frame(Placement { at: Point::ZERO, rotation: 0.0, mirror: false });
    fn p(&self, q: Point) -> Point {
        self.0.unapply(q)
    }
    fn angle(&self, a: f64) -> f64 {
        let d = a - self.0.rotation;
        norm(if self.0.mirror { 180.0 - d } else { d })
    }
    /// Text stays readable: it turns with the part but is not mirrored.
    fn text_angle(&self, a: f64) -> f64 {
        norm(a - self.0.rotation)
    }
    fn swaps(&self) -> bool {
        (self.0.rotation.rem_euclid(180.0) - 90.0).abs() < 1.0
    }
}

pub(crate) struct Fonts(pub(crate) Vec<i64>);

/// The font table of a sheet (or library) header record.
pub(crate) fn fonts(head: Option<&Record>) -> Fonts {
    Fonts(head.map(|h| (1..=int(h, "FONTIDCOUNT")).map(|i| h.get_i64(&format!("SIZE{i}")).unwrap_or(10)).collect()).unwrap_or_default())
}

impl Fonts {
    /// Text height for font `FONTID`: Altium sizes are points at 10 mil a unit, about 10 mil a point.
    fn size(&self, r: &Record) -> i64 {
        let pts = self.0.get(int(r, "FONTID").max(1) as usize - 1).copied().unwrap_or(10);
        mil(pts as f64 * 10.0)
    }
}

fn justify(n: i64) -> Justify {
    use Justify::*;
    [BottomLeft, BottomCentre, BottomRight, MiddleLeft, MiddleCentre, MiddleRight, TopLeft, TopCentre, TopRight][n.clamp(0, 8) as usize]
}

/// A graphic record as a shape in frame `f`, if it is one.
fn shape(r: &Record, f: &Frame, fonts: &Fonts) -> Option<Shape> {
    let w = width(r);
    // Coppercraft fills a solid shape in the line colour and an open one with the light body
    // colour, so a solid shape with a light AREACOLOR (BGR) is the body colour, as Altium draws it.
    let area = int(r, "AREACOLOR");
    let dark = (area & 255) * 299 + (area >> 8 & 255) * 587 + (area >> 16 & 255) * 114 < 128_000;
    let filled = flag(r, "ISSOLID") && dark;
    Some(match r.kind()? {
        T::Line => Shape::Line { a: f.p(at(r)), b: f.p(corner(r)), width: w },
        T::Polyline => Shape::Polyline { points: vertices(r).into_iter().map(|q| f.p(q)).collect(), width: w },
        T::Polygon => Shape::Polygon { points: vertices(r).into_iter().map(|q| f.p(q)).collect(), width: w, filled },
        T::Bezier => Shape::Bezier { points: vertices(r).into_iter().map(|q| f.p(q)).collect(), width: w },
        T::Rectangle => Shape::Rect { a: f.p(at(r)), b: f.p(corner(r)), width: w, filled },
        T::RoundRect => {
            let rad = pt(c(r, "CORNERXRADIUS"), c(r, "CORNERYRADIUS"));
            Shape::RoundRect { a: f.p(at(r)), b: f.p(corner(r)), radius: if f.swaps() { pt(rad.y, rad.x) } else { rad }, width: w, filled }
        }
        T::Arc => {
            let a = Arc::from_angles(at(r), c(r, "RADIUS"), r.get_f64("STARTANGLE").unwrap_or(0.0), r.get_f64("ENDANGLE").unwrap_or(0.0));
            Shape::Arc { arc: Arc { centre: f.p(a.centre), radius: a.radius, start: f.angle(a.start), sweep: if f.0.mirror { -a.sweep } else { a.sweep } }, width: w }
        }
        T::EllipticalArc => {
            let (rx, ry) = (c(r, "RADIUS"), c(r, "SECONDARYRADIUS"));
            let a = Arc::from_angles(at(r), rx, r.get_f64("STARTANGLE").unwrap_or(0.0), r.get_f64("ENDANGLE").unwrap_or(0.0));
            let steps = 24;
            let points = (0..=steps)
                .map(|k| {
                    let t = (a.start + a.sweep * k as f64 / steps as f64).to_radians();
                    f.p(a.centre + pt((rx as f64 * t.cos()).round() as i64, (ry as f64 * t.sin()).round() as i64))
                })
                .collect();
            Shape::Polyline { points, width: w }
        }
        T::Ellipse => {
            let (rx, ry) = (c(r, "RADIUS"), r.coord("SECONDARYRADIUS").map(mil_e5_to_nm).unwrap_or(c(r, "RADIUS")));
            Shape::Ellipse { centre: f.p(at(r)), radius: if f.swaps() { pt(ry, rx) } else { pt(rx, ry) }, width: w, filled }
        }
        T::Label => Shape::Text(Text { at: f.p(at(r)), text: text(r, "TEXT"), size: fonts.size(r), angle: f.text_angle(int(r, "ORIENTATION") as f64 * 90.0), justify: justify(int(r, "JUSTIFICATION")) }),
        _ => return None,
    })
}

fn pin_type(n: i64) -> PinType {
    use PinType::*;
    [Input, Io, Output, OpenCollector, Passive, HiZ, OpenEmitter, Power].get(n as usize).copied().unwrap_or(Passive)
}

fn port_io(n: i64) -> PortIo {
    [PortIo::Unspecified, PortIo::Output, PortIo::Input, PortIo::Bidirectional].get(n as usize).copied().unwrap_or_default()
}

fn power_style(n: i64) -> PowerStyle {
    use PowerStyle::*;
    [Circle, Arrow, Bar, Wave, PowerGround, SignalGround, Earth].get(n as usize).copied().unwrap_or_default()
}

/// Sheet sizes by `SHEETSTYLE`, in Altium's 10 mil units.
const SHEETS: [(i64, i64); 18] = [
    (1150, 760), (1550, 1110), (2230, 1570), (3150, 2230), (4460, 3150), (950, 750), (1500, 950), (2000, 1500), (3200, 2000),
    (4200, 3200), (1100, 850), (1400, 850), (1700, 1100), (990, 790), (1540, 990), (2060, 1560), (3260, 2060), (4280, 3280),
];

/// The sheet template: Altium's title block is our Standard (empty); with it off, just the Border.
fn template(head: Option<&Record>) -> String {
    if head.and_then(|h| h.get_bool("TITLEBLOCKON")) == Some(false) { "Border".into() } else { String::new() }
}

/// The sheet size: Altium's standard sheets become our papers, anything else keeps its size.
fn sheet_size(head: Option<&Record>) -> Point {
    match head {
        Some(h) if flag(h, "USECUSTOMSHEET") => pt(c(h, "CUSTOMX"), c(h, "CUSTOMY")),
        Some(h) => {
            // WORKSPACEORIENTATION=1 turns the standard sheet to portrait.
            let portrait = int(h, "WORKSPACEORIENTATION") == 1;
            let style = int(h, "SHEETSTYLE");
            // A4..A0 and ANSI A..E are our papers in the same order (a little larger than Altium's,
            // so everything stays on the sheet); Letter is ANSI A and Tabloid ANSI B.
            let paper = match style {
                0..=9 => Some(style as usize),
                10 => Some(5),
                12 => Some(6),
                _ => None,
            };
            match paper {
                Some(i) => cf_model::frame::paper_size(&cf_model::frame::PAPERS[i], if portrait { cf_model::frame::Orientation::Portrait } else { cf_model::frame::Orientation::Landscape }),
                None => {
                    let (w, ht) = SHEETS.get(style as usize).copied().unwrap_or(SHEETS[0]);
                    let (w, ht) = if portrait { (ht, w) } else { (w, ht) };
                    pt(mil(w as f64 * 10.0), mil(ht as f64 * 10.0))
                }
            }
        }
        None => cf_model::frame::paper_size(&cf_model::frame::PAPERS[0], cf_model::frame::Orientation::Landscape),
    }
}

pub fn sheet(project: &mut Project, d: &SchDoc, file: &str, warnings: &mut Vec<String>) -> Sheet {
    let objs = d.objects();
    let mut children: Vec<Vec<usize>> = vec![vec![]; objs.len()];
    for (i, r) in objs.iter().enumerate() {
        if let Some(o) = r.owner_index().filter(|&o| o < objs.len()) {
            children[o].push(i);
        }
    }
    let head = objs.iter().find(|r| r.kind() == Some(T::Sheet));
    let fonts = fonts(head);
    let size = sheet_size(head);
    let name = file.trim_end_matches(".SchDoc").trim_end_matches(".schdoc").to_string();
    let mut sh = Sheet { id: id(project), name, file: file.into(), size, items: vec![], params: vec![], template: template(head) };
    let mut skipped = 0;
    for (i, r) in objs.iter().enumerate() {
        // Children are read with their parents.
        if r.owner_index().is_some() {
            if r.kind() == Some(T::Parameter) && objs.get(r.owner_index().unwrap_or(0)).and_then(Record::kind) == Some(T::Sheet) {
                sh.params.push(Param { name: text(r, "NAME"), value: text(r, "TEXT") });
            }
            continue;
        }
        let kind = match r.kind() {
            Some(T::Component) => Kind::Component(component(objs, &children, i, &fonts, None)),
            Some(T::Wire) => Kind::Wire { points: vertices(r) },
            Some(T::Bus) => Kind::Bus { points: vertices(r) },
            Some(T::BusEntry) => Kind::BusEntry { a: at(r), b: corner(r) },
            Some(T::Junction) => Kind::Junction { at: at(r) },
            Some(T::NoErc) => Kind::NoErc { at: at(r) },
            Some(T::NetLabel) => Kind::NetLabel(Label { at: at(r), text: text(r, "TEXT"), angle: int(r, "ORIENTATION") as f64 * 90.0 }),
            Some(T::PowerPort) => Kind::PowerPort(PowerPort {
                at: at(r),
                net: text(r, "TEXT"),
                style: power_style(int(r, "STYLE")),
                angle: int(r, "ORIENTATION") as f64 * 90.0,
                show_net: r.get_bool("SHOWNETNAME").unwrap_or(true),
                label: Default::default(),
            }),
            Some(T::Port) => Kind::Port(Port {
                at: at(r),
                name: text(r, "NAME"),
                io: port_io(int(r, "IOTYPE")),
                width: c(r, "WIDTH"),
                height: c(r, "HEIGHT"),
                vertical: (4..=7).contains(&int(r, "STYLE")),
            }),
            Some(T::SheetSymbol) => {
                let kids = &children[i];
                let child_text = |t: T| kids.iter().map(|&k| &objs[k]).find(|k| k.kind() == Some(t)).map(|k| text(k, "TEXT")).unwrap_or_default();
                let entries = kids
                    .iter()
                    .map(|&k| &objs[k])
                    .filter(|k| k.kind() == Some(T::SheetEntry))
                    .map(|e| SheetEntry {
                        name: text(e, "NAME"),
                        side: [Side::Left, Side::Right, Side::Top, Side::Bottom][int(e, "SIDE").clamp(0, 3) as usize],
                        // DISTANCEFROMTOP counts 100 mil steps; FRAC1 is a millionth of a step
                        // (500000 puts an entry on the 50 mil half step).
                        offset: mil(int(e, "DISTANCEFROMTOP") as f64 * 100.0) + int(e, "DISTANCEFROMTOP_FRAC1") * 254 / 100,
                        io: port_io(int(e, "IOTYPE")),
                    })
                    .collect();
                Kind::SheetSymbol(SheetSymbol { at: at(r), size: pt(c(r, "XSIZE"), c(r, "YSIZE")), name: child_text(T::SheetName), file: child_text(T::FileName), entries })
            }
            Some(T::Label) => Kind::Text(Text { at: at(r), text: text(r, "TEXT"), size: fonts.size(r), angle: int(r, "ORIENTATION") as f64 * 90.0, justify: justify(int(r, "JUSTIFICATION")) }),
            Some(T::TextFrame | T::Note) => {
                let (a, b) = (at(r), corner(r));
                Kind::Text(Text { at: pt(a.x.min(b.x), a.y.max(b.y)), text: text(r, "TEXT").replace("~1", "\n"), size: fonts.size(r), angle: 0.0, justify: Justify::TopLeft })
            }
            Some(T::Parameter) => {
                sh.params.push(Param { name: text(r, "NAME"), value: text(r, "TEXT") });
                continue;
            }
            Some(T::Sheet | T::Template | T::Designator | T::HarnessConnector | T::SignalHarness) => continue,
            _ => match shape(r, &Frame::SHEET, &fonts) {
                Some(s) => Kind::Shape(s),
                None => {
                    skipped += 1;
                    continue;
                }
            },
        };
        sh.items.push(Item { id: id(project), origin: origin(file, "FileHeader", i), kind });
    }
    // Harness objects live in /FileHeader in old files and in /Additional in new ones.
    let extra = d.additional.as_ref().map(|a| a.records.get(1..).unwrap_or(&[])).unwrap_or(&[]);
    for (n, recs) in [objs, extra].into_iter().enumerate() {
        for (i, kind, ty) in harnesses(recs) {
            if let Some((name, signals)) = ty
                && !project.harness_types.iter().any(|t| t.name == name)
            {
                project.harness_types.push(HarnessType { name, signals });
            }
            sh.items.push(Item { id: id(project), origin: origin(file, if n == 0 { "FileHeader" } else { "Additional" }, i), kind });
        }
    }
    if skipped > 0 {
        warnings.push(format!("{file}: {skipped} objects of kinds Coppercraft does not draw yet (images) were left out"));
    }
    sh
}

/// The harness connectors (215, with entries 216 and a type name 217 below them) and signal
/// harnesses (218, with an optional name in a 217 below) among `objs`, as (record index, item,
/// and for connectors the harness type with its signals). An entry or type with no OWNERINDEX
/// belongs to record 0 (Altium leaves out zero values).
fn harnesses(objs: &[Record]) -> Vec<(usize, Kind, Option<(String, Vec<String>)>)> {
    let kids = |i: usize, t: T| objs.iter().filter(move |r| r.owner_index().unwrap_or(0) == i && r.kind() == Some(t));
    let mut out = vec![];
    for (i, r) in objs.iter().enumerate() {
        match r.kind() {
            Some(T::HarnessConnector) => {
                // HARNESSCONNECTORSIDE is the edge the harness leaves from; entries sit on the opposite one.
                let side = [Side::Left, Side::Right, Side::Top, Side::Bottom][int(r, "HARNESSCONNECTORSIDE").clamp(0, 3) as usize];
                // Entry offsets count in 100 mil steps plus a millionth-step fraction.
                let entries: Vec<HarnessEntry> = kids(i, T::HarnessEntry)
                    .map(|e| HarnessEntry { name: text(e, "NAME"), offset: mil(int(e, "DISTANCEFROMTOP") as f64 * 100.0) + int(e, "DISTANCEFROMTOP_FRAC1") * 254 / 100 })
                    .collect();
                let type_name = kids(i, T::HarnessType).map(|k| text(k, "TEXT")).next().unwrap_or_default();
                let signals = entries.iter().map(|e| e.name.clone()).collect();
                let size = pt(c(r, "XSIZE"), c(r, "YSIZE"));
                out.push((i, Kind::HarnessConnector(HarnessConnector { at: at(r), size, type_name: type_name.clone(), side, entries, exit: Some(c(r, "PRIMARYCONNECTIONPOSITION")) }), Some((type_name, signals))));
            }
            Some(T::SignalHarness) => {
                let name = kids(i, T::HarnessType).map(|k| text(k, "TEXT")).next().unwrap_or_default();
                out.push((i, Kind::SignalHarness { points: vertices(r), name }, None));
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(s: &str) -> Record {
        Record::from_payload(0, format!("{s}\0").into_bytes())
    }

    /// A made-up SPI connector with two entries and a harness leaving it, in Altium's records.
    #[test]
    fn harness_records_become_connectors_and_signal_harnesses() {
        let objs = vec![
            // Field case and the missing OWNERINDEX=0 as Altium writes them in /Additional.
            rec("|RECORD=215|Location.X=100|Location.Y=200|XSize=60|YSize=40|PrimaryConnectionPosition=20|HarnessConnectorSide=1|"),
            rec("|RECORD=216|OwnerIndexAdditionalList=T|DistanceFromTop=1|Name=SCK|"),
            rec("|RECORD=216|OwnerIndexAdditionalList=T|DistanceFromTop=1|DistanceFromTop_Frac1=500000|Name=MOSI|"),
            rec("|RECORD=217|OwnerIndexAdditionalList=T|Location.X=100|Location.Y=200|Text=SPI|"),
            rec("|RECORD=218|LOCATIONCOUNT=2|X1=160|Y1=180|X2=220|Y2=180|"),
            rec("|RECORD=217|OWNERINDEX=4|TEXT=SPI0|"),
        ];
        let h = harnesses(&objs);
        assert_eq!(h.len(), 2);
        let Kind::HarnessConnector(c) = &h[0].1 else { panic!("connector") };
        assert_eq!((c.type_name.as_str(), c.side, c.entries.len()), ("SPI", Side::Right, 2));
        // Altium counts coordinates in 10 mil units.
        assert_eq!(c.at, pt(mil(1000.0), mil(2000.0)));
        assert_eq!(c.size, pt(mil(600.0), mil(400.0)));
        assert_eq!((c.entries[1].name.as_str(), c.entries[1].offset), ("MOSI", mil(150.0)));
        assert_eq!(h[0].2, Some(("SPI".to_string(), vec!["SCK".to_string(), "MOSI".to_string()])));
        let Kind::SignalHarness { points, name } = &h[1].1 else { panic!("harness") };
        assert_eq!((points.len(), name.as_str()), (2, "SPI0"));
        assert_eq!(points[1], pt(mil(2200.0), mil(1800.0)));
    }

    #[test]
    fn standard_sheets_become_our_papers_and_no_title_block_is_border() {
        use cf_model::frame::{paper_size, Orientation, PAPERS};
        assert_eq!(sheet_size(Some(&rec("|RECORD=31|SHEETSTYLE=1|"))), paper_size(&PAPERS[1], Orientation::Landscape));
        assert_eq!(sheet_size(Some(&rec("|RECORD=31|SHEETSTYLE=0|WORKSPACEORIENTATION=1|"))), paper_size(&PAPERS[0], Orientation::Portrait));
        assert_eq!(sheet_size(Some(&rec("|RECORD=31|SHEETSTYLE=10|"))), paper_size(&PAPERS[5], Orientation::Landscape));
        assert_eq!(sheet_size(Some(&rec("|RECORD=31|SHEETSTYLE=12|"))), paper_size(&PAPERS[6], Orientation::Landscape));
        // Legal stays Altium's own size.
        assert_eq!(sheet_size(Some(&rec("|RECORD=31|SHEETSTYLE=11|"))), pt(mil(14_000.0), mil(8_500.0)));
        assert_eq!(template(Some(&rec("|RECORD=31|TITLEBLOCKON=F|BORDERON=T|"))), "Border");
        assert_eq!(template(Some(&rec("|RECORD=31|TITLEBLOCKON=T|"))), "");
        assert_eq!(template(Some(&rec("|RECORD=31|"))), "");
    }
}

/// Component record `i` with its children, drawing part `part` (default: the one placed).
pub(crate) fn component(objs: &[Record], children: &[Vec<usize>], i: usize, fonts: &Fonts, part: Option<i64>) -> Component {
    let r = &objs[i];
    let part = part.or_else(|| r.get_i64("CURRENTPARTID")).unwrap_or(1).max(1);
    let mode = int(r, "DISPLAYMODE");
    let pl = Placement { at: at(r), rotation: int(r, "ORIENTATION") as f64 * 90.0, mirror: flag(r, "ISMIRRORED") };
    let f = Frame(pl);
    let mut symbol = Symbol::default();
    let mut params = vec![];
    let mut footprints: Vec<(bool, String)> = vec![];
    let mut designator = String::new();
    let mut visible: Vec<(Point, String, i64, f64, Justify)> = vec![];
    for &k in &children[i] {
        let o = &objs[k];
        let owner_part = int(o, "OWNERPARTID");
        let mine = (owner_part <= 0 || owner_part == part) && int(o, "OWNERPARTDISPLAYMODE") == mode;
        match o.kind() {
            Some(T::Pin) if mine => {
                let conglom = int(o, "PINCONGLOMERATE");
                symbol.pins.push(Pin {
                    number: text(o, "DESIGNATOR"),
                    name: text(o, "NAME"),
                    at: f.p(at(o)),
                    length: c(o, "PINLENGTH"),
                    angle: f.angle((conglom & 3) as f64 * 90.0),
                    electrical: pin_type(int(o, "ELECTRICAL")),
                    hidden: conglom & 4 != 0,
                    part: owner_part.max(0) as u32,
                });
            }
            Some(T::Designator) => {
                designator = text(o, "TEXT");
                if !flag(o, "ISHIDDEN") {
                    visible.push((at(o), ".Designator".into(), fonts.size(o), int(o, "ORIENTATION") as f64 * 90.0, justify(int(o, "JUSTIFICATION"))));
                }
            }
            Some(T::Parameter) => {
                let (name, value) = (text(o, "NAME"), text(o, "TEXT"));
                if !flag(o, "ISHIDDEN") && !value.is_empty() {
                    visible.push((at(o), value.clone(), fonts.size(o), int(o, "ORIENTATION") as f64 * 90.0, justify(int(o, "JUSTIFICATION"))));
                }
                params.push(Param { name, value });
            }
            Some(T::ImplementationList) => {
                for &m in &children[k] {
                    let im = &objs[m];
                    if im.kind() == Some(T::Implementation) && text(im, "MODELTYPE").eq_ignore_ascii_case("PCBLIB") {
                        footprints.push((flag(im, "ISCURRENT"), text(im, "MODELNAME")));
                    }
                }
            }
            _ if mine => symbol.shapes.extend(shape(o, &f, fonts)),
            _ => {}
        }
    }
    // A parameter shown as `=Name` displays another parameter's value.
    for (q, mut t, size, angle, justify) in visible {
        if let Some(name) = t.strip_prefix('=') {
            t = cf_model::param(&params, name).unwrap_or(name).to_string();
        }
        symbol.shapes.push(Shape::Text(Text { at: f.p(q), text: t, size, angle: f.text_angle(angle), justify }));
    }
    footprints.sort_by_key(|(current, _)| !current);
    Component {
        designator,
        part: part as u32,
        part_count: (int(r, "PARTCOUNT") - 1).max(1) as u32,
        placement: pl,
        symbol,
        lib_ref: text(r, "LIBREFERENCE"),
        description: text(r, "COMPONENTDESCRIPTION"),
        params,
        footprints: footprints.into_iter().map(|(_, n)| n).collect(),
        unique_id: text(r, "UNIQUEID"),
    }

}
