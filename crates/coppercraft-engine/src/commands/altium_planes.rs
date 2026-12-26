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
        return vec![format!("{}: plane {} was not checked for pads and vias that it joins here and not in Altium: run Altium's design rule check (Tools > Design Rule Check) on the new file before you order", new.file, new.names().join(" and "))];
    };
    cut.into_iter().map(|cut| {
        let (n, planes, net) = (cut.holes.len(), cut.planes.join(" and "), there.net_name(cut.net).unwrap_or("?"));
        let more = if n > NAMED { format!(" and {} more", n - NAMED) } else { String::new() };
        let places = cut.holes.iter().take(NAMED).map(String::as_str).collect::<Vec<_>>().join(", ");
        format!("{}: in Altium plane {planes} no longer joins {n} place(s) to net {net} that it joins here: {places}{more}. Altium joins a plane at the hole itself, and cuts it round the holes of other nets by the PlaneClearance rule and where a keepout keeps copper out. Set that rule to a smaller gap that your fab accepts (rules.set), or, where a keepout is beside the place, move one away from the other, then export again", new.file)
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn planes_that_could_not_be_checked_are_named() {
        let mut steps: Vec<Value> = serde_json::from_str(include_str!("../../../../examples/usb-4layer/design.json")).unwrap();
        steps.retain(|s| !matches!(s["command"].as_str(), Some("project.save" | "project.add_template" | "outjob.run")));
        let mut s = crate::session();
        s.run_script(&Value::Array(steps)).unwrap();
        let mut new = coppercraft_altium_import::writeback::render_new(&s.project).unwrap().1.planes.remove(0);
        assert_eq!(cut_off(&new), Vec::<String>::new());
        new.here.items.retain(|i| !matches!(i.kind, coppercraft_model::pcb::Kind::Via(_)));
        let said = cut_off(&new);
        assert!(said.len() == 1 && said[0].contains("plane GND and ") && said[0].contains("was not checked") && said[0].contains("Design Rule Check"), "{said:?}");
    }
}
