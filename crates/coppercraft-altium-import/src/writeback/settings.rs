//! The settings of a sheet itself, Altium's Document Options: paper size, border, title block,
//! zones, paper colour and the sheet's parameters.

use super::ends::e5;
use super::sch::{new_id, put_text, set_coord, set_flag, set_int};
use super::older;
use coppercraft_altium::sch::{Record, RecordType as T, SchDoc};
use coppercraft_model::sch::Sheet;
use std::collections::BTreeSet;

/// Altium's own zone counts and margin (in 10 mil units) for a custom sheet.
pub(super) const ZONES: (i64, i64, i64) = (6, 4, 20);

/// Whether Altium's title block stands for `template`: Border, Edge Border and None have none.
pub(super) fn title_block(template: &str) -> bool {
    matches!(template, "" | "Standard" | "Column" | "CopperCraft" | "Compact")
}

pub(super) fn border(sheet: &Sheet) -> bool {
    sheet.template != "None" && !sheet.frame.hide_border
}

/// A margin in Altium's 10 mil units.
pub(super) fn margin(sheet: &Sheet) -> i64 {
    if sheet.frame.margin > 0 { ((sheet.frame.margin + 127_000) / 254_000).max(1) } else { ZONES.2 }
}

pub(super) fn zones(count: u32, usual: i64) -> i64 {
    if count > 0 { count.into() } else { usual }
}

/// What came of writing a sheet's settings.
#[derive(Default)]
pub(super) struct Settings {
    /// Records added, and the objects of the parameters that were deleted.
    pub added: usize,
    pub gone: Vec<usize>,
    pub warnings: Vec<String>,
}

/// Write the settings of `sheet` that differ from `was`, the sheet as the file has it.
pub(super) fn write(doc: &mut SchDoc, was: &Sheet, sheet: &Sheet, ids: &mut BTreeSet<String>, kept: &mut BTreeSet<String>) -> Settings {
    let mut out = Settings::default();
    let file = &sheet.file;
    let template = older::template_changed(&was.template, sheet);
    let frame = older::frame_as_read(&was.frame, sheet, kept);
    let mut left = vec![];
    if let Some(head) = doc.objects_mut().iter_mut().find(|r| r.kind() == Some(T::Sheet)) {
        paper(head, was, sheet);
        if template || frame.hide_border != sheet.frame.hide_border {
            set_flag(head, "BORDERON", border(sheet));
            set_flag(head, "TITLEBLOCKON", title_block(&sheet.template));
        }
        if frame.sheet_color != sheet.frame.sheet_color {
            set_int(head, "AREACOLOR", sheet.frame.sheet_color.map_or(crate::sch::PAPER_COLOR, |c| crate::sch::rgb(c.into()).into()));
        }
        if template && !matches!(sheet.template.as_str(), "" | "Standard" | "Edge Border" | "None") {
            let shown = match (title_block(&sheet.template), border(sheet)) {
                (true, _) => "its own standard title block",
                (false, true) => "its own border",
                (false, false) => "no border",
            };
            out.warnings.push(format!("{file}: Altium has no sheet template {}, so the sheet shows {shown} there", sheet.template));
        }
        left.extend([("border colour", was.frame.border_color != sheet.frame.border_color), ("hidden reference zones", was.frame.hide_zones != sheet.frame.hide_zones)].iter().filter(|s| s.1).map(|s| s.0));
    }
    if was.system_font != sheet.system_font && super::fonts::set_system(doc, &sheet.system_font).is_err() {
        left.push("system font");
    }
    if !left.is_empty() {
        out.warnings.push(format!("{file}: changes to the {} are not written back to the SchDoc yet: make them in Altium under Document Options", left.join(", ")));
    }
    if was.params != sheet.params {
        params(doc, was, sheet, ids, &mut out);
    }
    out
}

/// One of Altium's own sizes when the paper is exactly that, else a custom sheet. Zones and
/// margin are only a custom sheet's.
fn paper(head: &mut Record, was: &Sheet, sheet: &Sheet) {
    let framed = |s: &Sheet| (s.frame.x_zones, s.frame.y_zones, s.frame.margin);
    if was.size == sheet.size && framed(was) == framed(sheet) {
        return;
    }
    if framed(sheet) == (0, 0, 0)
        && let Some((style, portrait)) = crate::sch::sheet_style(sheet.size)
    {
        set_flag(head, "USECUSTOMSHEET", false);
        set_int(head, "SHEETSTYLE", style);
        set_int(head, "WORKSPACEORIENTATION", portrait.into());
        return;
    }
    set_flag(head, "USECUSTOMSHEET", true);
    set_coord(head, "CUSTOMX", e5(sheet.size.x));
    set_coord(head, "CUSTOMY", e5(sheet.size.y));
    set_int(head, "CUSTOMXZONES", zones(sheet.frame.x_zones, ZONES.0));
    set_int(head, "CUSTOMYZONES", zones(sheet.frame.y_zones, ZONES.1));
    set_int(head, "CUSTOMMARGINWIDTH", margin(sheet));
}

/// Each parameter goes to the record of its name, one that was only renamed to the record in its
/// place. New ones are written as Altium writes them, and the records of deleted ones go.
fn params(doc: &mut SchDoc, was: &Sheet, sheet: &Sheet, ids: &mut BTreeSet<String>, out: &mut Settings) {
    let at = crate::sch::sheet_params(doc.objects());
    let mut free: BTreeSet<usize> = (0..at.len()).collect();
    let mut twins: Vec<Option<usize>> = sheet.params.iter().map(|p| {
        let k = free.iter().copied().find(|&k| was.params[k].name == p.name)?;
        free.remove(&k);
        Some(k)
    }).collect();
    for (n, twin) in twins.iter_mut().enumerate() {
        if twin.is_none() && free.remove(&n) {
            *twin = Some(n);
        }
    }
    let mut stuck = vec![];
    for (n, (p, twin)) in sheet.params.iter().zip(&twins).enumerate() {
        let old = twin.map(|k| &was.params[k]);
        if old == Some(p) {
            continue;
        }
        let mut r = match twin {
            Some(k) => doc.objects()[at[*k]].clone(),
            None => blank(ids, &format!("{}/parameter/{n}", sheet.file)),
        };
        let put = |r: &mut Record, key, now: &str, old: Option<&str>| if old == Some(now) { Ok(()) } else { put_text(r, key, now) };
        if put(&mut r, "TEXT", &p.value, old.map(|o| &*o.value)).and_then(|()| put(&mut r, "NAME", &p.name, old.map(|o| &*o.name))).is_err() {
            stuck.push(p.name.as_str());
        } else if let Some(k) = twin {
            doc.objects_mut()[at[*k]] = r;
        } else {
            doc.header.records.push(r);
            out.added += 1;
        }
    }
    out.gone.extend(free.iter().map(|&k| at[k]));
    if !stuck.is_empty() {
        out.warnings.push(format!("{}: the sheet parameters {} were not written back (texts with a | or a line break in them cannot be in a SchDoc)", sheet.file, stuck.join(", ")));
    }
}

/// A hidden parameter of the sheet, as Altium keeps them. One without an owner is the sheet's.
fn blank(ids: &mut BTreeSet<String>, seed: &str) -> Record {
    let id = new_id(ids, seed);
    let fields = [("RECORD", "41"), ("OWNERPARTID", "-1"), ("COLOR", "8388608"), ("FONTID", "1"), ("ISHIDDEN", "T"), ("TEXT", ""), ("NAME", ""), ("UNIQUEID", id.as_str())];
    Record::new_text(fields.map(|(k, v)| (k.to_string(), v.as_bytes().to_vec())).into())
}
