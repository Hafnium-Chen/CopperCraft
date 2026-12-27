//! The release notes behind What's New (whats_new.rs) and Home's list of every release: release-notes.toml is
//! compiled in and read once. A release is matched by version; a development build (dated
//! version) shows the newest entry and says so.

use std::sync::OnceLock;

pub(super) const TEXT: &str = include_str!("../../release-notes.toml");

/// What an item can be about, in the order they are listed. The last three are for checks.
const TOPICS: [&str; 8] = ["Altium in and out", "Board and fabrication", "Schematic", "Parts", "The app", IMPORTED, "Files you make for Altium", "While you design"];
pub const IMPORTED: &str = "Boards you have or import";

pub struct Item {
    pub title: String,
    pub about: String,
    pub topic: String,
    /// Something to check or do, not a feature.
    pub check: bool,
    /// The short line of a feature that has a step of its own in What's New.
    pub headline: Option<String>,
    /// The name of its picture, and what that shows.
    pub picture: Option<(String, String)>,
}

pub struct Release {
    pub version: String,
    pub date: String,
    pub title: String,
    pub items: Vec<Item>,
}

impl Release {
    pub fn features(&self) -> impl Iterator<Item = &Item> {
        self.items.iter().filter(|i| !i.check)
    }

    /// The features with a step of their own; none when the release has no pictures, and is one plain page.
    pub fn headlines(&self) -> Vec<&Item> {
        let all: Vec<_> = self.items.iter().filter(|i| i.headline.is_some()).collect();
        if all.iter().any(|i| i.picture.is_some()) { all } else { vec![] }
    }

    /// The features or the `checks`, by topic.
    pub fn groups(&self, checks: bool) -> Vec<(&'static str, Vec<&Item>)> {
        by_topic(&self.items.iter().filter(|i| i.check == checks))
    }
}

fn by_topic<'a>(items: &(impl Iterator<Item = &'a Item> + Clone)) -> Vec<(&'static str, Vec<&'a Item>)> {
    TOPICS.into_iter().map(|t| (t, items.clone().filter(|i| i.topic == t).collect::<Vec<_>>())).filter(|g| !g.1.is_empty()).collect()
}

/// A release as someone sees it who comes from an older one: also what to check of those between.
#[derive(Clone)]
pub struct News {
    pub release: &'static Release,
    /// The release that runs, newer than `release` when it has no steps itself.
    pub running: &'static str,
    /// What to check of every release since the one before the update, the newest first.
    pub checks: Vec<&'static Item>,
}

impl News {
    /// `release` in `version`, updated from `from`: None on a new install, which has only its own things to check.
    pub fn new(all: &'static [Release], release: &'static Release, from: Option<&str>, version: &str) -> News {
        let own = find(all, version).map_or(release, |(r, _)| r);
        let span = match from.map(|from| since(all, from, version)) {
            Some(span) if !span.is_empty() => span,
            _ => std::slice::from_ref(own),
        };
        News { release, running: &own.version, checks: span.iter().flat_map(|r| &r.items).filter(|i| i.check).collect() }
    }

    /// How many steps it has: one per headline, and one for what there is to check.
    pub fn steps(&self) -> usize {
        match self.release.headlines().len() {
            0 => 1,
            n => n + usize::from(!self.checks.is_empty()),
        }
    }

    pub fn groups(&self) -> Vec<(&'static str, Vec<&'static Item>)> {
        by_topic(&self.checks.iter().copied())
    }
}

pub(super) fn parse(text: &str) -> Result<Vec<Release>, String> {
    let doc: toml::Table = text.parse().map_err(|e| format!("release-notes.toml: {e}"))?;
    let text_of = |t: &toml::Table, key: &str| t.get(key).and_then(|v| v.as_str()).map(str::to_string).ok_or_else(|| format!("release-notes.toml: missing `{key}`"));
    let maybe = |t: &toml::Table, key: &str| t.contains_key(key).then(|| text_of(t, key)).transpose();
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
                    let title = text_of(i, "title")?;
                    let check = match maybe(i, "kind")?.as_deref() {
                        None | Some("feature") => false,
                        Some("check") => true,
                        Some(kind) => return Err(format!("release-notes.toml: \"{title}\" is a feature or a check, not a `{kind}`")),
                    };
                    let picture = maybe(i, "picture")?.map(|p| Ok::<_, String>((p, text_of(i, "picture_text")?))).transpose()?;
                    Ok(Item { title, about: text_of(i, "about")?, topic: text_of(i, "topic")?, check, headline: maybe(i, "headline")?, picture })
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

/// The releases after `last` up to `version`, newest first: all of them when `last` is none of ours.
fn since<'a>(all: &'a [Release], last: &str, version: &str) -> &'a [Release] {
    let at = |v: &str| all.iter().position(|r| r.version == v);
    all.get(at(version).unwrap_or(0)..at(last).unwrap_or(all.len())).unwrap_or_default()
}

/// The notes to show by themselves in `version` when `last` ran before it: those of the newest
/// release since then that has steps. `last` is a release, or a build that is none.
pub fn to_show<'a>(all: &'a [Release], last: &str, version: &str) -> Option<&'a Release> {
    since(all, last, version).iter().find(|r| !r.headlines().is_empty())
}

/// Whether going from `last` to `version` brings a release that was not there before.
pub fn updated(all: &[Release], last: &str, version: &str) -> bool {
    !since(all, last, version).is_empty()
}

/// The release for `version`, or the newest one (and false) when there is none, as in a dev build.
pub fn for_version(version: &str) -> Option<(&'static Release, bool)> {
    find(all(), version)
}

fn find<'a>(all: &'a [Release], version: &str) -> Option<(&'a Release, bool)> {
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

    /// Everything has a topic of the list and is shown once; a headline is a feature with a line of
    /// its own, and only a headline has a picture.
    #[test]
    fn every_entry_has_a_topic_and_no_check_is_a_headline() {
        for r in all() {
            for i in &r.items {
                assert!(TOPICS.contains(&i.topic.as_str()), "{}: no topic called {}", i.title, i.topic);
                assert!(!(i.check && i.headline.is_some()), "{}: a check is not a headline", i.title);
                assert!(i.headline.is_some() || i.picture.is_none(), "{}: only a headline has a picture", i.title);
                assert_eq!(i.check, TOPICS[5..].contains(&i.topic.as_str()), "{}: the last three topics are for checks", i.title);
            }
            let shown: usize = [true, false].iter().flat_map(|c| r.groups(*c)).map(|g| g.1.len()).sum();
            assert_eq!(shown, r.items.len(), "{}", r.version);
            assert!(r.headlines().len() <= 5, "{} has too many steps", r.version);
        }
        let wrong = TEXT.replacen("kind = \"check\"", "kind = \"warning\"", 1);
        assert!(parse(&wrong).err().unwrap().contains("a feature or a check"));
    }

    /// Notes with pictures show once after an update, also when a release in between was skipped.
    #[test]
    fn the_notes_to_show_are_those_since_the_version_before() {
        let release = |version: &str, big: bool| format!("[[release]]\nversion = \"{version}\"\ndate = \"\"\ntitle = \"\"\n[[release.item]]\ntitle = \"T\"\nabout = \"A\"\ntopic = \"Schematic\"\n{}", if big { "headline = \"H\"\npicture = \"p\"\npicture_text = \"P\"\n" } else { "" });
        let all = parse(&[release("4", false), release("3", true), release("2", true), release("1", true)].concat()).unwrap();
        let show = |last, version| to_show(&all, last, version).map(|r| r.version.as_str());
        assert_eq!((show("1", "2"), show("1", "3"), show("2026.12.1", "3")), (Some("2"), Some("3"), Some("3")));
        assert_eq!((show("2", "2"), show("3", "2"), show("3", "4")), (None, None, None), "the same, an older one, a small one");
        assert_eq!((show("2", "4"), show("2", "2026.12.9.1")), (Some("3"), Some("3")), "skipped, and a beta");
    }

    #[test]
    fn a_dev_build_falls_back_to_the_newest_entry() {
        let (newest, exact) = for_version("2026.12.22").unwrap();
        assert!(!exact && std::ptr::eq(newest, &all()[0]));
        let (r, exact) = for_version(&all()[0].version).unwrap();
        assert!(exact && std::ptr::eq(r, &all()[0]));
    }
}
