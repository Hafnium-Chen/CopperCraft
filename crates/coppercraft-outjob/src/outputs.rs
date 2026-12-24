//! The generators behind each output kind.

use crate::{BomFormat, BomSettings, NetlistSettings, PnpSettings, Result, Units};
use coppercraft_geom::{Point, to_mil, to_mm};
use coppercraft_model::pcb::{Board, Kind};
use coppercraft_model::{Param, Project, Variant, panel, param, params, sch};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write;

/// One CSV cell, in quotes when it needs them.
pub fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() }
}

fn csv_line(fields: &[String]) -> String {
    let mut s = fields.iter().map(|f| csv_field(f)).collect::<Vec<_>>().join(",");
    s.push('\n');
    s
}

use coppercraft_model::designator_key;

/// Text safe inside XML or HTML: `& < > "` escaped and control characters other than newline and tab dropped.
/// The one escape every XML/HTML writer here uses.
pub fn xml_escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            c if c.is_control() && !matches!(c, '\n' | '\t') => {}
            c => o.push(c),
        }
    }
    o
}

/// The fitted components of the board with the variant's overrides applied.
struct Line {
    designator: String,
    params: Vec<Param>,
    footprint: String,
    description: String,
    /// False for a part the variant or a DNP parameter leaves off, kept only when the BOM lists not-fitted parts.
    fitted: bool,
    /// False for a part whose Type keeps it out of the BOM, such as Standard (No BOM).
    in_bom: bool,
    /// This part's place in `board.components` (0 on a schematic-only line): designators can repeat.
    index: usize,
}

/// A DNP (do not populate) parameter set to yes, true or 1 leaves the part out of the build files.
pub fn is_dnp(params: &[Param]) -> bool {
    ["DNP", "Do Not Populate"].iter().any(|n| param(params, n).is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "yes" | "true" | "1" | "dnp")))
}

/// The first schematic part of each designator.
pub fn schematic_parts(project: &Project) -> HashMap<&str, &sch::Component> {
    let mut parts = HashMap::new();
    for (_, k) in project.sch_components() {
        parts.entry(k.designator.as_str()).or_insert(k);
    }
    parts
}

/// The schematic part of board part `designator`: a panel copy (`R1_3`) takes the one of the board it came from.
pub fn schematic_part<'a>(parts: &HashMap<&str, &'a sch::Component>, designator: &str) -> Option<&'a sch::Component> {
    parts.get(designator).or_else(|| parts.get(panel::base_designator(designator)?)).copied()
}

/// The parameters every build file gives a part: its `own`, those only its schematic part has, then what
/// the variant changes. With no Value after that, its Comment is the value, `=Name` followed; one
/// that leads nowhere is none. An alternate always has a value by then, so it never takes the original's Comment.
pub fn built_params(designator: &str, own: &[Param], sch: Option<&sch::Component>, variant: Option<&Variant>) -> Vec<Param> {
    let mut all = own.to_vec();
    for p in sch.iter().flat_map(|k| &k.params) {
        if param(&all, &p.name).is_none() {
            all.push(p.clone());
        }
    }
    // After the schematic's, so a `=Name` comment finds a parameter only the schematic part has.
    if let Some(v) = variant {
        v.apply(designator, &mut all);
    }
    if param(&all, "Value").is_none_or(|v| v.trim().is_empty()) {
        let comment = match sch {
            Some(k) => params::comment_with_params(k, &all),
            None => param(&all, "Comment").and_then(|c| params::reference_name(c).map_or(Some(c), |n| param(&all, n))).map(str::to_string),
        };
        if let Some(value) = comment.filter(|c| !c.trim().is_empty() && c != "*" && params::reference_name(c).is_none()) {
            match all.iter_mut().find(|p| p.name.eq_ignore_ascii_case("Value")) {
                Some(p) => p.value = value,
                None => all.push(Param { name: "Value".into(), value }),
            }
        }
    }
    all
}

/// The one fitted decision: a part left off (by the variant or DNP) is dropped unless the BOM lists not-fitted
/// parts, in which case it is kept and marked. False means drop the line.
fn keep(fitted: &mut bool, left_off: bool, keep_unfitted: bool) -> bool {
    if left_off {
        *fitted = false;
    }
    !left_off || keep_unfitted
}

/// Variant `variant` of the design, by the designators of `board` (or of the sheets), with the
/// warnings it earns.
pub(crate) fn variant_for(design: &coppercraft_connect::channels::Design, board: Option<&Board>, variant: Option<&str>, warnings: &mut Vec<String>) -> Option<Variant> {
    let name = variant?;
    let Some(def) = design.project.variants.iter().find(|x| x.name == name) else {
        warnings.push(format!("variant `{name}` is not in the project: building the base design"));
        return None;
    };
    let index = coppercraft_connect::variants::Index::new(design);
    if let Some(board) = board.filter(|_| !def.not_fitted.is_empty() || !def.overrides.is_empty()) {
        let unkeyed = coppercraft_connect::variants::unkeyed(&index, std::slice::from_ref(def), board);
        if !unkeyed.is_empty() {
            warnings.push(format!("variant {name} applies to none of {}: the board does not say which schematic part it is, so run Update PCB", unkeyed.join(", ")));
        }
    }
    Some(index.view(&design.project, def, board))
}

fn lines(project: &Project, board: Option<&Board>, variant: Option<&str>, warnings: &mut Vec<String>) -> Vec<Line> {
    lines_with(project, board, variant, warnings, false)
}

fn lines_with(project: &Project, board: Option<&Board>, variant: Option<&str>, warnings: &mut Vec<String>, keep_unfitted: bool) -> Vec<Line> {
    // Every channel of a repeated sheet has its own parts.
    let design = coppercraft_connect::channels::parts(project);
    let view = variant_for(&design, board, variant, warnings);
    let var = view.as_ref();
    let project = &*design.project;
    let described = |d: &str, own: &str| var.map_or(own, |v| v.description(d, own)).to_string();
    let mut out: Vec<Line> = vec![];
    // A project without a board takes its bill from the schematic, one line per part.
    let Some(board) = board else {
        let mut seen = BTreeSet::new();
        for (_, k) in project.sch_components() {
            if !seen.insert(k.designator.clone()) {
                continue;
            }
            let mut fitted = true;
            if !keep(&mut fitted, var.is_some_and(|v| v.not_fitted.contains(&k.designator)), keep_unfitted) {
                continue;
            }
            let mut params = built_params(&k.designator, &k.params, Some(k), var);
            if !keep(&mut fitted, is_dnp(&params), keep_unfitted) {
                continue;
            }
            if param(&params, "Value").is_none() {
                params.push(Param { name: "Value".into(), value: k.lib_ref.clone() });
            }
            out.push(Line { designator: k.designator.clone(), params, footprint: k.footprints.first().cloned().unwrap_or_default(), description: described(&k.designator, &k.description), fitted, in_bom: k.attrs.kind.in_bom(), index: 0 });
        }
        out.sort_by_key(|l| designator_key(&l.designator));
        return out;
    };
    let parts = schematic_parts(project);
    for (index, c) in board.components.iter().enumerate() {
        let mut fitted = true;
        if !keep(&mut fitted, var.is_some_and(|v| v.not_fitted.contains(&c.designator)), keep_unfitted) {
            continue;
        }
        let sch = schematic_part(&parts, &c.designator);
        let description = described(&c.designator, sch.map_or("", |k| &k.description));
        let params = built_params(&c.designator, &c.params, sch, var);
        if !keep(&mut fitted, is_dnp(&params), keep_unfitted) {
            continue;
        }
        out.push(Line { designator: c.designator.clone(), params, footprint: c.footprint.name.clone(), description, fitted, in_bom: sch.is_none_or(|k| k.attrs.kind.in_bom()), index });
    }
    out.sort_by_key(|l| designator_key(&l.designator));
    out
}

/// Warn about the schematic parts that would be bought and fitted but are on no board, so a bill
/// taken from the board leaves them out: a part with no footprint (a symbol-only library part)
/// never reaches the board, and nothing else in the bill would say it is missing.
fn off_board(project: &Project, board: Option<&Board>, variant: Option<&str>, warnings: &mut Vec<String>) {
    let Some(board) = board else { return };
    let design = coppercraft_connect::channels::parts(project);
    let view = variant_for(&design, Some(board), variant, &mut vec![]);
    let (var, project) = (view.as_ref(), &*design.project);
    let parts = schematic_parts(project);
    let placed: std::collections::HashSet<&str> = project.boards.iter().flat_map(|b| &b.components).flat_map(|c| [Some(c.designator.as_str()), panel::base_designator(&c.designator)]).flatten().collect();
    let mut missing: Vec<&str> = parts
        .iter()
        .filter(|(d, k)| !d.ends_with('?') && !placed.contains(**d) && k.attrs.kind.in_bom() && !var.is_some_and(|v| v.not_fitted.iter().any(|n| n == *d)) && !is_dnp(&k.params))
        .map(|(d, _)| *d)
        .collect();
    if missing.is_empty() {
        return;
    }
    missing.sort_by_key(|d| designator_key(d));
    warnings.push(format!(
        "not in this bill, because not on the board: {}. A part with no footprint stays off the board (sch.tools.component_rule_check names them; give it a footprint, then pcb.update_from_schematic); set DNP to yes on a part that is not to be bought",
        missing.join(", ")
    ));
}

/// A column as `Header=Source`: the header written to the file, and the field it is filled from
/// (`LCSC Part #=LCSC`). A plain name is both.
fn split_column(c: &str) -> (&str, &str) {
    c.split_once('=').map_or((c.trim(), c.trim()), |(h, f)| (h.trim(), f.trim()))
}

/// The endings that make a column of your own an order number, compared without case or spaces.
const ORDER_NUMBER_ENDINGS: [&str; 8] = ["pn", "p/n", "partnumber", "part#", "sku", "ordercode", "ordernumber", "stockcode"];

/// Whether `column` names an order number the BOM does not already know (`Digikey PN`, `Farnell Order Code`).
/// The maker's part number is not one: parts that differ only there share a line, with a warning.
fn custom_order_number(column: &str) -> bool {
    let c = column.to_ascii_lowercase();
    if matches!(c.as_str(), "mpn" | "mfg part #" | "manufacturer part number" | "part number") {
        return false;
    }
    let c: String = c.split_whitespace().collect();
    ORDER_NUMBER_ENDINGS.iter().any(|e| c.ends_with(e))
}

fn cell(l: &[&Line], column: &str) -> String {
    let first = l[0];
    let p = |name: &str| param(&first.params, name).unwrap_or("").to_string();
    match column.to_ascii_lowercase().as_str() {
        "fitted" => if first.fitted { "Yes" } else { "No" }.to_string(),
        "designator" => l.iter().map(|x| x.designator.as_str()).collect::<Vec<_>>().join(", "),
        "value" | "comment" => p("Value"),
        "footprint" | "package" => first.footprint.clone(),
        "mpn" | "mfg part #" | "manufacturer part number" | "part number" => p("MPN"),
        "quantity" | "qty" => l.len().to_string(),
        "description" => if first.description.is_empty() { p("Description") } else { first.description.clone() },
        "manufacturer" => p("Manufacturer"),
        // The supplier and its part number; an LCSC number stands in when none is named.
        "supplier" | "supplier 1" => if p("Supplier").is_empty() && !(p("LCSC").is_empty() && p("LCSC Part #").is_empty()) { "LCSC".to_string() } else { p("Supplier") },
        "supplier pn" | "supplier part number" | "supplier part number 1" | "supplier part #" => {
            let own = p("Supplier PN");
            if !own.is_empty() { own } else if !p("LCSC").is_empty() { p("LCSC") } else { p("LCSC Part #") }
        }
        // The LCSC distributor part number, read from an `LCSC` (or `LCSC Part #`) parameter.
        "lcsc part #" | "lcsc part" | "lcsc" => if p("LCSC").is_empty() { p("LCSC Part #") } else { p("LCSC") },
        // A column of your own: where the parts of a line differ, all their values, in designator order.
        _ => {
            let mut all: Vec<&str> = vec![];
            for x in l {
                let v = param(&x.params, column).unwrap_or("");
                if !all.contains(&v) {
                    all.push(v);
                }
            }
            if let [one] = all[..] { one.to_string() } else { all.iter().map(|v| if v.is_empty() { "-" } else { v }).collect::<Vec<_>>().join("; ") }
        }
    }
}

pub(crate) fn bom(project: &Project, board: Option<&Board>, variant: Option<&str>, s: &BomSettings, warnings: &mut Vec<String>) -> Result<Vec<u8>> {
    let (columns, rows) = bom_table_from_lines(lines_with(project, board, variant, warnings, s.include_not_fitted), s, warnings);
    off_board(project, board, variant, warnings);
    if s.format == BomFormat::Xlsx {
        return crate::xlsx::workbook("Bill of Materials", &columns, &rows, &["Quantity", "Qty", "Item #", "Item"]);
    }
    Ok(bom_text(columns, rows, s.format))
}

/// [`not_fitted`] by the schematic alone, for parts that are not on a board.
pub(crate) fn not_fitted_on_sheets(project: &Project, variant: Option<&str>) -> Vec<String> {
    lines_with(project, None, variant, &mut vec![], true).into_iter().filter(|l| !l.fitted).map(|l| l.designator).collect()
}

/// The designators the variant or a DNP parameter leaves off the board, in designator order.
pub fn not_fitted(project: &Project, board: &Board, variant: Option<&str>) -> Vec<String> {
    lines_with(project, Some(board), variant, &mut vec![], true).into_iter().filter(|l| !l.fitted).map(|l| l.designator).collect()
}

/// A BOM table as tab-separated text, an HTML table or CSV (the other formats are binary: use `bom_xlsx`).
pub fn bom_text(columns: Vec<String>, rows: Vec<Vec<String>>, format: BomFormat) -> Vec<u8> {
    match format {
        BomFormat::Tsv => std::iter::once(columns).chain(rows).map(|r| r.iter().map(|f| f.replace(['\t', '\n', '\r'], " ")).collect::<Vec<_>>().join("\t") + "\n").collect::<String>().into_bytes(),
        BomFormat::Html => {
            let row = |cells: &[String], tag: &str| format!("<tr>{}</tr>\n", cells.iter().map(|c| format!("<{tag}>{}</{tag}>", xml_escape(c))).collect::<String>());
            let mut out = format!("<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\"><title>Bill of Materials</title></head>\n<body>\n<table border=\"1\" cellspacing=\"0\" cellpadding=\"4\">\n{}", row(&columns, "th"));
            for r in &rows {
                out.push_str(&row(r, "td"));
            }
            out.push_str("</table>\n</body></html>\n");
            out.into_bytes()
        }
        _ => std::iter::once(columns).chain(rows).map(|r| csv_line(&r)).collect::<String>().into_bytes(),
    }
}

/// The BOM as an .xlsx workbook (the table `bom_table` builds).
pub fn bom_xlsx(project: &Project, board: &Board, variant: Option<&str>, s: &BomSettings, warnings: &mut Vec<String>) -> Result<Vec<u8>> {
    bom(project, Some(board), variant, &BomSettings { format: BomFormat::Xlsx, ..s.clone() }, warnings)
}

/// The bill of materials as a table: the settings' columns, then one row per line (grouped by value
/// and footprint when `s.group`). Problems such as missing MPNs go to `warnings`.
pub fn bom_table(project: &Project, board: &Board, variant: Option<&str>, s: &BomSettings, warnings: &mut Vec<String>) -> (Vec<String>, Vec<Vec<String>>) {
    let table = bom_table_from_lines(lines_with(project, Some(board), variant, warnings, s.include_not_fitted), s, warnings);
    off_board(project, Some(board), variant, warnings);
    table
}

fn bom_table_from_lines(mut all: Vec<Line>, s: &BomSettings, warnings: &mut Vec<String>) -> (Vec<String>, Vec<Vec<String>>) {
    all.retain(|l| l.in_bom);
    let mut groups: Vec<Vec<&Line>> = vec![];
    if s.group {
        let by = if s.group_by.is_empty() { BomSettings::default_group_by() } else { s.group_by.clone() };
        let mut index: BTreeMap<Vec<String>, usize> = BTreeMap::new();
        for l in &all {
            let mut key: Vec<String> = by.iter().map(|c| cell(&[l], split_column(c).1)).collect();
            // One line is one orderable part, whatever it is grouped by: never merge different order numbers.
            // That includes the order numbers in columns of your own, when the BOM lists them.
            let own = s.columns.iter().map(|c| split_column(c).1).filter(|c| custom_order_number(c));
            key.extend(["LCSC", "Supplier PN"].into_iter().chain(own).map(|c| cell(&[l], c).trim().to_string()));
            key.push(l.fitted.to_string());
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
    // Altium sorts by any column, ascending or descending: `sort` lists `Column [asc|desc]`, first the most significant.
    let keys: Vec<(String, bool)> = s.sort.iter().map(|k| match k.trim().rsplit_once(' ') {
        Some((c, d)) if d.eq_ignore_ascii_case("desc") => (split_column(c).1.to_string(), true),
        Some((c, d)) if d.eq_ignore_ascii_case("asc") => (split_column(c).1.to_string(), false),
        _ => (split_column(k).1.to_string(), false),
    }).collect();
    if !keys.is_empty() {
        groups.sort_by(|a, b| {
            for (c, desc) in &keys {
                let (x, y) = (cell(a, c), cell(b, c));
                let o = match (x.trim().parse::<f64>(), y.trim().parse::<f64>()) {
                    (Ok(p), Ok(q)) => p.total_cmp(&q),
                    _ if c.eq_ignore_ascii_case("designator") => designator_key(&a[0].designator).cmp(&designator_key(&b[0].designator)),
                    _ => x.to_ascii_lowercase().cmp(&y.to_ascii_lowercase()),
                };
                if o.is_ne() {
                    return if *desc { o.reverse() } else { o };
                }
            }
            std::cmp::Ordering::Equal
        });
    }
    // Not-fitted parts are listed with a Fitted column so they cannot be mistaken for the build.
    let mut columns = s.columns.clone();
    if s.include_not_fitted && !columns.iter().any(|c| split_column(c).1.eq_ignore_ascii_case("fitted")) {
        columns.push("Fitted".into());
    }
    let s = &BomSettings { columns, ..s.clone() };
    let mut rows = vec![];
    let (mut no_lcsc, mut no_value) = (vec![], vec![]);
    for g in &groups {
        // A part that is not fitted has nothing to warn about.
        if g[0].fitted {
            if cell(g, "Value").trim().is_empty() {
                no_value.push(cell(g, "Designator"));
            }
            let mpns: std::collections::BTreeSet<&str> = g.iter().map(|l| param(&l.params, "MPN").unwrap_or("")).collect();
            if g.iter().any(|l| param(&l.params, "MPN").unwrap_or("").is_empty()) {
                let ds: Vec<&str> = g.iter().filter(|l| param(&l.params, "MPN").unwrap_or("").is_empty()).map(|l| l.designator.as_str()).collect();
                warnings.push(format!("no MPN: {}", ds.join(", ")));
            }
            if mpns.len() > 1 && !mpns.contains("") || mpns.len() > 2 {
                warnings.push(format!("{} share a value and footprint but have different MPNs", cell(g, "Designator")));
            }
            if s.columns.iter().any(|c| split_column(c).1.to_ascii_lowercase().starts_with("lcsc")) && cell(g, "LCSC").is_empty() {
                no_lcsc.push(cell(g, "Designator"));
            }
        }
        let n = rows.len() + 1;
        rows.push(s.columns.iter().map(|c| match split_column(c).1.to_ascii_lowercase().as_str() {
            "item #" | "item" | "line #" | "line#" | "#" => n.to_string(),
            f => cell(g, f),
        }).collect());
    }
    if !no_lcsc.is_empty() {
        warnings.push(format!(
            "no LCSC part for {}: JLC will query or skip these lines (set an LCSC parameter to the number checked on jlcpcb.com/parts for the part's MPN)",
            no_lcsc.join("; ")
        ));
    }
    if !no_value.is_empty() {
        warnings.push(format!(
            "no Comment for {}: the BOM line has no value, so the assembler cannot check the part (set a Value parameter, such as 10k or the part name)",
            no_value.join("; ")
        ));
    }
    (s.columns.iter().map(|c| split_column(c).0.to_string()).collect(), rows)
}

pub(crate) fn pnp(project: &Project, board: &Board, variant: Option<&str>, s: &PnpSettings, warnings: &mut Vec<String>) -> String {
    let (columns, rows) = pnp_table(project, board, variant, s, warnings);
    if !s.is_altium() {
        return std::iter::once(columns).chain(rows).map(|r| csv_line(&r)).collect();
    }
    // Altium's Pick Place file: a header block, then every field in quotes.
    let (date, time) = crate::run::now_parts();
    let unit = match s.units {
        Units::Mm => "mm",
        Units::Mil => "mil",
    };
    let mut out = String::new();
    let _ = writeln!(out, "\"CopperCraft Pick and Place Locations\"\n\"{}\"\n\"{}\"\n\"File Design Information:\"\n", project.name, "=".repeat(121));
    let _ = writeln!(out, "\"Date:       {date}\"\n\"Time:       {time}\"\n\"Revision:   Not in VersionControl\"");
    let _ = writeln!(out, "\"Variant:    {}\"\n\"Units used: {unit}\"\n", variant.unwrap_or("No variations"));
    for r in std::iter::once(columns).chain(rows) {
        out.push_str(&r.iter().map(|f| format!("\"{}\"", f.replace('"', "\"\""))).collect::<Vec<_>>().join(","));
        out.push('\n');
    }
    out
}

/// Where Altium says a part is (its Center-X, Center-Y): the middle of the box around its pads'
/// centres, square to the board. A part without pads is at its reference point.
fn pads_centre(c: &coppercraft_model::pcb::Component) -> Point {
    let at = || c.footprint.items.iter().filter_map(|i| if let Kind::Pad(p) = &i.kind { Some(c.placement.apply(p.at)) } else { None });
    let middle = |f: fn(Point) -> i64| Some((at().map(f).min()? + at().map(f).max()?) / 2);
    middle(|p| p.x).zip(middle(|p| p.y)).map_or(c.placement.at, |(x, y)| Point { x, y })
}

/// The pick-and-place (centroid) table: designator, value, package, centre X/Y in `s.units`,
/// (the middle of its pads, [`pads_centre`]), rotation and side, one row per fitted component.
pub fn pnp_table(project: &Project, board: &Board, variant: Option<&str>, s: &PnpSettings, warnings: &mut Vec<String>) -> (Vec<String>, Vec<Vec<String>>) {
    let all = lines(project, Some(board), variant, warnings);
    let unit = |c| match s.units {
        Units::Mm => to_mm(c),
        Units::Mil => to_mil(c),
    };
    let columns = if s.columns.is_empty() { PnpSettings::generic_columns() } else { s.columns.clone() };
    let altium = s.is_altium();
    let suffix = if altium { if s.units == Units::Mm { "mm" } else { "mil" } } else { "" };
    let origin = board.options.as_ref().map(|o| o.origin).filter(|_| !s.absolute).unwrap_or_default();
    let mut rows = vec![];
    for l in &all {
        let c = &board.components[l.index];
        let rot = if s.jlcpcb { crate::jlc::cpl_rotation(c) } else { c.placement.rotation.rem_euclid(360.0) };
        let rot = if rot.abs() < 1e-9 { 0.0 } else { rot };
        let at = if s.jlcpcb { crate::jlc::centroid(c) } else { pads_centre(c) };
        // From the board's user origin, as the Gerbers and drill files are, so the files line up.
        let at = Point { x: at.x - origin.x, y: at.y - origin.y };
        let p = |name: &str| param(&l.params, name).unwrap_or("").to_string();
        rows.push(columns.iter().map(|col| match split_column(col).1.to_ascii_lowercase().as_str() {
            "designator" | "ref" | "refdes" => l.designator.clone(),
            "value" | "val" | "comment" => p("Value"),
            "footprint" | "package" => l.footprint.clone(),
            "x" | "mid x" | "posx" | "center-x(mm)" | "center-x(mil)" => format!("{:.4}{suffix}", unit(at.x)),
            "y" | "mid y" | "posy" | "center-y(mm)" | "center-y(mil)" => format!("{:.4}{suffix}", unit(at.y)),
            "rotation" | "rot" if altium => format!("{}", (rot * 1000.0).round() / 1000.0),
            "rotation" | "rot" => format!("{rot:.2}"),
            "layer" if altium => if c.bottom() { "BottomLayer" } else { "TopLayer" }.to_string(),
            "description" if altium => if l.description.is_empty() { p("Description") } else { l.description.clone() },
            "side" | "layer" => if c.bottom() { "Bottom" } else { "Top" }.to_string(),
            _ => p(split_column(col).1),
        }).collect());
    }
    let head = columns.iter().map(|c| { let h = split_column(c).0; if altium && s.units == Units::Mil { h.replace("(mm)", "(mil)") } else { h.to_string() } }).collect();
    (head, rows)
}

/// What a netlist says about each part: designator, footprint, value.
fn netlist_parts(project: &Project) -> Vec<(String, String, String)> {
    let mut seen = BTreeSet::new();
    let mut parts: Vec<(String, String, String)> = vec![];
    for (_, k) in coppercraft_connect::channels::parts(project).project.sch_components() {
        if !seen.insert(k.designator.clone()) {
            continue;
        }
        let value = param(&k.params, "Value").or_else(|| param(&k.params, "Comment")).map_or_else(|| k.lib_ref.clone(), str::to_string);
        parts.push((k.designator.clone(), k.footprints.first().cloned().unwrap_or_default(), value));
    }
    parts.sort_by_key(|p| designator_key(&p.0));
    parts
}

/// The names of the parts that have a dot (R1.2, a channel of a repeated sheet) for the formats
/// where the dot ends the designator: R1_2, or with more underscores when another part has that.
fn undotted(parts: &[(String, String, String)]) -> BTreeMap<String, String> {
    let mut taken: BTreeSet<String> = parts.iter().map(|p| p.0.clone()).collect();
    let mut out = BTreeMap::new();
    for (d, _, _) in parts.iter().filter(|p| p.0.contains('.')) {
        let mut name = d.replace('.', "_");
        while !taken.insert(name.clone()) {
            name.push('_');
        }
        out.insert(d.clone(), name);
    }
    out
}

pub(crate) fn netlist(project: &Project, s: &NetlistSettings, warnings: &mut Vec<String>) -> String {
    use crate::NetlistFormat;
    let nl = coppercraft_connect::netlist(project);
    warnings.extend(nl.warnings.iter().cloned());
    let parts = netlist_parts(project);
    let plain = if matches!(s.format, NetlistFormat::Pads | NetlistFormat::Telesis) { undotted(&parts) } else { BTreeMap::new() };
    let name = |d: &str| plain.get(d).cloned().unwrap_or_else(|| d.to_string());
    if !plain.is_empty() {
        let list = plain.iter().map(|(d, n)| format!("{d} is {n}")).collect::<Vec<_>>().join(", ");
        warnings.push(format!("this netlist format ends a designator at the dot, so parts of repeated sheets have other names in it than on the board: {list}"));
    }
    // Nets with at least one pin, in name order.
    let nets: Vec<&coppercraft_connect::Net> = nl.nets.iter().filter(|n| !n.pins.is_empty()).collect();
    let mut out = String::new();
    match s.format {
        NetlistFormat::Text => {
            for n in &nl.nets {
                let _ = writeln!(out, "{}", n.name);
                for p in &n.pins {
                    let _ = writeln!(out, "  {}-{}", p.designator, p.pin);
                }
            }
        }
        NetlistFormat::Protel2 => {
            for (d, fp, v) in &parts {
                let _ = write!(out, "[\n{d}\n{fp}\n{v}\n\n\n\n]\n");
            }
            for n in &nets {
                let _ = writeln!(out, "(\n{}", n.name);
                for p in &n.pins {
                    let _ = writeln!(out, "{}-{}", p.designator, p.pin);
                }
                out.push_str(")\n");
            }
        }
        NetlistFormat::Pads => {
            out.push_str("*PADS-PCB*\n*PART*\n");
            for (d, fp, _) in &parts {
                let _ = writeln!(out, "{} {}", name(d), if fp.is_empty() { "NONE" } else { fp });
            }
            out.push_str("\n*NET*\n");
            for n in &nets {
                let _ = write!(out, "*SIGNAL* {}", n.name.replace(' ', "_"));
                for (i, p) in n.pins.iter().enumerate() {
                    out.push_str(if i % 6 == 0 { "\n" } else { " " });
                    let _ = write!(out, "{}.{}", name(&p.designator), p.pin);
                }
                out.push('\n');
            }
            out.push_str("\n*END*\n");
        }
        NetlistFormat::Telesis => {
            out.push_str("$PACKAGES\n");
            for (d, fp, v) in &parts {
                let _ = writeln!(out, "'{}' ! '{}' ; {}", if fp.is_empty() { "NONE" } else { fp }, v.replace('\'', ""), name(d));
            }
            out.push_str("$NETS\n");
            for n in &nets {
                let _ = write!(out, "'{}' ; ", n.name);
                for (i, p) in n.pins.iter().enumerate() {
                    let _ = write!(out, "{}{}.{}", if i == 0 { "" } else { ", " }, name(&p.designator), p.pin);
                }
                out.push('\n');
            }
            out.push_str("$END\n");
        }
        NetlistFormat::KiCad => {
            let q = |t: &str| format!("\"{}\"", t.replace('\\', "\\\\").replace('"', "\\\""));
            let _ = writeln!(out, "(export (version D)\n  (design (source {}) (tool \"CopperCraft\"))\n  (components", q(&project.name));
            for (d, fp, v) in &parts {
                let _ = writeln!(out, "    (comp (ref {}) (value {}) (footprint {}))", q(d), q(v), q(fp));
            }
            out.push_str("  )\n  (nets\n");
            for (i, n) in nets.iter().enumerate() {
                let _ = write!(out, "    (net (code {}) (name {})", i + 1, q(&n.name));
                for p in &n.pins {
                    let _ = write!(out, "\n      (node (ref {}) (pin {}))", q(&p.designator), q(&p.pin));
                }
                out.push_str(")\n");
            }
            out.push_str("  )\n)\n");
        }
    }
    out
}

#[cfg(test)]
mod order_number_tests {
    use super::*;

    fn part(designator: &str, number: Option<(&str, &str)>) -> Line {
        let mut params = vec![Param { name: "Value".into(), value: "100n".into() }, Param { name: "MPN".into(), value: "X".into() }];
        params.extend(number.map(|(name, value)| Param { name: name.into(), value: value.into() }));
        Line { designator: designator.into(), params, footprint: "C_0603".into(), description: String::new(), fitted: true, in_bom: true, index: 0 }
    }

    fn designators(a: Option<(&str, &str)>, b: Option<(&str, &str)>) -> Vec<String> {
        let s = BomSettings { columns: vec!["Designator".into()], group_by: vec!["Comment".into()], group: true, ..Default::default() };
        bom_table_from_lines(vec![part("C1", a), part("C2", b)], &s, &mut vec![]).1.into_iter().map(|mut r| r.remove(0)).collect()
    }

    #[test]
    fn different_order_numbers_never_share_a_bom_line() {
        for name in ["LCSC", "LCSC Part #", "Supplier PN"] {
            assert_eq!(designators(Some((name, "C14663")), Some((name, "C1591"))), ["C1", "C2"], "{name}");
            assert_eq!(designators(Some((name, "C14663")), Some((name, "C14663"))), ["C1, C2"], "{name}");
            assert_eq!(designators(Some((name, "C14663")), None), ["C1", "C2"], "{name}");
        }
        assert_eq!(designators(Some(("LCSC", "C14663")), Some(("LCSC Part #", "C14663"))), ["C1, C2"]);
    }

    #[test]
    fn an_order_number_in_your_own_column_splits_lines_only_when_listed() {
        let bom = |columns: &[&str], a: Option<(&str, &str)>, b: Option<(&str, &str)>| {
            let s = BomSettings { columns: columns.iter().map(|c| c.to_string()).collect(), group_by: vec!["Comment".into()], group: true, ..Default::default() };
            bom_table_from_lines(vec![part("C1", a), part("C2", b)], &s, &mut vec![]).1
        };
        for name in ["Digikey PN", "DigikeyPN", "Mouser P/N", "Vendor Part Number", "RS Part #", "Farnell SKU", "Farnell order code", "Order Number", "StockCode"] {
            assert_eq!(bom(&["Designator", name], Some((name, "A")), Some((name, "B"))), [["C1", "A"], ["C2", "B"]], "{name}");
            assert_eq!(bom(&["Designator", name], Some((name, "A")), None), [["C1", "A"], ["C2", ""]], "{name}");
            assert_eq!(bom(&["Designator", name], Some((name, "A")), Some((name, "A"))), [["C1, C2", "A"]], "{name}");
            assert_eq!(bom(&["Designator"], Some((name, "A")), Some((name, "B"))), [["C1, C2"]], "{name}");
        }
        assert_eq!(bom(&["Designator", "Buy=Digikey PN"], Some(("Digikey PN", "A")), Some(("Digikey PN", "B"))).len(), 2);
    }

    #[test]
    fn a_column_of_your_own_lists_every_value_on_its_line() {
        let row = |a: Option<&str>, b: Option<&str>| {
            let s = BomSettings { columns: vec!["Designator".into(), "Note".into()], group_by: vec!["Comment".into()], group: true, ..Default::default() };
            let parts = vec![part("C1", a.map(|v| ("Note", v))), part("C2", b.map(|v| ("Note", v)))];
            bom_table_from_lines(parts, &s, &mut vec![]).1.remove(0).remove(1)
        };
        assert_eq!(row(Some("X7R"), Some("C0G")), "X7R; C0G");
        assert_eq!(row(None, Some("C0G")), "-; C0G");
        assert_eq!(row(Some("X7R"), Some("X7R")), "X7R");
        assert_eq!(row(None, None), "");
    }

    #[test]
    fn pick_and_place_keeps_each_parts_own_position_when_designators_repeat() {
        let at = |x| coppercraft_model::pcb::Component {
            id: coppercraft_model::Id(1), origin: None, designator: "R1".into(),
            placement: coppercraft_geom::BoardPlacement::from_xf(coppercraft_geom::Placement { at: coppercraft_geom::pt(x, 0), rotation: 0.0, mirror: false }),
            footprint: Default::default(), params: vec![], unique_id: String::new(), locked: false, part: String::new(),
        };
        let board = Board { components: vec![at(1_000_000).into(), at(2_000_000).into()], ..Default::default() };
        let s = PnpSettings { columns: vec!["X".into()], ..Default::default() };
        assert_eq!(pnp_table(&Project::default(), &board, None, &s, &mut vec![]).1, [["1.0000"], ["2.0000"]]);
    }

    /// A connector whose footprint origin is pin 1, turned 30 degrees: Altium's Center-X/Y is the
    /// middle of the box, square to the board, around the pad centres. Pad sizes play no part.
    #[test]
    fn a_parts_centre_is_the_middle_of_its_pads_as_altium_writes_it() {
        use coppercraft_geom::{BoardPlacement, Placement, pt};
        use coppercraft_model::{Id, pcb};
        let pad = |x, y, w| pcb::Item { id: Id(9), origin: None, net: None, kind: pcb::Kind::Pad(pcb::Pad { name: "1".into(), at: pt(x, y), angle: 0.0, layer: pcb::Layer::Copper(0), shape: pcb::PadShape::Rect, size: pt(w, 1_000_000), bottom: None, mid: None, expansion: Default::default(), hole: None, net: None }) };
        let part = |mirror, items| pcb::Component {
            id: Id(1), origin: None, designator: "J1".into(),
            placement: BoardPlacement::from_xf(Placement { at: pt(10_000_000, 20_000_000), rotation: 30.0, mirror }),
            footprint: pcb::Footprint { items, ..Default::default() }, params: vec![], unique_id: String::new(), locked: false, part: String::new(),
        };
        let pads = || vec![pad(0, 0, 1_000_000), pad(4_000_000, 0, 5_000_000), pad(4_000_000, 2_000_000, 1_000_000)];
        let xy = |c: pcb::Component| {
            let board = Board { components: vec![c.into()], ..Default::default() };
            let s = PnpSettings { columns: vec!["Mid X".into(), "Mid Y".into()], ..Default::default() };
            pnp_table(&Project::default(), &board, None, &s, &mut vec![]).1.remove(0)
        };
        // Turned: (0, 0), (3.4641, 2), (2.4641, 3.7321).
        assert_eq!(xy(part(false, pads())), ["11.7321", "21.8660"]);
        // On the bottom: (0, 0), (-3.4641, -2), (-4.4641, -0.2679).
        assert_eq!(xy(part(true, pads())), ["7.7679", "19.0000"]);
        assert_eq!(xy(part(false, vec![])), ["10.0000", "20.0000"], "no pads: the reference point");
    }
}
