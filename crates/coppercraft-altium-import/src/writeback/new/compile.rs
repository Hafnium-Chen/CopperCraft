//! What Altium compiles of a project otherwise than CopperCraft does, for the warnings of an export.

use coppercraft_connect::{channels, top};
use coppercraft_model::Project;
use coppercraft_model::sch::Kind;

/// A warning for the sheets Altium leaves out, and one for the repeated sheets it has once.
pub(in crate::writeback) fn warnings(project: &Project, file: &str) -> Vec<String> {
    let names = |sheets: &[usize]| sheets.iter().map(|&i| project.sheets[i].name.as_str()).collect::<Vec<_>>().join(", ");
    if top::follows_symbols(project) {
        let tops = top::candidates(project);
        if tops.len() < 2 || top::top_sheet(project).is_some() {
            return vec![];
        }
        return vec![format!("{file}: this design follows its sheet symbols (one has a sheet entry, or the net scope says so), so Altium compiles one top sheet and what is under it, but {} have no sheet symbol above them: all but one drop out there, and their parts are then only on the board. Place a sheet symbol for the others on the top sheet (sch.place.sheet_symbol), or set the scope to Flat or Global to have every sheet in the design (sch.set_net_scope), and export again", names(&tops))];
    }
    let design = channels::expand(project);
    let has_part = |i: usize| project.sheets[i].items.iter().any(|x| matches!(x.kind, Kind::Component(_)));
    let repeated: Vec<usize> = (0..project.sheets.len()).filter(|&i| has_part(i) && design.instances.iter().filter(|x| x.sheet == i).count() > 1).collect();
    if repeated.is_empty() {
        return vec![];
    }
    vec![format!("{file}: {} is used several times here, but Altium repeats a sheet only in a design that follows its sheet symbols, and this one does not: it compiles the sheet once, and finds no schematic part for the board parts of its channels. Set the scope to Hierarchical (sch.set_net_scope), or place a port on the sheet and bring it to its symbol (sch.design.synchronize_sheet_entries_and_ports), check the nets with sch.erc, and export again", names(&repeated))]
}
