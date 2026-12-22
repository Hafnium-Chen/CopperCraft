//! The release notes behind Home's "What's new" and Help > Release Notes: release-notes.toml is
//! compiled in and read once. A release is matched by version; a development build (dated
//! version) shows the newest entry and says so.

use std::sync::OnceLock;

const TEXT: &str = include_str!("../../release-notes.toml");

pub struct Item {
    pub title: String,
    pub about: String,
}

pub struct Release {
    pub version: String,
    pub date: String,
    pub title: String,
    pub items: Vec<Item>,
}

fn parse(text: &str) -> Result<Vec<Release>, String> {
    let doc: toml::Table = text.parse().map_err(|e| format!("release-notes.toml: {e}"))?;
    let text_of = |t: &toml::Table, key: &str| t.get(key).and_then(|v| v.as_str()).map(str::to_string).ok_or_else(|| format!("release-notes.toml: missing `{key}`"));
    let releases = doc.get("release").and_then(|v| v.as_array()).ok_or("release-notes.toml: no [[release]] entries")?;
    releases
        .iter()
        .map(|r| {
            let r = r.as_table().ok_or("release-notes.toml: a release is a table")?;
            let items = r.get("item").and_then(|v| v.as_array()).ok_or("release-notes.toml: a release needs [[release.item]] entries")?;
            let items = items
                .iter()
                .map(|i| {
                    let i = i.as_table().ok_or("release-notes.toml: an item is a table")?;
                    Ok(Item { title: text_of(i, "title")?, about: text_of(i, "about")? })
                })
                .collect::<Result<_, String>>()?;
            Ok(Release { version: text_of(r, "version")?, date: text_of(r, "date")?, title: text_of(r, "title")?, items })
        })
        .collect()
}

/// Every release, newest first.
pub fn all() -> &'static [Release] {
    static ALL: OnceLock<Vec<Release>> = OnceLock::new();
    ALL.get_or_init(|| parse(TEXT).unwrap_or_default())
}

/// The release for `version`, or the newest one (and false) when there is none, as in a dev build.
pub fn for_version(version: &str) -> Option<(&'static Release, bool)> {
    let all = all();
    match all.iter().find(|r| r.version == version) {
        Some(r) => Some((r, true)),
        None => all.first().map(|r| (r, false)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notes_parse_and_have_an_entry() {
        let releases = parse(TEXT).unwrap();
        assert!(!releases.is_empty());
        for r in &releases {
            assert!(!r.items.is_empty(), "{} has no items", r.version);
            assert!(r.items.iter().all(|i| !i.title.is_empty() && !i.about.is_empty() && !i.about.contains('\u{2014}')));
        }
        assert!(!all().is_empty());
    }

    #[test]
    fn a_dev_build_falls_back_to_the_newest_entry() {
        let (newest, exact) = for_version("2026.12.22").unwrap();
        assert!(!exact && std::ptr::eq(newest, &all()[0]));
        let (r, exact) = for_version(&all()[0].version).unwrap();
        assert!(exact && std::ptr::eq(r, &all()[0]));
    }
}
