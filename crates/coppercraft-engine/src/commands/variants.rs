//! Project variants (which parts are fitted in each build of the design) and reports that are
//! not tied to one board: component cross reference, project hierarchy and Measure Distance.

use super::P;
use super::sch_audit::{ORDER_FIELDS, order_value};
use crate::{Command, Error, Result, Session, params};
use coppercraft_model::{Project, Variant, sch};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub fn all() -> Vec<&'static Command> {
    vec![&LIST, &ADD, &RENAME, &REMOVE, &FIT, &EXCLUDE, &SET_ACTIVE, &SET_PARAM, &ALTERNATE, &OUTJOB_VARIANT, &CROSS_REFERENCE, &HIERARCHY, &MEASURE, &EXPORT_CSV]
}

/// A variant by name (any case) or index.
fn find(p: &Project, v: &Value) -> Result<usize> {
    let names = || p.variants.iter().map(|v| v.name.as_str()).collect::<Vec<_>>().join(", ");
    let none = || if p.variants.is_empty() { "the project has no variants (add one with project.variant.add)".to_string() } else { format!("the variants are: {}", names()) };
    match v {
        Value::Number(n) => n.as_u64().map(|i| i as usize).filter(|i| *i < p.variants.len()).ok_or_else(|| Error::Refused(format!("there is no variant {n}; {}", none()))),
        Value::String(s) => p.variants.iter().position(|x| x.name.eq_ignore_ascii_case(s.trim())).ok_or_else(|| Error::Refused(format!("there is no variant `{s}`; {}", none()))),
        _ => Err(Error::Refused(format!("`variant` is a name or an index; {}", none()))),
    }
}

use coppercraft_model::designator_key;

/// Every designator in the schematic or on a board, sorted.
fn designators(p: &Project) -> Vec<String> {
    let mut all: Vec<String> = coppercraft_connect::channels::parts(p).project.sch_components().map(|(_, c)| c.designator.clone()).chain(p.boards.iter().flat_map(|b| b.components.iter().map(|c| c.designator.clone()))).collect();
    all.sort_by_key(|d| designator_key(d));
    all.dedup();
    all
}

fn variant_json(v: &Variant) -> Value {
    let overrides: Vec<Value> = v.overrides.iter().map(|(d, q)| json!({"designator": d, "name": q.name, "value": q.value})).collect();
    json!({"name": v.name, "active": v.active, "not_fitted": v.not_fitted, "overrides": overrides})
}

fn new_name(p: &Project, name: &str, except: Option<usize>) -> Result<String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::Refused("a variant needs a `name`, such as \"Lite\" or \"No USB\"".into()));
    }
    if p.variants.iter().enumerate().any(|(i, v)| Some(i) != except && v.name.eq_ignore_ascii_case(name)) {
        return Err(Error::Refused(format!("there is already a variant `{name}`; pick another name")));
    }
    Ok(name.to_string())
}

cmd!(LIST, "project.variant.list", "Variants", "List the project's variants: each one's name, whether it is the active one, and the designators it does not fit. A variant is one build of the design with some parts left off (DNP, do not populate), such as a cheaper version without a USB port. `components` lists every designator.", edits: false,
    example: json!({}),
    run: |s, _v| {
        let p = &s.project;
        Ok(json!({"variants": p.variants.iter().map(variant_json).collect::<Vec<_>>(), "active": p.active_variant().map(|v| v.name.clone()), "components": designators(p)}))
    });

cmd!(ADD, "project.variant.add", "Add Variant", "Add a variant called `name`. Everything is fitted until you mark parts with project.variant.fit, unless `from` names a variant to copy. `active: true` also makes it the active variant.", edits: true,
    example: json!({"name": "Lite"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { name: String, from: Option<Value>, #[serde(default)] active: bool }
        let a: A = params("project.variant.add", v)?;
        let name = new_name(&s.project, &a.name, None)?;
        let mut var = match &a.from {
            Some(f) => Variant { active: false, ..s.project.variants[find(&s.project, f)?].clone() },
            None => Variant::default(),
        };
        var.name = name.clone();
        if a.active {
            s.project.variants.iter_mut().for_each(|v| v.active = false);
            var.active = true;
        }
        s.project.variants.push(var);
        Ok(json!({"variant": s.project.variants.len() - 1, "name": name}))
    });

cmd!(RENAME, "project.variant.rename", "Rename Variant", "Rename variant `variant` (its name or index) to `name`. Output jobs that build it by name need the new name too.", edits: true,
    example: json!({"variant": "Lite", "name": "Basic"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { variant: Value, name: String }
        let a: A = params("project.variant.rename", v)?;
        let i = find(&s.project, &a.variant)?;
        let name = new_name(&s.project, &a.name, Some(i))?;
        s.project.variants[i].name = name.clone();
        Ok(json!({"variant": i, "name": name}))
    });

cmd!(REMOVE, "project.variant.remove", "Remove Variant", "Remove variant `variant` (its name or index). When it was the active one the editors go back to the base design, with every part fitted.", edits: true,
    example: json!({"variant": "Lite"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { variant: Value }
        let a: A = params("project.variant.remove", v)?;
        let i = find(&s.project, &a.variant)?;
        let gone = s.project.variants.remove(i);
        Ok(json!({"removed": gone.name, "variants": s.project.variants.len()}))
    });

cmd!(FIT, "project.variant.fit", "Fit or Not Fit", "Mark parts `designators` (a list, or one as \"R5\") as fitted (`fitted: true`) or not fitted (`fitted: false`, DNP) in `variant`, which defaults to the active one. Not-fitted parts stay in the design but leave the BOM and pick and place of that variant; the editors cross them out while it is active.", edits: true,
    example: json!({"variant": "Lite", "designators": ["R1"], "fitted": false}),
    run: |s, v| {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Ds { One(String), Many(Vec<String>) }
        #[derive(Deserialize)]
        struct A { variant: Option<Value>, designators: Ds, fitted: bool }
        let a: A = params("project.variant.fit", v)?;
        let i = match &a.variant {
            Some(x) => find(&s.project, x)?,
            None => s.project.variants.iter().position(|v| v.active).ok_or_else(|| Error::Refused("no variant is active: name one with `variant`, or choose one with project.variant.set_active".into()))?,
        };
        let ds = match a.designators {
            Ds::One(d) => vec![d],
            Ds::Many(d) => d,
        };
        if ds.is_empty() {
            return Err(Error::Refused("`designators` is empty: list the parts to change, such as [\"R1\", \"C3\"]".into()));
        }
        let known = designators(&s.project);
        let unknown: Vec<&String> = ds.iter().filter(|d| !known.contains(d)).collect();
        if !unknown.is_empty() {
            return Err(super::channels::no_component(&s.project, unknown[0], &format!("no component {} in the design (designators are case sensitive; annotate first if parts are still R?)", unknown.iter().map(|d| d.as_str()).collect::<Vec<_>>().join(", "))));
        }
        split_channels(&mut s.project, i);
        let var = &mut s.project.variants[i];
        for d in ds {
            var.not_fitted.retain(|x| *x != d);
            if !a.fitted {
                var.not_fitted.push(d);
            }
        }
        var.not_fitted.sort_by_key(|d| designator_key(d));
        Ok(json!({"variant": var.name, "not_fitted": var.not_fitted}))
    });

cmd!(EXCLUDE, "project.variant.exclude", "Make Excluded From Variants", "Take parts `designators` (a list, or one as \"R5\") out of every variant: they are fitted, with their own parameters, in every build. Use it for parts every version needs, such as the connector or the regulator.", edits: true,
    example: json!({"designators": ["R1"]}),
    run: |s, v| {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Ds { One(String), Many(Vec<String>) }
        #[derive(Deserialize)]
        struct A { designators: Ds }
        let a: A = params("project.variant.exclude", v)?;
        let ds = match a.designators {
            Ds::One(d) => vec![d],
            Ds::Many(d) => d,
        };
        if ds.is_empty() {
            return Err(Error::Refused("`designators` is empty: list the parts every variant fits, such as [\"J1\", \"U1\"]".into()));
        }
        let known = designators(&s.project);
        let unknown: Vec<&str> = ds.iter().filter(|d| !known.contains(d)).map(String::as_str).collect();
        if !unknown.is_empty() {
            return Err(super::channels::no_component(&s.project, unknown[0], &format!("no component {} in the design (designators are case sensitive; annotate first if parts are still R?)", unknown.join(", "))));
        }
        if s.project.variants.is_empty() {
            return Err(Error::Refused("the project has no variants, so every part is already fitted in every build (add one with project.variant.add)".into()));
        }
        // One channel of an entry from before its sheet was repeated (R1.2 of R1): split it first.
        let of = coppercraft_connect::channels::expand(&s.project).channels_of();
        if ds.iter().any(|d| of.values().any(|n| n.contains(d))) {
            (0..s.project.variants.len()).for_each(|i| split_channels(&mut s.project, i));
        }
        let mut changed = vec![];
        for var in &mut s.project.variants {
            let before = (var.not_fitted.len(), var.overrides.len());
            var.not_fitted.retain(|d| !ds.contains(d));
            var.overrides.retain(|(d, _)| !ds.contains(d));
            if before != (var.not_fitted.len(), var.overrides.len()) {
                changed.push(var.name.clone());
            }
        }
        Ok(json!({"designators": ds, "changed": changed}))
    });

cmd!(SET_ACTIVE, "project.variant.set_active", "Active Variant", "Choose the variant the editors show and that the BOM and pick and place build when none is named: `variant` is its name or index, or null (or \"\") for the base design with every part fitted. It is saved with the project.", edits: true,
    example: json!({"variant": null}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { #[serde(default)] variant: Value }
        let a: A = params("project.variant.set_active", v)?;
        let i = match &a.variant {
            Value::Null => None,
            Value::String(t) if t.trim().is_empty() => None,
            x => Some(find(&s.project, x)?),
        };
        for (j, var) in s.project.variants.iter_mut().enumerate() {
            var.active = Some(j) == i;
        }
        Ok(json!({"active": i.map(|i| s.project.variants[i].name.clone())}))
    });

/// The variant `v` names, or the active one when it names none.
fn variant_or_active(p: &Project, v: Option<&Value>) -> Result<usize> {
    match v {
        Some(x) => find(p, x),
        None => p.variants.iter().position(|v| v.active).ok_or_else(|| Error::Refused("no variant is active: name one with `variant`, or choose one with project.variant.set_active".into())),
    }
}

/// Before a channel's part (R1.2) gets an entry of its own, turn entries for the drawn part (R1,
/// from before its sheet was repeated) into one for each channel, so the others keep theirs.
fn split_channels(p: &mut Project, i: usize) {
    let of = coppercraft_connect::channels::expand(p).channels_of();
    let v = &mut p.variants[i];
    if v.not_fitted.iter().chain(v.overrides.iter().map(|(d, _)| d)).any(|d| of.contains_key(d)) {
        coppercraft_connect::channels::spread(v, &of, false);
    }
}

/// Refuse a designator the design does not have.
fn known(p: &Project, d: &str) -> Result<()> {
    if designators(p).iter().any(|x| x == d) {
        return Ok(());
    }
    Err(super::channels::no_component(p, d, &format!("no component {d} in the design (designators are case sensitive; annotate first if parts are still R?)")))
}

/// Set (or with an empty value remove) one parameter override; a part with overrides is fitted.
fn set_override(var: &mut Variant, d: &str, name: &str, value: &str) {
    var.overrides.retain(|(x, q)| !(x == d && q.name.eq_ignore_ascii_case(name)));
    if !value.is_empty() {
        var.overrides.push((d.to_string(), coppercraft_model::Param { name: name.to_string(), value: value.to_string() }));
        var.not_fitted.retain(|x| x != d);
    }
    var.overrides.sort_by_key(|(x, _)| designator_key(x));
}

/// Write each alternate part's present status (`Verified`) into its variant. One that is not in
/// the library is left as it is, and one with no status is unverified.
pub(super) fn refresh_trust(s: &mut Session) {
    let mut set = vec![];
    {
        let parts = coppercraft_connect::channels::parts(&s.project).project;
        for (i, v) in s.project.variants.iter().enumerate() {
            for (d, q) in v.overrides.iter().filter(|(_, q)| q.name.eq_ignore_ascii_case("LibReference")) {
                // An entry from before its sheet was repeated names the drawn part.
                let c = parts.sch_components().chain(s.project.sch_components()).map(|(_, c)| c).find(|c| c.designator == *d);
                let (Some(c), Some(alt)) = (c, s.library.get(&q.value)) else { continue };
                let label = super::choosefp::alternate_trust(s, c, alt).label();
                if v.value(d, "Verified").unwrap_or("no") != label {
                    set.push((i, d.clone(), label));
                }
            }
        }
    }
    for (i, d, label) in set {
        // Not a change to the part, so one that is not fitted stays so.
        let var = &mut s.project.variants[i];
        let left_off = var.not_fitted.clone();
        set_override(var, &d, "Verified", label);
        var.not_fitted = left_off;
    }
}

cmd!(SET_PARAM, "project.variant.set_param", "Variant Parameter", "Give part `designator` a different parameter value in `variant` (default the active one), as Altium's Variant Management does: `name` such as Comment, Value or MPN, and `value`. An empty `value` removes the override, so the part's own value comes back (for a part with an alternate, an order field such as MPN or LCSC and the Description are empty instead, and the Value is the alternate's Comment or library reference: the part's own are not the alternate's). The part is fitted in that variant; the BOM of the variant shows the new value, and a Comment changed without a Value is shown as the value (`=Name` follows that parameter).", edits: true,
    example: json!({"variant": "Lite", "designator": "R1", "name": "Value", "value": "4k7"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { variant: Option<Value>, designator: String, name: String, #[serde(default)] value: String }
        let a: A = params("project.variant.set_param", v)?;
        let i = variant_or_active(&s.project, a.variant.as_ref())?;
        known(&s.project, &a.designator)?;
        let name = a.name.trim();
        if name.is_empty() || name.eq_ignore_ascii_case("designator") {
            return Err(Error::Refused("`name` is the parameter to change, such as Comment, Value or MPN (a variant cannot change a designator)".into()));
        }
        split_channels(&mut s.project, i);
        let var = &mut s.project.variants[i];
        set_override(var, &a.designator, name, a.value.trim());
        Ok(variant_json(var))
    });

cmd!(ALTERNATE, "project.variant.alternate", "Alternate Part", "Fit library part `part` in place of `designator` in `variant` (default the active one): the variant's BOM takes that part's library reference, value (its library reference when it has none), description, order fields (MPN, Manufacturer, LCSC, Supplier and their part numbers) and Verified status, which is `no` when it was checked with another footprint than the board has. A description or order field the alternate lacks is empty in the variant, never the original's, and `warning` says when there is no number to order by. The footprint stays the same, so pick a part with the same footprint (a different value, tolerance or maker). `part: \"\"` goes back to the part itself, with all its own fields.", edits: true,
    example: json!({"variant": "Lite", "designator": "R1", "part": "RES-0603"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { variant: Option<Value>, designator: String, part: String }
        let a: A = params("project.variant.alternate", v)?;
        let i = variant_or_active(&s.project, a.variant.as_ref())?;
        known(&s.project, &a.designator)?;
        const NAMES: [&str; 5] = ["LibReference", "Value", "Comment", "Description", "Verified"];
        split_channels(&mut s.project, i);
        let part = a.part.trim();
        if part.is_empty() {
            let var = &mut s.project.variants[i];
            for n in NAMES.into_iter().chain(ORDER_FIELDS) {
                set_override(var, &a.designator, n, "");
            }
            return Ok(variant_json(var));
        }
        let lib = s.library.get(part).cloned().ok_or_else(|| Error::Refused(format!("no part `{part}` in the library (try library.search)")))?;
        let own = coppercraft_connect::channels::parts(&s.project).project.sch_components().map(|(_, c)| c).find(|c| c.designator == a.designator).cloned();
        // A part only on the board has no library part to compare footprints with.
        let trust = own.as_ref().map_or(coppercraft_parts::Trust::Unverified, |c| super::choosefp::alternate_trust(s, c, &lib));
        let own = own.map(|c| c.footprints.first().cloned().unwrap_or_default());
        let mut warnings = vec![];
        if let Some(fp) = own.filter(|fp| !fp.is_empty() && *fp != lib.footprint.name) {
            warnings.push(format!("{part} has footprint {} but {} has {fp}: the board keeps {fp}, so check the alternate fits", lib.footprint.name, a.designator));
        }
        // With no value the BOM shows a Comment typed for it, or its library reference.
        let value = lib.param("Value").unwrap_or_default().trim().to_string();
        let var = &mut s.project.variants[i];
        for (n, val) in NAMES.iter().zip([lib.id.clone(), value, String::new(), lib.description.clone(), trust.label().to_string()]) {
            set_override(var, &a.designator, n, &val);
        }
        for n in ORDER_FIELDS {
            set_override(var, &a.designator, n, order_value(&lib, n));
        }
        if var.unorderable(&a.designator).is_some() {
            warnings.push(format!("{part} has no order number, so {} has none in variant {}'s BOM: give it one with project.variant.set_param {{\"variant\": \"{}\", \"designator\": \"{}\", \"name\": \"MPN\", \"value\": ...}}", a.designator, var.name, var.name, a.designator));
        }
        let mut r = variant_json(var);
        if !warnings.is_empty() {
            r["warning"] = json!(warnings.join("; "));
        }
        Ok(r)
    });

cmd!(CROSS_REFERENCE, "reports.component_cross_reference", "Component Cross Reference", "A table of every component in the schematic: designator, value, footprint, the sheet it is on, its library part, whether it is on a board yet and whether the active variant fits it, as `columns` and `rows` sorted by sheet then designator.", edits: false,
    example: json!({}),
    run: |s, _v| {
        let p = &s.project;
        let on_board = |d: &str| p.boards.iter().any(|b| b.components.iter().any(|c| c.designator == d));
        // One row per designator: a multi-part component lists every sheet its parts are on.
        type Key = (usize, (String, u64, String));
        let mut rows: BTreeMap<Key, Vec<String>> = BTreeMap::new();
        let mut seen: BTreeMap<String, (usize, (String, u64, String))> = BTreeMap::new();
        let design = coppercraft_connect::channels::parts(p);
        for (si, sheet) in design.instances.iter().map(|i| i.sheet).zip(&design.project.sheets) {
            for item in &sheet.items {
                let sch::Kind::Component(c) = &item.kind else { continue };
                if let Some(key) = seen.get(&c.designator) {
                    let row = rows.get_mut(key).expect("seen rows exist");
                    if !row[3].split(", ").any(|n| n == sheet.name) {
                        row[3] = format!("{}, {}", row[3], sheet.name);
                    }
                    continue;
                }
                let value = coppercraft_model::param(&c.params, "Value").or_else(|| coppercraft_model::param(&c.params, "Comment")).unwrap_or_default().to_string();
                let key = (si, designator_key(&c.designator));
                seen.insert(c.designator.clone(), key.clone());
                let yes = |b: bool| if b { "yes" } else { "no" }.to_string();
                rows.insert(key, vec![c.designator.clone(), value, c.footprints.first().cloned().unwrap_or_default(), sheet.name.clone(), c.lib_ref.clone(), yes(on_board(&c.designator)), yes(design.project.fitted(&c.designator))]);
            }
        }
        let rows: Vec<Vec<String>> = rows.into_values().collect();
        Ok(json!({"columns": ["Designator", "Value", "Footprint", "Sheet", "Library Part", "On Board", "Fitted"], "rows": rows, "variant": p.active_variant().map(|v| v.name.clone())}))
    });

cmd!(HIERARCHY, "reports.report_project_hierarchy", "Report Project Hierarchy", "The sheet tree: top sheets (no sheet symbol stands for them) with the sheets their sheet symbols stand for under them, as `tree` (each node has `sheet`, `name`, `symbol` and `children`) and as indented `text`. A sheet nothing reaches is listed at the top level.", edits: false,
    example: json!({}),
    run: |s, _v| {
        let p = &s.project;
        // Children of each sheet, through its sheet symbols, in drawing order.
        let kids: Vec<Vec<(usize, String)>> = p.sheets.iter().map(|sh| sh.items.iter().filter_map(|i| match &i.kind {
            sch::Kind::SheetSymbol(ss) => coppercraft_connect::child_sheet(p, ss).map(|c| (c, ss.name.clone())),
            _ => None,
        }).collect()).collect();
        let is_child: Vec<bool> = (0..p.sheets.len()).map(|i| kids.iter().enumerate().any(|(j, k)| j != i && k.iter().any(|c| c.0 == i))).collect();
        fn node(p: &Project, kids: &[Vec<(usize, String)>], i: usize, symbol: &str, path: &mut Vec<usize>, text: &mut String) -> Value {
            let name = &p.sheets[i].name;
            text.push_str(&format!("{}{}{}\n", "  ".repeat(path.len()), name, if symbol.is_empty() || symbol == name { String::new() } else { format!(" (sheet symbol {symbol})") }));
            if path.contains(&i) {
                return json!({"sheet": i, "name": name, "symbol": symbol, "children": [], "loop": true});
            }
            path.push(i);
            let children: Vec<Value> = kids[i].iter().map(|(c, sym)| node(p, kids, *c, sym, path, text)).collect();
            path.pop();
            json!({"sheet": i, "name": name, "symbol": symbol, "children": children})
        }
        let mut text = String::new();
        let tree: Vec<Value> = (0..p.sheets.len()).filter(|i| !is_child[*i]).map(|i| node(p, &kids, i, "", &mut vec![], &mut text)).collect();
        Ok(json!({"tree": tree, "text": text, "sheets": p.sheets.len()}))
    });

cmd!(MEASURE, "reports.measure_distance", "Measure Distance", "The distance from point `a` to point `b` (on a board or a sheet): straight line, X and Y, each in mm and mil. It changes nothing.", edits: false,
    example: json!({"a": [0, 0], "b": ["3mm", "4mm"]}),
    run: |_s, v| {
        #[derive(Deserialize)]
        struct A { a: P, b: P }
        let a: A = params("reports.measure_distance", v)?;
        let (a, b) = (a.a.pt(), a.b.pt());
        let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
        let d = dx.hypot(dy);
        let mm = |n: f64| (n / 1e3).round() / 1e3;
        let mil = |n: f64| (n / 25.4).round() / 1e3;
        Ok(json!({"distance_mm": mm(d), "dx_mm": mm(dx), "dy_mm": mm(dy), "distance_mil": mil(d), "dx_mil": mil(dx), "dy_mil": mil(dy), "distance": d.round() as i64}))
    });


cmd!(EXPORT_CSV, "reports.export_csv", "Export Report to CSV", "Write a report table to a CSV file that a spreadsheet opens: `report` is \"bill_of_materials\" (the default), \"pick_place\" or \"component_cross_reference\". The other params go to that report, so the BOM follows the active variant unless `variant` names another (\"\" for the base design). A relative `path` is taken from the project's folder (or the working folder when unsaved). Returns the path and the row count.", edits: false,
    example: json!({"report": "bill_of_materials", "path": "bom.csv", "board": 0}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { #[serde(default)] report: Option<String>, path: std::path::PathBuf }
        let a: A = params("reports.export_csv", v.clone())?;
        let id = match a.report.as_deref().unwrap_or("bill_of_materials") {
            "bill_of_materials" | "bom" => "reports.bill_of_materials",
            "pick_place" | "pnp" => "reports.pick_place",
            "component_cross_reference" | "cross_reference" => "reports.component_cross_reference",
            r => return Err(Error::Refused(format!("there is no report `{r}`; use bill_of_materials, pick_place or component_cross_reference"))),
        };
        let mut sub = v;
        if let Some(o) = sub.as_object_mut() {
            o.remove("report");
            o.remove("path");
        }
        let t = s.run(id, sub)?;
        let field = |x: &Value| {
            let s = x.as_str().map(str::to_string).unwrap_or_else(|| if x.is_null() { String::new() } else { x.to_string() });
            if s.contains([',', '"', '\n', '\r']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s }
        };
        let line = |r: &Value| r.as_array().map(|r| r.iter().map(field).collect::<Vec<_>>().join(",")).unwrap_or_default() + "\n";
        let rows = t["rows"].as_array().cloned().unwrap_or_default();
        let csv: String = std::iter::once(&t["columns"]).chain(rows.iter()).map(line).collect();
        let path = match (&s.path, a.path.is_relative()) {
            (Some(p), true) => (if p.is_dir() { p.clone() } else { p.parent().map(|d| d.to_path_buf()).unwrap_or_default() }).join(&a.path),
            _ => a.path.clone(),
        };
        std::fs::write(&path, csv).map_err(|e| Error::Refused(format!("could not write {}: {e} (pick a folder you can write to)", path.display())))?;
        Ok(json!({"path": path, "rows": rows.len(), "variant": t["variant"]}))
    });

cmd!(OUTJOB_VARIANT, "outjob.set_variant", "Output Variant", "Choose the variant an Output Job builds, as the Variant choice in Altium's OutJob editor. With `output` (\"Container/Output\" or a unique output name) only that output builds it, for example a BOM per variant; without, the whole job does. An empty `variant` goes back to the job's variant (for an output) or the active one (for the job).", edits: false,
    example: json!({"job": "JLCPCB.ccoutjob", "output": "Assembly/BOM", "variant": "Lite"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { job: std::path::PathBuf, #[serde(default)] output: Option<String>, variant: String }
        let a: A = params("outjob.set_variant", v)?;
        let variant = match a.variant.trim() {
            "" => None,
            n => Some(s.project.variants[find(&s.project, &json!(n))?].name.clone()),
        };
        let path = match s.path.as_deref() { Some(p) if a.job.is_relative() => super::design::project_dir(p).join(&a.job), _ => a.job.clone() };
        let text = std::fs::read_to_string(&path).map_err(|e| Error::Refused(format!("could not read {}: {e} (add one with project.add_template)", path.display())))?;
        let mut job = coppercraft_outjob::OutJob::parse(&text).map_err(|e| Error::Refused(format!("{}: {e}", path.display())))?;
        let set = match a.output.as_deref().map(str::trim).filter(|o| !o.is_empty()) {
            None => {
                job.variant = variant.clone();
                "the whole job".to_string()
            }
            Some(want) => {
                let (cw, ow) = want.split_once('/').map_or((None, want), |(c, o)| (Some(c.trim()), o.trim()));
                let names = job.containers.iter().flat_map(|c| c.outputs.iter().map(move |o| format!("{}/{}", c.name, o.name))).collect::<Vec<_>>().join(", ");
                let mut hits = job.containers.iter_mut().filter(|c| cw.is_none_or(|w| c.name.eq_ignore_ascii_case(w)))
                    .flat_map(|c| { let cn = c.name.clone(); c.outputs.iter_mut().map(move |o| (cn.clone(), o)) })
                    .filter(|(_, o)| o.name.eq_ignore_ascii_case(ow)).collect::<Vec<_>>();
                match hits.len() {
                    1 => {
                        let (c, o) = hits.remove(0);
                        o.variant = variant.clone();
                        format!("{c}/{}", o.name)
                    }
                    0 => return Err(Error::Refused(format!("{} has no output {want}: use one of {names}", path.display()))),
                    _ => return Err(Error::Refused(format!("more than one container has {want}: name it as Container/Output, one of {names}"))),
                }
            }
        };
        std::fs::write(&path, job.to_text()).map_err(|e| Error::Refused(format!("could not write {}: {e}", path.display())))?;
        Ok(json!({"job": path, "output": set, "variant": variant}))
    });

#[cfg(test)]
mod tests {
    use crate::Session;
    use serde_json::json;

    #[test]
    fn one_output_of_a_job_builds_its_own_variant() {
        let dir = std::env::temp_dir().join(format!("coppercraft-outjob-variant-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = Session::default();
        s.run("pcb.board.add", json!({"name": "b"})).unwrap();
        s.run("project.variant.add", json!({"name": "Lite"})).unwrap();
        s.run("project.save", json!({"path": dir.join("t.ccprj")})).unwrap();
        s.run("project.add_template", json!({"kind": "outjob", "name": "JLCPCB"})).unwrap();
        let r = s.run("outjob.set_variant", json!({"job": "JLCPCB.ccoutjob", "output": "Assembly/BOM", "variant": "lite"})).unwrap();
        assert_eq!((r["output"].as_str(), r["variant"].as_str()), (Some("Assembly/BOM"), Some("Lite")));
        let job = coppercraft_outjob::OutJob::parse(&std::fs::read_to_string(dir.join("JLCPCB.ccoutjob")).unwrap()).unwrap();
        let set: Vec<_> = job.containers.iter().flat_map(|c| &c.outputs).filter(|o| o.variant.is_some()).map(|o| o.name.as_str()).collect();
        assert_eq!((set, job.variant.as_deref()), (vec!["BOM"], None));
        s.run("outjob.set_variant", json!({"job": "JLCPCB.ccoutjob", "variant": "Lite"})).unwrap();
        s.run("outjob.set_variant", json!({"job": "JLCPCB.ccoutjob", "output": "BOM", "variant": ""})).unwrap();
        let job = coppercraft_outjob::OutJob::parse(&std::fs::read_to_string(dir.join("JLCPCB.ccoutjob")).unwrap()).unwrap();
        assert!(job.variant.as_deref() == Some("Lite") && job.containers.iter().flat_map(|c| &c.outputs).all(|o| o.variant.is_none()));
        let err = s.run("outjob.set_variant", json!({"job": "JLCPCB.ccoutjob", "variant": "Full"})).unwrap_err().to_string();
        assert!(err.contains("Lite"), "{err}");
        let err = s.run("outjob.set_variant", json!({"job": "JLCPCB.ccoutjob", "output": "Nope", "variant": "Lite"})).unwrap_err().to_string();
        assert!(err.contains("Assembly/BOM"), "{err}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn variant_parameters_and_alternates_reach_the_bom_values() {
        let mut s = Session::default();
        s.run("sch.sheet.add", json!({"name": "Main"})).unwrap();
        s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["1000mil", "1000mil"], "designator": "R1", "value": "10k"})).unwrap();
        s.run("project.variant.add", json!({"name": "Lite", "active": true})).unwrap();
        s.run("project.variant.fit", json!({"designators": "R1", "fitted": false})).unwrap();
        let r = s.run("project.variant.set_param", json!({"designator": "R1", "name": "Value", "value": "4k7"})).unwrap();
        assert_eq!(r["overrides"][0]["value"], "4k7", "{r}");
        assert_eq!(r["not_fitted"].as_array().map(Vec::len), Some(0), "an override fits the part");
        s.run("project.variant.set_param", json!({"designator": "R1", "name": "Value", "value": ""})).unwrap();
        assert!(s.project.variants[0].overrides.is_empty(), "an empty value removes the override");
        let r = s.run("project.variant.alternate", json!({"designator": "R1", "part": "RES-0603"})).unwrap();
        assert!(r["overrides"].as_array().is_some_and(|o| o.iter().any(|x| x["name"] == "LibReference" && x["value"] == "RES-0603")), "{r}");
        s.run("project.variant.alternate", json!({"designator": "R1", "part": ""})).unwrap();
        assert!(s.project.variants[0].overrides.is_empty());
        let e = s.run("project.variant.set_param", json!({"designator": "R9", "name": "Value", "value": "1"})).unwrap_err().to_string();
        assert!(e.contains("no component R9"), "{e}");
        let e = s.run("project.variant.alternate", json!({"designator": "R1", "part": "NOPE"})).unwrap_err().to_string();
        assert!(e.contains("library.search"), "{e}");
    }

    #[test]
    fn designators_sort_by_number() {
        let mut d = vec!["R10", "C1", "R9", "R1A"];
        d.sort_by_key(|d| super::designator_key(d));
        assert_eq!(d, ["C1", "R1A", "R9", "R10"]);
    }

    #[test]
    fn measure_gives_mm_and_mil() {
        let mut s = Session::default();
        let r = s.run("reports.measure_distance", json!({"a": [0, 0], "b": ["3mm", "4mm"]})).unwrap();
        assert_eq!((r["distance_mm"].as_f64(), r["dx_mil"].as_f64()), (Some(5.0), Some(118.11)));
    }
}
