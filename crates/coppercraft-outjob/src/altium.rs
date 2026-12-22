//! Reading Altium `.OutJob` files. They are INI text: `[OutputGroupN]` sections hold numbered
//! outputs (`OutputType1`, `OutputName1`, `OutputEnabled1`, `Configuration1_Item1`...).

use crate::{BomSettings, Container, Extra, GerberSettings, Kind, NetlistSettings, OutJob, Output, PnpSettings};
use serde_json::Value;
use std::collections::BTreeMap;

type Section = BTreeMap<String, String>;

fn parse_ini(text: &str) -> Vec<(String, Section)> {
    let mut out: Vec<(String, Section)> = vec![];
    for line in text.lines() {
        let line = line.trim().trim_start_matches('\u{feff}');
        if line.is_empty() || line.starts_with(';') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            out.push((name.trim().to_string(), Section::new()));
        } else if let (Some((_, s)), Some((k, v))) = (out.last_mut(), line.split_once('=')) {
            s.insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    out
}

/// A variant's name, unless it is missing or Altium's "[No Variations]".
fn named(v: Option<&String>) -> Option<String> {
    v.filter(|v| !v.is_empty() && !v.starts_with('[')).cloned()
}

fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_ascii_lowercase()
}

fn map_kind(type_name: &str) -> Option<Kind> {
    Some(match norm(type_name).as_str() {
        "gerber" | "gerberx2" | "gerberx2files" | "gerberfiles" => Kind::Gerber(GerberSettings::default()),
        "ncdrill" | "ncdrillfiles" | "drill" => Kind::NcDrill(GerberSettings::default()),
        "bompart" | "bomparttype" | "bom" | "bomgrouped" => Kind::Bom(BomSettings::default()),
        "pickplace" | "pickandplace" | "pickplacefiles" => Kind::PickAndPlace(PnpSettings::default()),
        "netlist" | "netlistoutput" | "ipcd356" => Kind::Netlist(NetlistSettings::default()),
        "odb" | "odbpp" | "odbfiles" => Kind::OdbPlusPlus,
        "ipc2581" => Kind::Ipc2581,
        "pdf" | "schematicprint" | "pdfschematic" | "schprint" => Kind::SchematicPdf(Some(Default::default())),
        "assemblydrawings" | "assemblydrawing" | "pcbprint" => Kind::AssemblyPdf,
        "exportstep" | "step" | "stepmodel" => Kind::Step,
        "designrulescheck" | "drc" => Kind::DrcReport,
        "electricalrulescheck" | "erc" => Kind::ErcReport,
        _ => return None,
    })
}

/// Convert an Altium OutJob. Outputs with no equivalent become disabled
/// [`Kind::Unsupported`] entries; the returned warnings say what was lost.
pub fn import_altium(text: &str) -> (OutJob, Vec<String>) {
    let ini = parse_ini(text);
    let mut warnings = vec![];
    let mut job = OutJob::new("Imported OutJob");
    for (name, s) in &ini {
        if name.eq_ignore_ascii_case("OutputJobFile") {
            if let Some(n) = s.get("Name").filter(|n| !n.is_empty()) {
                job.name = n.clone();
            }
            job.variant = named(s.get("VariantName").or(s.get("Variant")));
        }
    }
    let mut groups: Vec<(u32, &Section)> = ini
        .iter()
        .filter_map(|(n, s)| n.strip_prefix("OutputGroup").and_then(|i| i.parse::<u32>().ok()).map(|i| (i, s)))
        .collect();
    groups.sort_by_key(|g| g.0);
    // With none for the whole file, Altium's variant is on each output group.
    if job.variant.is_none() {
        let of: Vec<Option<String>> = groups.iter().filter(|g| g.1.contains_key("OutputType1")).map(|g| named(g.1.get("VariantName"))).collect();
        if of.windows(2).all(|w| w[0] == w[1]) {
            job.variant = of.into_iter().next().flatten();
        } else {
            warnings.push("output groups name different variants: each output keeps its own, the job has none".into());
        }
    }
    for (gi, s) in groups {
        let gname = s.get("Name").filter(|n| !n.is_empty()).cloned().unwrap_or(format!("Output Group {gi}"));
        let mut c = Container { name: gname.clone(), folder: format!("{}/{{project}}-{{date}}", gname.replace(['/', '\\'], "_")), zip: false, outputs: vec![], extra: Extra::new() };
        let mut n = 1;
        while let Some(ty) = s.get(&format!("OutputType{n}")) {
            let name = s.get(&format!("OutputName{n}")).filter(|v| !v.is_empty()).cloned().unwrap_or(ty.clone());
            let enabled = s.get(&format!("OutputEnabled{n}")).is_none_or(|v| v != "0");
            let mut o = match map_kind(ty) {
                Some(kind) => Output { enabled, name: name.clone(), variant: None, source: None, kind, extra: Extra::new() },
                None => {
                    warnings.push(format!("{gname} / {name}: output type `{ty}` is not supported, kept disabled"));
                    Output { enabled: false, name: name.clone(), variant: None, source: None, kind: Kind::Unsupported { type_name: ty.clone() }, extra: Extra::new() }
                }
            };
            // Altium can build each output for its own variant.
            let own = s.get(&format!("OutputVariantName{n}"));
            let base = own.is_some_and(|v| v.starts_with('['));
            let group = named(s.get("VariantName"));
            o.variant = named(own).or_else(|| group.clone().filter(|_| !base)).filter(|v| job.variant.as_ref() != Some(v));
            // Altium's VariantScope says which of the two wins; its values are not known here, so
            // the output's own is kept and a disagreement is reported.
            let effective = o.variant.clone().or_else(|| job.variant.clone());
            let show = |v: &Option<String>| v.as_ref().map_or("the base design".to_string(), |v| format!("variant `{v}`"));
            if base && effective.is_some() {
                warnings.push(format!("{gname} / {name}: set to the base design, which cannot be held over the job's variant: it builds {} here, check it", show(&effective)));
            } else if let Some(g) = group.filter(|g| base || named(own).is_some_and(|v| v != *g)) {
                warnings.push(format!("{gname} / {name}: the output and its group name different things (group: variant `{g}`): it builds {} here, check it", show(&effective)));
            }
            if let Some(p) = s.get(&format!("OutputDocumentPath{n}")).filter(|p| !p.is_empty()) {
                o.extra.insert("altium_document_path".into(), Value::String(p.clone()));
            }
            // Keep Altium's own settings next to ours: only the defaults are mapped so far.
            let mut cfg = vec![];
            let mut k = 1;
            while let Some(item) = s.get(&format!("Configuration{n}_Item{k}")) {
                cfg.push(Value::String(item.clone()));
                k += 1;
            }
            if !cfg.is_empty() {
                o.extra.insert("altium_config".into(), Value::Array(cfg));
                if !matches!(o.kind, Kind::Unsupported { .. }) {
                    warnings.push(format!("{gname} / {name}: Altium settings were kept but not mapped, defaults used"));
                }
            }
            if matches!(o.kind, Kind::OdbPlusPlus) {
                warnings.push(format!("{gname} / {name}: `{ty}` is not implemented yet"));
            }
            c.outputs.push(o);
            n += 1;
        }
        job.containers.push(c);
    }
    (job, warnings)
}
