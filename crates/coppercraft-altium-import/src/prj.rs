//! PrjPcb: an INI file listing the documents, variants and project parameters.

use coppercraft_model::{Param, PartRef, Project, StoredVariant};
use std::collections::BTreeMap;

pub struct Prj {
    sections: Vec<(String, Vec<(String, String)>)>,
}

impl Prj {
    pub fn parse(text: &str) -> Prj {
        let mut sections: Vec<(String, Vec<(String, String)>)> = vec![];
        for line in text.lines().map(str::trim) {
            if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                sections.push((name.to_string(), vec![]));
            } else if let (Some((k, v)), Some(s)) = (line.split_once('='), sections.last_mut()) {
                s.1.push((k.trim().to_string(), v.trim().to_string()));
            }
        }
        Prj { sections }
    }

    fn sections<'a>(&'a self, prefix: &'a str) -> impl Iterator<Item = &'a [(String, String)]> + 'a {
        self.sections
            .iter()
            .filter(move |(n, _)| n.strip_prefix(prefix).is_some_and(|r| !r.is_empty() && r.bytes().all(|c| c.is_ascii_digit())))
            .map(|(_, kv)| kv.as_slice())
    }

    /// Document paths in project order, as written (Windows separators included).
    pub fn documents(&self) -> Vec<String> {
        self.sections("Document").filter_map(|kv| get(kv, "DocumentPath")).map(str::to_string).collect()
    }

    /// A warning when the project names a net identifier scope that is not read. Only 0, the
    /// default (Automatic), is understood: no other value's meaning is known for certain.
    pub fn scope_warning(&self, p: &Project) -> Option<String> {
        let mode = self.sections.iter().filter(|(n, _)| n.eq_ignore_ascii_case("Design")).find_map(|(_, kv)| get(kv, "HierarchyMode"))?;
        let opens = coppercraft_connect::net_scope(p).name();
        (mode != "0").then(|| format!("the project sets a Net Identifier Scope (HierarchyMode={mode}) that is not read yet, so it opens as {opens} and nets may join or split differently: check the scope in Altium's Project Options and set the same one with sch.set_net_scope"))
    }

    /// A warning naming the alternate parts the project file gives no order number for.
    pub fn alternate_warning(&self, p: &Project) -> Option<String> {
        let mut found: Vec<String> = vec![];
        for v in p.variants.iter().map(StoredVariant::as_written) {
            for (d, _) in v.overrides.iter().filter(|(_, q)| q.name == "LibReference") {
                if let Some(alt) = v.unorderable(d) {
                    found.push(format!("{d} in {} ({alt})", v.name));
                }
            }
        }
        let more = found.len().saturating_sub(10);
        found.truncate(10);
        let more = if more > 0 { format!(" and {more} more") } else { String::new() };
        (!found.is_empty()).then(|| format!("no order number was read for the alternate part of {}{more}: its MPN and supplier numbers are empty in that variant's BOM, and a value it does not list is shown as the alternate's Comment or library reference. Set them with project.variant.set_param, or choose the library part with project.variant.alternate", found.join(", ")))
    }

    /// The Altium unique id each variant's Variation lines give a designator, which finds the
    /// part whatever it is called now.
    pub fn unique_ids(&self) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        for (k, val) in self.sections("ProjectVariant").flatten() {
            if !k.starts_with("Variation") {
                continue;
            }
            let fields: Vec<(&str, &str)> = val.split('|').filter_map(|f| f.split_once('=')).collect();
            let f = |name: &str| fields.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| *v);
            if let (Some(d), Some(u)) = (f("Designator"), f("UniqueId").filter(|u| !u.is_empty())) {
                out.insert(d.to_string(), u.to_string());
            }
        }
        out
    }

    /// Project parameters, variants, and the levels of the electrical checks.
    pub fn apply(&self, p: &mut Project) {
        // One [ParameterN] section each, as we export them, or all of them in [Parameters].
        for kv in self.sections("Parameter") {
            if let (Some(name), Some(value)) = (get(kv, "Name"), get(kv, "Value")) {
                p.params.push(Param { name: name.into(), value: value.into() });
            }
        }
        if let Some((_, kv)) = self.sections.iter().find(|(n, _)| n == "Parameters") {
            let n: usize = get(kv, "ParameterCount").and_then(|v| v.parse().ok()).unwrap_or(0);
            for i in 0..=n {
                if let (Some(name), Some(value)) = (get(kv, &format!("Name{i}")), get(kv, &format!("Value{i}"))) {
                    p.params.push(Param { name: name.into(), value: value.into() });
                }
            }
        }
        for kv in self.sections("ProjectVariant") {
            let mut v = StoredVariant { name: get(kv, "Description").unwrap_or_default().to_string(), ..Default::default() };
            for (k, val) in kv {
                if k.strip_prefix("Variation").is_some_and(|r| r.bytes().all(|c| c.is_ascii_digit()) && !r.is_empty()) {
                    let fields: Vec<(&str, &str)> = val.split('|').filter_map(|f| f.split_once('=')).collect();
                    let f = |name: &str| fields.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| *v);
                    // Kind 1 is Not Fitted; Kind 2 fits an alternate part, named in AlternatePart.
                    match (f("Kind"), f("Designator")) {
                        (Some("1"), Some(d)) => v.not_fitted.push(PartRef::Legacy(d.to_string())),
                        (Some("2"), Some(d)) => {
                            if let Some(alt) = f("AlternatePart").map(str::trim).filter(|a| !a.is_empty()) {
                                v.overrides.push((PartRef::Legacy(d.to_string()), Param { name: "LibReference".into(), value: alt.to_string() }));
                            }
                        }
                        _ => {}
                    }
                }
            }
            // Parameter variations: ParamVariationN holds ParameterName and VariantValue, and
            // ParamDesignatorN (or a Designator field in the same line) names the part.
            for (k, val) in kv {
                let Some(n) = k.strip_prefix("ParamVariation").filter(|r| !r.is_empty() && r.bytes().all(|c| c.is_ascii_digit())) else { continue };
                let fields: Vec<(&str, &str)> = val.split('|').filter_map(|f| f.split_once('=')).collect();
                let f = |name: &str| fields.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| *v);
                let d = get(kv, &format!("ParamDesignator{n}")).or(f("Designator"));
                if let (Some(d), Some(name), Some(value)) = (d, f("ParameterName"), f("VariantValue")) {
                    v.overrides.push((PartRef::Legacy(d.to_string()), Param { name: name.into(), value: value.into() }));
                }
            }
            p.variants.push(v);
        }
        crate::erc_levels::read(p, |section, key| {
            let (_, kv) = self.sections.iter().find(|(n, _)| n.eq_ignore_ascii_case(section))?;
            get(kv, key)
        });
    }
}

fn get<'a>(kv: &'a [(String, String)], key: &str) -> Option<&'a str> {
    kv.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documents_and_variants() {
        let p = Prj::parse("[Design]\nX=1\n[Document1]\nDocumentPath=Sheets\\Top.SchDoc\n[Document2]\nDocumentPath=Board.PcbDoc\n[ProjectVariant1]\nDescription=Lite\nVariationCount=1\nVariation1=Designator=R5|UniqueId=\\ABC|Kind=1|AlternatePart=\n");
        assert_eq!(p.documents(), ["Sheets\\Top.SchDoc", "Board.PcbDoc"]);
        let mut pr = Project::new("x");
        p.apply(&mut pr);
        assert_eq!(pr.variants[0].name, "Lite");
        assert_eq!(pr.variants[0].as_written().not_fitted, ["R5"]);
        assert_eq!(p.unique_ids()["R5"], "\\ABC");
    }

    #[test]
    fn alternate_parts_and_parameter_variations_become_overrides() {
        let p = Prj::parse("[ProjectVariant1]\nDescription=Hi\nVariationCount=1\nVariation1=Designator=U2|UniqueId=\\X|Kind=2|AlternatePart=LM1117-3.3\nParamVariationCount=1\nParamVariation1=ParameterName=Comment|VariantValue=4k7\nParamDesignator1=R7\n");
        let mut pr = Project::new("x");
        p.apply(&mut pr);
        let written = pr.variants[0].as_written();
        let o: Vec<(&str, &str, &str)> = written.overrides.iter().map(|(d, q)| (d.as_str(), q.name.as_str(), q.value.as_str())).collect();
        assert_eq!(o, [("U2", "LibReference", "LM1117-3.3"), ("R7", "Comment", "4k7")]);
        assert!(pr.variants[0].not_fitted.is_empty());
        // U2's own number does not stand for the alternate's.
        let mut params = vec![Param { name: "MPN".into(), value: "OLD".into() }, Param { name: "Value".into(), value: "3.3V".into() }];
        pr.variants[0].as_written().apply("U2", &mut params);
        assert_eq!((coppercraft_model::param(&params, "MPN"), coppercraft_model::param(&params, "Value")), (Some(""), Some("LM1117-3.3")));
        let w = p.alternate_warning(&pr).unwrap();
        assert!(w.contains("U2 in Hi (LM1117-3.3)") && !w.contains("R7"), "{w}");
        // One the project file gives a number for keeps it.
        pr.variants[0].overrides.push((PartRef::Legacy("U2".into()), Param { name: "MPN".into(), value: "NEW".into() }));
        pr.variants[0].as_written().apply("U2", &mut params);
        assert_eq!((coppercraft_model::param(&params, "MPN"), p.alternate_warning(&pr)), (Some("NEW"), None));
    }

    #[test]
    fn an_alternate_part_shows_the_value_or_comment_the_project_file_gives() {
        let shown = |given: &[(&str, &str)]| {
            let more: String = given.iter().enumerate().map(|(i, (n, v))| format!("ParamVariation{0}=ParameterName={n}|VariantValue={v}\nParamDesignator{0}=U2\n", i + 1)).collect();
            let p = Prj::parse(&format!("[ProjectVariant1]\nDescription=Hi\nVariationCount=1\nVariation1=Designator=U2|UniqueId=\\X|Kind=2|AlternatePart=LM1117-3.3\n{more}"));
            let mut pr = Project::new("x");
            p.apply(&mut pr);
            let mut params = vec![Param { name: "Value".into(), value: "OLD".into() }, Param { name: "Comment".into(), value: "OLD".into() }];
            pr.variants[0].as_written().apply("U2", &mut params);
            ["Value", "Comment"].map(|n| coppercraft_model::param(&params, n).unwrap().to_string())
        };
        assert_eq!(shown(&[]), ["LM1117-3.3", "LM1117-3.3"]);
        assert_eq!(shown(&[("Value", "3.3V")]), ["3.3V", "3.3V"]);
        assert_eq!(shown(&[("Comment", "LDO 3.3V")]), ["LDO 3.3V", "LDO 3.3V"]);
        assert_eq!(shown(&[("Comment", "LDO 3.3V"), ("Value", "3.3V")]), ["3.3V", "LDO 3.3V"], "a Value wins");
        // An empty one gives nothing, and an indirect one never reaches the BOM as `=Name`.
        assert_eq!(shown(&[("Value", ""), ("Comment", "")]), ["LM1117-3.3", "LM1117-3.3"]);
        assert_eq!(shown(&[("Comment", "=Value")]), ["LM1117-3.3", "LM1117-3.3"]);
        assert_eq!(shown(&[("Comment", "=MPN"), ("MPN", "NEW-1")]), ["NEW-1", "NEW-1"]);
    }
}
