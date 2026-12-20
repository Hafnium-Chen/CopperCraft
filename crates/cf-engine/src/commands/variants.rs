//! Project variants (which parts are fitted in each build of the design) and reports that are
//! not tied to one board: component cross reference, project hierarchy and Measure Distance.

use super::P;
use crate::{Command, Error, Result, params};
use cf_model::{Project, Variant, sch};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub fn all() -> Vec<&'static Command> {
    vec![&LIST, &ADD, &RENAME, &REMOVE, &FIT, &EXCLUDE, &SET_ACTIVE, &CROSS_REFERENCE, &HIERARCHY, &MEASURE, &EXPORT_CSV]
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

/// "R10" sorts after "R9".
pub(crate) fn designator_key(d: &str) -> (String, u64, String) {
    let prefix: String = d.chars().take_while(|c| !c.is_ascii_digit()).collect();
    let digits: String = d[prefix.len()..].chars().take_while(char::is_ascii_digit).collect();
    (prefix.clone(), digits.parse().unwrap_or(0), d[prefix.len() + digits.len()..].to_string())
}

/// Every designator in the schematic or on a board, sorted.
fn designators(p: &Project) -> Vec<String> {
    let mut all: Vec<String> = p.sch_components().map(|(_, c)| c.designator.clone()).chain(p.boards.iter().flat_map(|b| b.components.iter().map(|c| c.designator.clone()))).collect();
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
            return Err(Error::Refused(format!("no component {} in the design (designators are case sensitive; annotate first if parts are still R?)", unknown.iter().map(|d| d.as_str()).collect::<Vec<_>>().join(", "))));
        }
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
            return Err(Error::Refused(format!("no component {} in the design (designators are case sensitive; annotate first if parts are still R?)", unknown.join(", "))));
        }
        if s.project.variants.is_empty() {
            return Err(Error::Refused("the project has no variants, so every part is already fitted in every build (add one with project.variant.add)".into()));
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

cmd!(CROSS_REFERENCE, "reports.component_cross_reference", "Component Cross Reference", "A table of every component in the schematic: designator, value, footprint, the sheet it is on, its library part, whether it is on a board yet and whether the active variant fits it, as `columns` and `rows` sorted by sheet then designator.", edits: false,
    example: json!({}),
    run: |s, _v| {
        let p = &s.project;
        let on_board = |d: &str| p.boards.iter().any(|b| b.components.iter().any(|c| c.designator == d));
        // One row per designator: a multi-part component lists every sheet its parts are on.
        type Key = (usize, (String, u64, String));
        let mut rows: BTreeMap<Key, Vec<String>> = BTreeMap::new();
        let mut seen: BTreeMap<String, (usize, (String, u64, String))> = BTreeMap::new();
        for (si, sheet) in p.sheets.iter().enumerate() {
            for item in &sheet.items {
                let sch::Kind::Component(c) = &item.kind else { continue };
                if let Some(key) = seen.get(&c.designator) {
                    let row = rows.get_mut(key).expect("seen rows exist");
                    if !row[3].split(", ").any(|n| n == sheet.name) {
                        row[3] = format!("{}, {}", row[3], sheet.name);
                    }
                    continue;
                }
                let value = cf_model::param(&c.params, "Value").or_else(|| cf_model::param(&c.params, "Comment")).unwrap_or_default().to_string();
                let key = (si, designator_key(&c.designator));
                seen.insert(c.designator.clone(), key.clone());
                let yes = |b: bool| if b { "yes" } else { "no" }.to_string();
                rows.insert(key, vec![c.designator.clone(), value, c.footprints.first().cloned().unwrap_or_default(), sheet.name.clone(), c.lib_ref.clone(), yes(on_board(&c.designator)), yes(p.fitted(&c.designator))]);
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
            sch::Kind::SheetSymbol(ss) => cf_connect::child_sheet(p, ss).map(|c| (c, ss.name.clone())),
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

#[cfg(test)]
mod tests {
    use crate::Session;
    use serde_json::json;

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
