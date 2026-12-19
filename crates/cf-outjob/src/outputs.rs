//! The generators behind each output kind.

use crate::{BomFormat, BomSettings, Error, NetlistSettings, PnpSettings, Result, Units};
use cf_geom::{to_mil, to_mm};
use cf_model::pcb::Board;
use cf_model::{Param, Project, param};
use std::collections::BTreeMap;
use std::fmt::Write;

pub(crate) fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() }
}

fn csv_line(fields: &[String]) -> String {
    let mut s = fields.iter().map(|f| csv_field(f)).collect::<Vec<_>>().join(",");
    s.push('\n');
    s
}

/// `R10` after `R2`: split at the first digit and compare the number.
fn designator_key(d: &str) -> (String, u64, String) {
    let at = d.find(|c: char| c.is_ascii_digit()).unwrap_or(d.len());
    let digits: String = d[at..].chars().take_while(|c| c.is_ascii_digit()).collect();
    (d[..at].to_string(), digits.parse().unwrap_or(0), d[at..].to_string())
}

/// The fitted components of the board with the variant's overrides applied.
struct Line {
    designator: String,
    params: Vec<Param>,
    footprint: String,
    description: String,
}

fn lines(project: &Project, board: &Board, variant: Option<&str>, warnings: &mut Vec<String>) -> Vec<Line> {
    let var = variant.and_then(|v| project.variants.iter().find(|x| x.name == v));
    if let (Some(v), None) = (variant, var) {
        warnings.push(format!("variant `{v}` is not in the project: building the base design"));
    }
    let mut out: Vec<Line> = vec![];
    for c in &board.components {
        if var.is_some_and(|v| v.not_fitted.contains(&c.designator)) {
            continue;
        }
        let mut params = c.params.clone();
        if let Some(v) = var {
            for (d, p) in &v.overrides {
                if *d == c.designator {
                    match params.iter_mut().find(|q| q.name.eq_ignore_ascii_case(&p.name)) {
                        Some(q) => q.value = p.value.clone(),
                        None => params.push(p.clone()),
                    }
                }
            }
        }
        let sch = project.sch_components().map(|(_, k)| k).find(|k| k.designator == c.designator);
        let description = sch.map(|k| k.description.clone()).unwrap_or_default();
        if let Some(k) = sch {
            for p in &k.params {
                if param(&params, &p.name).is_none() {
                    params.push(p.clone());
                }
            }
        }
        out.push(Line { designator: c.designator.clone(), params, footprint: c.footprint.name.clone(), description });
    }
    out.sort_by_key(|l| designator_key(&l.designator));
    out
}

fn cell(l: &[&Line], column: &str) -> String {
    let first = l[0];
    let p = |name: &str| param(&first.params, name).unwrap_or("").to_string();
    match column.to_ascii_lowercase().as_str() {
        "designator" => l.iter().map(|x| x.designator.as_str()).collect::<Vec<_>>().join(", "),
        "value" | "comment" => p("Value"),
        "footprint" => first.footprint.clone(),
        "quantity" | "qty" => l.len().to_string(),
        "description" => first.description.clone(),
        // JLCPCB's assembly BOM column; read from an `LCSC` (or `LCSC Part #`) parameter.
        "lcsc part #" | "lcsc part" | "lcsc" | "jlcpcb part #" => if p("LCSC").is_empty() { p("LCSC Part #") } else { p("LCSC") },
        _ => p(column),
    }
}

pub(crate) fn bom(project: &Project, board: &Board, variant: Option<&str>, s: &BomSettings, warnings: &mut Vec<String>) -> Result<String> {
    if s.format == BomFormat::Xlsx {
        return Err(Error::Soon("bom (xlsx)".into()));
    }
    let (columns, rows) = bom_table(project, board, variant, s, warnings);
    Ok(std::iter::once(columns).chain(rows).map(|r| csv_line(&r)).collect())
}

/// The bill of materials as a table: the settings' columns, then one row per line (grouped by value
/// and footprint when `s.group`). Problems such as missing MPNs go to `warnings`.
pub fn bom_table(project: &Project, board: &Board, variant: Option<&str>, s: &BomSettings, warnings: &mut Vec<String>) -> (Vec<String>, Vec<Vec<String>>) {
    let all = lines(project, board, variant, warnings);
    let mut groups: Vec<Vec<&Line>> = vec![];
    if s.group {
        let mut index: BTreeMap<(String, String), usize> = BTreeMap::new();
        for l in &all {
            let key = (param(&l.params, "Value").unwrap_or("").to_string(), l.footprint.clone());
            let i = *index.entry(key).or_insert_with(|| {
                groups.push(vec![]);
                groups.len() - 1
            });
            groups[i].push(l);
        }
        groups.sort_by_key(|g| designator_key(&g[0].designator));
    } else {
        groups = all.iter().map(|l| vec![l]).collect();
    }
    let mut rows = vec![];
    let mut no_lcsc = vec![];
    for g in &groups {
        let mpns: std::collections::BTreeSet<&str> = g.iter().map(|l| param(&l.params, "MPN").unwrap_or("")).collect();
        if g.iter().any(|l| param(&l.params, "MPN").unwrap_or("").is_empty()) {
            let ds: Vec<&str> = g.iter().filter(|l| param(&l.params, "MPN").unwrap_or("").is_empty()).map(|l| l.designator.as_str()).collect();
            warnings.push(format!("no MPN: {}", ds.join(", ")));
        }
        if mpns.len() > 1 && !mpns.contains("") || mpns.len() > 2 {
            warnings.push(format!("{} share a value and footprint but have different MPNs", cell(g, "Designator")));
        }
        if s.columns.iter().any(|c| c.to_ascii_lowercase().starts_with("lcsc")) && cell(g, "LCSC").is_empty() {
            no_lcsc.push(cell(g, "Designator"));
        }
        rows.push(s.columns.iter().map(|c| cell(g, c)).collect());
    }
    if !no_lcsc.is_empty() {
        warnings.push(format!("no LCSC part number (JLCPCB will match by Comment and Footprint, or set an LCSC parameter): {}", no_lcsc.join("; ")));
    }
    (s.columns.clone(), rows)
}

pub(crate) fn pnp(project: &Project, board: &Board, variant: Option<&str>, s: &PnpSettings, warnings: &mut Vec<String>) -> String {
    let (columns, rows) = pnp_table(project, board, variant, s, warnings);
    std::iter::once(columns).chain(rows).map(|r| csv_line(&r)).collect()
}

/// The pick-and-place (centroid) table: designator, value, package, centre X/Y in `s.units`,
/// rotation and side, one row per fitted component.
pub fn pnp_table(project: &Project, board: &Board, variant: Option<&str>, s: &PnpSettings, warnings: &mut Vec<String>) -> (Vec<String>, Vec<Vec<String>>) {
    let all = lines(project, board, variant, warnings);
    let unit = |c| match s.units {
        Units::Mm => to_mm(c),
        Units::Mil => to_mil(c),
    };
    // Column names JLCPCB's and PCBWay's assembly upload recognise.
    let columns = ["Designator", "Val", "Package", "Mid X", "Mid Y", "Rotation", "Layer"].map(String::from).to_vec();
    let mut rows = vec![];
    for l in &all {
        let Some(c) = board.components.iter().find(|c| c.designator == l.designator) else { continue };
        let rot = c.placement.rotation.rem_euclid(360.0);
        let rot = if rot.abs() < 1e-9 { 0.0 } else { rot };
        rows.push(vec![
            l.designator.clone(),
            param(&l.params, "Value").unwrap_or("").to_string(),
            l.footprint.clone(),
            format!("{:.4}", unit(c.placement.at.x)),
            format!("{:.4}", unit(c.placement.at.y)),
            format!("{rot:.2}"),
            if c.bottom() { "Bottom" } else { "Top" }.to_string(),
        ]);
    }
    (columns, rows)
}

pub(crate) fn netlist(project: &Project, _s: &NetlistSettings, warnings: &mut Vec<String>) -> String {
    let nl = cf_connect::netlist(project);
    warnings.extend(nl.warnings.iter().cloned());
    let mut out = String::new();
    for n in &nl.nets {
        let _ = writeln!(out, "{}", n.name);
        for p in &n.pins {
            let _ = writeln!(out, "  {}-{}", p.designator, p.pin);
        }
    }
    out
}
