//! The native model every part of Coppercraft works on: importers fill it, editors change it
//! through commands, exporters write it out. It knows nothing about Altium or KiCad files; an
//! imported object carries an [`Origin`] so a writer can re-emit untouched records as they were.

use serde::{Deserialize, Serialize};

pub mod file;
pub mod frame;
pub mod panel;
pub mod pcb;
pub mod sch;

pub use cf_geom as geom;
pub use cf_rules as rules;

/// A stable id, unique within a project.
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Id(pub u64);

/// Where an imported object came from: a file of the source project, the stream in it and the
/// record's index there. Cleared when an edit makes the object new.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Origin {
    pub file: String,
    pub stream: String,
    pub index: u32,
}

/// A name and value, in the order the source had them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Param {
    pub name: String,
    pub value: String,
}

pub fn param<'a>(params: &'a [Param], name: &str) -> Option<&'a str> {
    params.iter().find(|p| p.name.eq_ignore_ascii_case(name)).map(|p| p.value.as_str())
}

/// A design variant: which designators are not fitted, and parameter overrides.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Variant {
    pub name: String,
    #[serde(default)]
    pub not_fitted: Vec<String>,
    #[serde(default)]
    pub overrides: Vec<(String, Param)>,
}

/// A part library the project uses, like a lockfile entry. A pinned library is one `.cclib`
/// file (`path`) in a git repository (`url`) at a commit (`rev`). With no `url` the file is
/// local, `path` relative to the project: the project's own library is listed this way.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibraryPin {
    pub name: String,
    pub url: String,
    pub rev: String,
    #[serde(default)]
    pub path: String,
}

/// A 3D model kept with the design (STEP bytes), shared by the footprints that use it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Model {
    pub id: Id,
    pub name: String,
    #[serde(skip)]
    pub step: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Project {
    pub name: String,
    #[serde(default)]
    pub params: Vec<Param>,
    #[serde(default)]
    pub sheets: Vec<sch::Sheet>,
    #[serde(default)]
    pub boards: Vec<pcb::Board>,
    #[serde(default)]
    pub variants: Vec<Variant>,
    #[serde(default)]
    pub libraries: Vec<LibraryPin>,
    /// Signal harness types (SPI, I2C...) schematic harness connectors can carry.
    #[serde(default)]
    pub harness_types: Vec<sch::HarnessType>,
    #[serde(default)]
    pub models: Vec<Model>,
    /// The company logo title blocks show (PNG bytes, empty for none), saved as `logo.png`.
    #[serde(skip)]
    pub logo: Vec<u8>,
    /// Sheet templates from the project folder's `templates/`, read on open, never saved.
    #[serde(skip)]
    pub templates: Vec<frame::Template>,
    /// Revision and date for title blocks, from version control and the last save.
    #[serde(skip)]
    pub stamp: frame::Stamp,
    /// The next unused [`Id`].
    #[serde(default)]
    pub next_id: u64,
}

impl Project {
    pub fn new(name: &str) -> Project {
        Project { name: name.into(), next_id: 1, ..Default::default() }
    }

    pub fn new_id(&mut self) -> Id {
        self.next_id = self.next_id.max(1);
        self.next_id += 1;
        Id(self.next_id - 1)
    }

    /// Every schematic component across all sheets, with its sheet.
    pub fn sch_components(&self) -> impl Iterator<Item = (&sch::Sheet, &sch::Component)> {
        self.sheets.iter().flat_map(|s| s.items.iter().filter_map(move |i| match &i.kind {
            sch::Kind::Component(c) => Some((s, c)),
            _ => None,
        }))
    }
}
