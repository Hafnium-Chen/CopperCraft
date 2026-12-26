//! What the internal planes of a new Altium file no longer join. Altium keeps a plane clear of the
//! holes by its own rules, from the edge of each hole, where a pour here has its own gaps: between
//! holes close together, or beside a keepout, a hole can be cut off there and not here.

use coppercraft_altium_import::writeback::NewPlanes;

/// How many places a warning names.
const NAMED: usize = 8;

/// What to say of the holes that are joined to their net here and are cut off from it by the planes
/// Altium makes of the new file: one warning for each net and the planes it has there.
pub(super) fn cut_off(new: &NewPlanes) -> Vec<String> {
    let there = new.there();
    let Some((there, cut)) = there.as_ref().and_then(|t| Some((t, coppercraft_drc::cut_off(&new.here, t)?))) else {
        return vec![format!("{}: whether its internal planes join the same pads and vias in Altium as here could not be checked: import the new file and run pcb.drc on it before you order", new.file)];
    };
    cut.into_iter().map(|cut| {
        let (n, planes, net) = (cut.holes.len(), cut.planes.join(" and "), there.net_name(cut.net).unwrap_or("?"));
        let more = if n > NAMED { format!(" and {} more", n - NAMED) } else { String::new() };
        let places = cut.holes.iter().take(NAMED).map(String::as_str).collect::<Vec<_>>().join(", ");
        format!("{}: in Altium plane {planes} no longer joins {n} place(s) to net {net} that it joins here: {places}{more}. Altium joins a plane at the hole itself, and cuts it round the holes of other nets by the PlaneClearance rule and where a keepout keeps copper out. Set that rule to a smaller gap that your fab accepts (rules.set), or move a keepout that is beside the place away from it, then export again", new.file)
    }).collect()
}
