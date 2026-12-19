//! PrjPcb: an INI file listing the documents, variants and project parameters.

use cf_model::{Param, Project, Variant};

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

    /// Project parameters and variants.
    pub fn apply(&self, p: &mut Project) {
        if let Some((_, kv)) = self.sections.iter().find(|(n, _)| n == "Parameters") {
            let n: usize = get(kv, "ParameterCount").and_then(|v| v.parse().ok()).unwrap_or(0);
            for i in 0..=n {
                if let (Some(name), Some(value)) = (get(kv, &format!("Name{i}")), get(kv, &format!("Value{i}"))) {
                    p.params.push(Param { name: name.into(), value: value.into() });
                }
            }
        }
        for kv in self.sections("ProjectVariant") {
            let mut v = Variant { name: get(kv, "Description").unwrap_or_default().to_string(), ..Default::default() };
            for (k, val) in kv {
                if k.strip_prefix("Variation").is_some_and(|r| r.bytes().all(|c| c.is_ascii_digit()) && !r.is_empty()) {
                    let fields: Vec<(&str, &str)> = val.split('|').filter_map(|f| f.split_once('=')).collect();
                    let f = |name: &str| fields.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| *v);
                    if f("Kind") == Some("1")
                        && let Some(d) = f("Designator")
                    {
                        v.not_fitted.push(d.to_string());
                    }
                }
            }
            p.variants.push(v);
        }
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
        assert_eq!(pr.variants[0].not_fitted, ["R5"]);
    }
}
