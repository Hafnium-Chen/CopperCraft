//! The sheet template as a KiCad drawing sheet (`.kicad_wks`), so an exported schematic shows the
//! same border, zones and title block. KiCad has one drawing sheet per project, so the first
//! sheet's template and paper set it. Fields become KiCad's title block variables where it has
//! them (`${TITLE}`, `${REVISION}`, `${ISSUE_DATE}`, `${COMPANY}`, `${#}`, `${##}`, `${FILENAME}`,
//! `${PROJECTNAME}`), the sheet's number, drawn by and checked by go in comments 1
//! to 3, and any other field is a project text variable named by its key in capitals.

use crate::sexpr::{Node, node};
use crate::util::mm;
use cf_model::Project;
use cf_model::frame::{self, Fields, Object, Style, Template};
use cf_model::geom::{Coord, Point};
use cf_model::sch::justify_anchor;

/// The KiCad variable a template field reads.
pub(crate) fn var(field: &str) -> String {
    let k = frame::key(field);
    let v = match k.as_str() {
        "title" => "TITLE",
        "revision" => "REVISION",
        "date" => "ISSUE_DATE",
        "company" => "COMPANY",
        "sheetnumber" => "#",
        "sheettotal" => "##",
        "documentname" => "FILENAME",
        "projectname" => "PROJECTNAME",
        "documentnumber" => "COMMENT1",
        "drawnby" => "COMMENT2",
        "checkedby" => "COMMENT3",
        _ => return format!("${{{}}}", k.to_ascii_uppercase()),
    };
    format!("${{{v}}}")
}

/// `{Field}` text rewritten with KiCad variables.
fn kicad_text(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        let Some(close) = rest[open..].find('}') else { break };
        out.push_str(&rest[..open]);
        out.push_str(&var(&rest[open + 1..open + close]));
        rest = &rest[open + close + 1..];
    }
    out.push_str(rest);
    out
}

fn xy(head: &str, x: Coord, y: Coord, corner: &str) -> Node {
    let n = node(head).num(mm(x)).num(mm(y));
    if corner == "rbcorner" { n } else { n.atom(corner) }
}

fn line(a: (Coord, Coord), b: (Coord, Coord), corner: &str, width: Coord) -> Node {
    node("line").child(node("name").str("")).child(xy("start", a.0, a.1, corner)).child(xy("end", b.0, b.1, corner)).child(node("linewidth").num(mm(width)))
}

fn text(s: &str, at: (Coord, Coord), corner: &str, size: Coord, bold: bool, anchor: (f64, f64)) -> Node {
    let mut font = node("font");
    if bold {
        font = font.atom("bold");
    }
    font = font.child(node("size").num(mm(size)).num(mm(size)));
    let h = if anchor.0 < 0.25 { "left" } else if anchor.0 > 0.75 { "right" } else { "center" };
    let mut j = node("justify").atom(h);
    if anchor.1 < 0.25 {
        j = j.atom("bottom");
    } else if anchor.1 > 0.75 {
        j = j.atom("top");
    }
    node("tbtext").str(s).child(node("name").str("")).child(xy("pos", at.0, at.1, corner)).child(font).child(j)
}

/// The drawing sheet for template `t` on paper `size`, with `logo` (PNG bytes, may be empty) in
/// the logo slot.
pub fn worksheet(t: &Template, size: Point, logo: &[u8]) -> String {
    let logo = t.logo(logo);
    let m = mm(t.margin);
    let mut root = node("kicad_wks").child(node("version").int(20231118)).child(node("generator").str("coppercraft")).child(
        node("setup")
            .child(node("textsize").num(1.5).num(1.5))
            .child(node("linewidth").num(mm(t.line_width)))
            .child(node("textlinewidth").num(0.15))
            .child(node("left_margin").num(m))
            .child(node("right_margin").num(m))
            .child(node("top_margin").num(m))
            .child(node("bottom_margin").num(m)),
    );
    let s = t.strip;
    let rect = |off: Coord, w: Coord| node("rect").child(node("name").str("")).child(xy("start", off, off, "ltcorner")).child(xy("end", off, off, "rbcorner")).child(node("linewidth").num(mm(w)));
    if t.frame_width > 0 {
        if s > 0 {
            root = root.child(rect(0, if t.outer_width > 0 { t.outer_width } else { t.frame_width }));
        }
        root = root.child(rect(s, t.frame_width));
    }
    // Zones, from the first sheet's paper: the same counts and spacing frame::draw uses.
    let (w, h) = (size.x - 2 * t.margin - 2 * s, size.y - 2 * t.margin - 2 * s);
    if s > 0 && t.zone > 0 && w > 0 && h > 0 {
        let count = |len: Coord| ((len as f64 / t.zone as f64).round() as i64).max(2);
        let (nx, ny) = (count(w), count(h));
        let tick = if t.zone_ticks > 0 { t.zone_ticks.min(s) } else { s };
        let lh = (s * 2 / 5).max(1_000_000);
        for i in 0..nx {
            let x0 = s + w * i / nx;
            let xm = s + (w * i + w * (i + 1)) / nx / 2;
            for corner in ["ltcorner", "lbcorner"] {
                if i > 0 {
                    root = root.child(line((x0, 0), (x0, tick), corner, t.line_width));
                }
                root = root.child(text(&(i + 1).to_string(), (xm, s / 2), corner, lh, false, (0.5, 0.5)));
            }
        }
        for j in 0..ny {
            let y0 = s + h * j / ny;
            let ym = s + (h * j + h * (j + 1)) / ny / 2;
            let letter = zone_letter(j as usize);
            for corner in ["ltcorner", "rtcorner"] {
                if j > 0 {
                    root = root.child(line((0, y0), (tick, y0), corner, t.line_width));
                }
                root = root.child(text(&letter, (s / 2, ym), corner, lh, false, (0.5, 0.5)));
            }
        }
    }
    // The title block: our coordinates run left and up from the border's bottom right corner,
    // KiCad's from the margin's, so x flips and both move in by the strip.
    let at = |p: Point| (s - p.x, s + p.y);
    let block = t.block();
    for o in &t.objects {
        root = match o {
            Object::Line { a, b, .. } if a != b => root.child(line(at(*a), at(*b), "rbcorner", t.line_width)),
            Object::Line { .. } => root,
            Object::Rect { min, max, .. } => {
                let width = if *min == block.min && *max == block.max && t.frame_width > 0 { t.frame_width } else { t.line_width };
                root.child(node("rect").child(node("name").str("")).child(xy("start", at(*max).0, at(*min).1, "rbcorner")).child(xy("end", at(*min).0, at(*max).1, "rbcorner")).child(node("linewidth").num(mm(width))))
            }
            Object::Text { at: p, text: s, size, justify, style, .. } => {
                let s = if *style == Style::Label { s.to_uppercase() } else { s.clone() };
                root.child(text(&kicad_text(&s), at(*p), "rbcorner", *size, matches!(style, Style::Label | Style::Strong), justify_anchor(*justify)))
            }
            Object::Logo { min, max, .. } => {
                let c = ((at(*min).0 + at(*max).0) / 2, (at(*min).1 + at(*max).1) / 2);
                match bitmap(logo, c, (max.x - min.x, max.y - min.y)) {
                    Some(b) => root.child(b),
                    None => root.child(text("${COMPANY}", c, "rbcorner", ((max.y - min.y) / 5).min(3_000_000), true, (0.5, 0.5))),
                }
            }
        };
    }
    root.to_text()
}

/// Zone letters down the side, as frame::draw names them: A at the top, skipping I and O.
fn zone_letter(i: usize) -> String {
    const L: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ";
    if i < L.len() { (L[i] as char).to_string() } else { format!("{}{}", L[i / L.len() - 1] as char, L[i % L.len()] as char) }
}

/// The logo as a KiCad bitmap centred on `c` and scaled to fit `size`, or `None` when there is no
/// PNG to read.
fn bitmap(png: &[u8], c: (Coord, Coord), size: (Coord, Coord)) -> Option<Node> {
    if png.len() < 24 || &png[..8] != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let (pw, ph) = (u32::from_be_bytes(png[16..20].try_into().ok()?) as f64, u32::from_be_bytes(png[20..24].try_into().ok()?) as f64);
    if pw <= 0.0 || ph <= 0.0 {
        return None;
    }
    // KiCad shows a bitmap at 300 ppi times its scale.
    let px_mm = 25.4 / 300.0;
    let scale = (mm(size.0) / (pw * px_mm)).min(mm(size.1) / (ph * px_mm));
    let mut data = node("pngdata");
    for chunk in png.chunks(32) {
        data = data.child(node("data").str(&chunk.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ")));
    }
    Some(node("bitmap").child(node("name").str("")).child(xy("pos", c.0, c.1, "rbcorner")).child(node("scale").num(scale)).child(data))
}

/// A sheet's `title_block`: the values KiCad's own variables read.
pub fn title_block(f: &Fields) -> Node {
    let get = |k: &str| f.get(k).unwrap_or("").to_string();
    let mut n = node("title_block");
    for (head, k) in [("title", "Title"), ("date", "Date"), ("rev", "Revision"), ("company", "Company")] {
        let v = get(k);
        if !v.is_empty() {
            n = n.child(node(head).str(&v));
        }
    }
    for (i, k) in ["DocumentNumber", "DrawnBy", "CheckedBy"].into_iter().enumerate() {
        let v = get(k);
        if !v.is_empty() {
            n = n.child(node("comment").int(i as i64 + 1).str(&v));
        }
    }
    n
}

/// The KiCad variables KiCad fills itself, from the title block, page and file.
fn built_in_var(name: &str) -> bool {
    matches!(name, "TITLE" | "REVISION" | "ISSUE_DATE" | "COMPANY" | "#" | "##" | "FILENAME" | "PROJECTNAME") || name.starts_with("COMMENT")
}

/// Project text variables for the fields KiCad has no title block slot for (revision history
/// rows, the paper size and other parameters). Every one the template shows is declared, empty
/// when unset, because KiCad prints an undefined `${VAR}` as written.
pub fn text_variables(project: &Project, t: &Template, fields: &Fields) -> serde_json::Map<String, serde_json::Value> {
    let mut out = serde_json::Map::new();
    let mut put = |field: &str, value: &str| {
        let v = var(field);
        let name = &v[2..v.len() - 1];
        if !built_in_var(name) && (!value.is_empty() || !out.contains_key(name)) {
            out.insert(name.to_string(), serde_json::Value::String(value.to_string()));
        }
    };
    for o in &t.objects {
        if let Object::Text { text, .. } = o {
            let mut rest = text.as_str();
            while let Some(open) = rest.find('{') {
                let Some(close) = rest[open..].find('}') else { break };
                let field = &rest[open + 1..open + close];
                put(field, fields.get(field).unwrap_or(""));
                rest = &rest[open + close + 1..];
            }
        }
    }
    for p in project.params.iter().filter(|p| !p.value.trim().is_empty()) {
        put(&p.name, &p.value);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use cf_model::geom::{mm as nm, pt};

    #[test]
    fn templates_become_drawing_sheets() {
        let t = frame::built_in().into_iter().find(|t| t.name == frame::DEFAULT).unwrap();
        let text = worksheet(&t, pt(nm(297.0), nm(210.0)), &[]);
        let parsed = crate::sexpr::parse(&text).unwrap();
        assert_eq!(parsed.head(), Some("kicad_wks"));
        for want in ["${TITLE}", "${REVISION}", "${ISSUE_DATE}", "${COMMENT1}", "${COMMENT2}", "${#} / ${##}", "${FILENAME}", "${SIZE}", "${REV1DATE}", "${COMPANY}", "\"DOCUMENT\""] {
            assert!(text.contains(want), "{want} missing");
        }
        for zone in ["\"1\"", "\"5\"", "\"A\"", "\"D\""] {
            assert!(!text.contains(zone), "unexpected reference label {zone}");
        }
        assert_eq!(var("Rev1 Note"), "${REV1NOTE}");
        assert_eq!(var("Drawn By"), "${COMMENT2}");

        // Every variable the template shows is declared, so an empty revision row stays blank.
        let mut p = Project::default();
        p.params.push(cf_model::Param { name: "Rev1".into(), value: "A".into() });
        let mut f = Fields::default();
        f.set("Size", "A4");
        f.set("Rev1", "A");
        let vars = text_variables(&p, &t, &f);
        assert_eq!(vars["SIZE"], "A4");
        assert_eq!(vars["REV1"], "A");
        assert_eq!(vars["REV3BY"], "");
        assert!(!vars.contains_key("TITLE") && !vars.contains_key("COMMENT1"));
    }
}
