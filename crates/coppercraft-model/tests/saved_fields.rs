//! Every field that goes into a sheet, board or project file, listed in `saved_fields.txt`.
//!
//! An older version skips a field it does not know and drops it on the next save, unless the
//! file's format number is above what it reads. So a new field needs a decision, and this test
//! fails until it is made. The list is read from the source: it starts at the lines of the three
//! files and follows the type of every field.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use syn::{Attribute, Fields, Item};

/// The lines a document is made of, in `src/file.rs`.
const ROOTS: [&str; 6] = ["ProjectHeader", "ProjectLine", "SheetHeader", "SheetLine", "BoardHeader", "BoardLine"];

/// The crates whose types are saved.
const CRATES: [&str; 3] = ["coppercraft-model", "coppercraft-geom", "coppercraft-rules"];

/// A type as the source declares it.
struct Type {
    module: Vec<String>,
    /// What is saved of it, as the end of a line after the type's name.
    saved: Vec<String>,
    /// The paths its saved fields name.
    uses: Vec<Vec<String>>,
}

#[derive(Default)]
struct Source {
    types: BTreeMap<String, Vec<Type>>,
    /// Types with a `Serialize` written out by hand.
    by_hand: BTreeSet<String>,
}

/// The words of the `#[serde(...)]` and `#[derive(...)]` attributes called `name`.
fn words(attrs: &[Attribute], name: &str) -> Vec<String> {
    attrs.iter().filter(|a| a.path().is_ident(name)).filter_map(|a| a.meta.require_list().ok()).flat_map(|l| {
        let text = l.tokens.to_string();
        text.split(',').map(|w| w.replace([' ', '"'], "")).collect::<Vec<_>>()
    }).collect()
}

/// The names in a type: `Vec<crate::sch::Item>` gives `Vec` and `crate::sch::Item`.
fn paths(t: &syn::Type, out: &mut Vec<Vec<String>>) {
    use syn::Type as T;
    match t {
        T::Path(p) => {
            out.push(p.path.segments.iter().map(|s| s.ident.to_string()).collect());
            for s in &p.path.segments {
                if let syn::PathArguments::AngleBracketed(a) = &s.arguments {
                    for g in &a.args {
                        if let syn::GenericArgument::Type(t) = g {
                            paths(t, out);
                        }
                    }
                }
            }
        }
        T::Reference(r) => paths(&r.elem, out),
        T::Array(a) => paths(&a.elem, out),
        T::Slice(s) => paths(&s.elem, out),
        T::Tuple(t) => t.elems.iter().for_each(|t| paths(t, out)),
        _ => {}
    }
}

/// Add the fields of a struct or enum variant called `of` to `t`.
fn fields(t: &mut Type, of: &str, fields: &Fields) {
    for f in fields {
        let serde = words(&f.attrs, "serde");
        if serde.iter().any(|w| w == "skip" || w == "skip_serializing") {
            continue;
        }
        if let Some(name) = &f.ident {
            let renamed = serde.iter().find(|w| w.starts_with("rename=")).map_or(String::new(), |w| format!(" {w}"));
            t.saved.push(format!("{of}.{name}{renamed}"));
        }
        paths(&f.ty, &mut t.uses);
    }
}

impl Source {
    fn items(&mut self, module: &[String], items: &[Item]) {
        for item in items {
            let mut t = Type { module: module.to_vec(), saved: vec![], uses: vec![] };
            let (name, attrs) = match item {
                Item::Struct(s) => {
                    fields(&mut t, "", &s.fields);
                    (&s.ident, &s.attrs)
                }
                Item::Enum(e) => {
                    for v in &e.variants {
                        let of = format!("::{}", v.ident);
                        t.saved.push(of.clone());
                        fields(&mut t, &of, &v.fields);
                    }
                    (&e.ident, &e.attrs)
                }
                Item::Type(a) => {
                    paths(&a.ty, &mut t.uses);
                    self.types.entry(a.ident.to_string()).or_default().push(t);
                    continue;
                }
                Item::Impl(i) => {
                    if i.trait_.as_ref().is_some_and(|(_, p, _)| p.segments.last().is_some_and(|s| s.ident == "Serialize")) {
                        let mut of = vec![];
                        paths(&i.self_ty, &mut of);
                        self.by_hand.extend(of.first().and_then(|p| p.last().cloned()));
                    }
                    continue;
                }
                Item::Mod(m) if !words(&m.attrs, "cfg").contains(&"test".to_string()) => {
                    if let Some((_, items)) = &m.content {
                        let inner: Vec<String> = module.iter().cloned().chain([m.ident.to_string()]).collect();
                        self.items(&inner, items);
                    }
                    continue;
                }
                _ => continue,
            };
            // How the names are spelled in the file.
            for w in words(attrs, "serde") {
                if ["rename", "tag=", "untagged", "transparent"].iter().any(|k| w.starts_with(k)) {
                    t.saved.push(format!(" {w}"));
                }
            }
            self.types.entry(name.to_string()).or_default().push(t);
        }
    }

    fn folder(&mut self, module: &[String], dir: &Path) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            if name == "tests" {
                continue;
            }
            let inner: Vec<String> = module.iter().cloned().chain((name != "lib").then(|| name.clone())).collect();
            if path.is_dir() {
                self.folder(&inner, &path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let file = syn::parse_file(&std::fs::read_to_string(&path).unwrap()).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
                self.items(&inner, &file.items);
            }
        }
    }

    /// The types `path` can mean where `module` writes it: those of a module it names, else the
    /// module's own, else all of the name.
    fn meant(&self, module: &[String], path: &[String]) -> Vec<(&str, usize)> {
        let Some((name, all)) = path.last().and_then(|n| self.types.get_key_value(n)) else { return vec![] };
        let by = |f: &dyn Fn(&Type) -> bool| -> Vec<(&str, usize)> { all.iter().enumerate().filter(|(_, t)| f(t)).map(|(i, _)| (name.as_str(), i)).collect() };
        let named = by(&|t| path[..path.len() - 1].iter().any(|m| t.module.contains(m)));
        let own = by(&|t| t.module == module);
        if !named.is_empty() { named } else if !own.is_empty() { own } else { by(&|_| true) }
    }

    fn saved(&self) -> BTreeSet<String> {
        let root = ["coppercraft-model".to_string(), "file".to_string()];
        let mut next: Vec<(&str, usize)> = ROOTS.iter().flat_map(|r| {
            let found = self.meant(&root, &[r.to_string()]);
            assert!(!found.is_empty(), "no type {r} in src/file.rs: update ROOTS in this test");
            found
        }).collect();
        let mut reached = BTreeSet::new();
        while let Some((name, i)) = next.pop() {
            // What a hand-written `Serialize` saves is not in the fields.
            if reached.insert((name, i)) && !self.by_hand.contains(name) {
                let t = &self.types[name][i];
                next.extend(t.uses.iter().flat_map(|p| self.meant(&t.module, p)));
            }
        }
        let mut out = BTreeSet::new();
        for &(name, i) in &reached {
            let t = &self.types[name][i];
            // Two types of one name are told apart by their module.
            let shared = reached.iter().filter(|r| r.0 == name).count() > 1;
            let full = if shared { format!("{}::{name}", t.module[1..].join("::")) } else { name.to_string() };
            if self.by_hand.contains(name) {
                out.insert(format!("{full} written by hand"));
            } else {
                out.extend(t.saved.iter().map(|s| format!("{full}{s}")));
            }
        }
        out
    }
}

const FIX: &str = "\
The saved fields changed. An older version drops a field it does not know the next time it saves,
so decide first, for each new line:
  - A file that uses it must not be opened by an older version: raise the format number in
    crates/coppercraft-model/src/file/format.rs (of_sheet, of_board or of_project). Add it to the
    newest number while no release writes that one, and to a new number after.
  - Losing it does no harm (it is worked out again, or only for show): leave the number.
Then make crates/coppercraft-model/tests/saved_fields.txt match, adding and removing these lines.";

#[test]
fn a_new_saved_field_needs_a_format_decision() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut source = Source::default();
    for name in CRATES {
        source.folder(&[name.to_string()], &crates.join(name).join("src"));
    }
    let now = source.saved();
    let listed: BTreeSet<String> = include_str!("saved_fields.txt").lines().map(str::to_string).collect();
    let new: Vec<&String> = now.difference(&listed).collect();
    let gone: Vec<&String> = listed.difference(&now).collect();
    let lines = |v: &[&String], mark: &str| v.iter().map(|l| format!("{mark}{l}\n")).collect::<String>();
    assert!(new.is_empty() && gone.is_empty(), "{FIX}\n\nAdd:\n{}\nRemove:\n{}", lines(&new, "+"), lines(&gone, "-"));
}
