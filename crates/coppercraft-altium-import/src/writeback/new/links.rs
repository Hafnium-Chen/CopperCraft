//! Which schematic part each board part is. Altium keeps it on the board as the unique ids of the
//! sheet symbols that lead to the part's sheet and the part's own: `\SYMBOL\SYMBOL\PART`.

use super::{BTreeMap, Report};
use coppercraft_connect::{channels, variants};
use coppercraft_model::pcb::{Board, Component};
use coppercraft_model::{Id, Project};

/// What the sheets written so far called their parts and sheet symbols, and what the next one needs
/// from the others.
#[derive(Default)]
pub(super) struct Links {
    /// Designator to unique id, which the units of one part share.
    pub parts: BTreeMap<String, String>,
    /// The unique id and library reference (empty for a sheet symbol) each item was written with.
    pub items: BTreeMap<Id, (String, String)>,
    /// The harness types the ports and sheet entries of the sheet being written carry, by item and
    /// entry.
    pub carried: BTreeMap<(usize, usize), String>,
}

impl Links {
    /// The id path and library reference of the part with key `key` (`12/40:3/17`).
    fn path(&self, key: &str) -> Option<(String, &str)> {
        let step = |s: &str| self.items.get(&Id(s.split(':').next()?.parse().ok()?));
        let steps = key.split('/').map(step).collect::<Option<Vec<_>>>()?;
        Some((steps.iter().map(|(id, _)| format!("\\{id}")).collect(), &steps.last()?.1))
    }
}

/// `board` with each part's unique id the path of its schematic part as the sheets were written,
/// and the library reference of each part by its id. A part that is on no sheet keeps the path it
/// was imported with.
pub(super) fn follow(project: &Project, links: &Links, board: &Board, file: &str, report: &mut Report) -> (Board, BTreeMap<Id, String>) {
    let (mut b, design) = (board.clone(), channels::parts(project));
    let index = variants::Index::new(&design);
    // An alternate part that a variant fits has the variant's name after its path.
    let alternate = |c: &Component| c.unique_id.split_once('@').filter(|(path, _)| path.starts_with('\\')).map(|(path, v)| (path.to_string(), format!("@{v}")));
    for c in &mut b.components {
        if let Some((path, _)) = alternate(c) {
            c.unique_id = path;
        }
        if index.name_of(&c.part).is_none() {
            c.part.clear();
        }
    }
    channels::key_board(&design, &mut b);
    let (mut refs, mut lost) = (BTreeMap::new(), vec![]);
    let mut uses: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (c, was) in b.components.iter_mut().zip(&board.components) {
        // A part under a compile mask is on a sheet too, and only its key says so.
        let key = if c.part.is_empty() { &was.part } else { &c.part };
        c.unique_id = match links.path(key) {
            Some((path, lib_ref)) => {
                refs.insert(was.id, lib_ref.to_string());
                let path = path + &alternate(was).map(|a| a.1).unwrap_or_default();
                uses.entry(path.clone()).or_default().push(was.designator.clone());
                path
            }
            None => {
                if !project.sheets.is_empty() && !(was.part.is_empty() && was.unique_id.is_empty()) {
                    lost.push(was.designator.clone());
                }
                if was.unique_id.starts_with('\\') { was.unique_id.clone() } else { String::new() }
            }
        };
    }
    if !lost.is_empty() {
        report.warnings.push(format!("{file}: {} no longer on any sheet, so Altium will find no schematic part for {}: run Update PCB (pcb.update_from_schematic) first, or pair them in Altium under Project > Component Links", are(&lost), if lost.len() == 1 { "it" } else { "them" }));
    }
    let same: Vec<String> = uses.into_values().filter(|d| d.len() > 1).flatten().collect();
    if !same.is_empty() {
        report.warnings.push(format!("{file}: {} written with the id of the same schematic part as another board part, because a Repeat sheet symbol or a repeated key gives them one: check them in Altium under Project > Component Links", are(&same)));
    }
    (b, refs)
}

/// `R1, R2 are`, with the first ten named.
fn are(names: &[String]) -> String {
    let more = if names.len() > 10 { format!(" and {} more", names.len() - 10) } else { String::new() };
    format!("{}{more} {}", names[..names.len().min(10)].join(", "), if names.len() == 1 { "is" } else { "are" })
}
