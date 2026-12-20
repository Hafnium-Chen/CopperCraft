//! Rules that follow an impedance profile, in Altium's terms. CopperCraft names the profile
//! (`IMPEDANCEPROFILE=90R diff`); Altium marks the rule `IMPEDANCEPROFILEDRIVEN=TRUE`, points at a
//! profile of the layer stack by GUID (`IMPEDANCEPROFILEID`) and copies its target in ohms
//! (`IMPEDANCEPROFILEVALUE`). Writing adds Altium's keys next to ours; reading names the profile
//! for a rule that has only Altium's keys.

use cf_model::impedance::ImpedanceProfile;
use cf_model::rules::{Rule, RuleKind};

/// The GUID a profile goes by in Altium files we write: fixed by its name, so every export of
/// the same board gives the same id.
pub fn profile_guid(name: &str) -> String {
    let name = name.to_ascii_lowercase();
    let fnv = |basis: u64| name.bytes().fold(basis, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
    let (a, b) = (fnv(0xcbf2_9ce4_8422_2325), fnv(0x6c62_272e_07bb_0142));
    format!("{{{:08X}-{:04X}-{:04X}-{:04X}-{:012X}}}", a >> 32, (a >> 16) & 0xFFFF, a & 0xFFFF, b >> 48, b & 0xFFFF_FFFF_FFFF)
}

/// Give every rule that names one of `profiles` Altium's keys for it. Rules naming no profile,
/// or one the board does not have, are left as they are.
pub fn to_altium(rules: &mut [Rule], profiles: &[ImpedanceProfile]) {
    for r in rules {
        let Some(p) = r.get("IMPEDANCEPROFILE").and_then(|n| profiles.iter().find(|p| p.name.eq_ignore_ascii_case(n))) else { continue };
        r.set("IMPEDANCEPROFILEDRIVEN", "TRUE");
        r.set("IMPEDANCEPROFILEID", profile_guid(&p.name));
        r.set("IMPEDANCEPROFILEVALUE", format!("{:.6}", p.target));
    }
}

/// Name the profile of every impedance-driven rule that has only Altium's keys: the profile whose
/// GUID it gives, else the one profile of the right kind (differential for a diff pair rule) with
/// its target. Returns the rules that stay unresolved, by name.
pub fn from_altium(rules: &mut [Rule], profiles: &[ImpedanceProfile]) -> Vec<String> {
    let mut left = Vec::new();
    for r in rules {
        if r.get("IMPEDANCEPROFILE").is_some() || !r.get("IMPEDANCEPROFILEDRIVEN").is_some_and(|v| v.eq_ignore_ascii_case("TRUE")) {
            continue;
        }
        let id = r.get("IMPEDANCEPROFILEID").unwrap_or("");
        let value: Option<f64> = r.get("IMPEDANCEPROFILEVALUE").and_then(|v| v.trim().parse().ok());
        let diff = r.kind() == RuleKind::DiffPairsRouting;
        let by_value: Vec<&ImpedanceProfile> = profiles.iter().filter(|p| p.differential == diff && value.is_some_and(|v| (p.target - v).abs() < 0.01)).collect();
        let found = profiles.iter().find(|p| profile_guid(&p.name).eq_ignore_ascii_case(id)).or(match by_value[..] {
            [p] => Some(p),
            _ => None,
        });
        match found {
            Some(p) => r.set("IMPEDANCEPROFILE", p.name.clone()),
            None => left.push(r.name().to_string()),
        }
    }
    left
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(name: &str, differential: bool, target: f64) -> ImpedanceProfile {
        ImpedanceProfile { name: name.into(), differential, target, ..Default::default() }
    }

    #[test]
    fn impedance_rules_carry_altium_keys_both_ways() {
        let profiles = vec![profile("90R diff", true, 90.0), profile("50R", false, 50.0)];
        let mut rules = vec![Rule::new(RuleKind::DiffPairsRouting, "HS diff pair", 1), Rule::new(RuleKind::Width, "HS width", 1), Rule::new(RuleKind::Width, "Plain", 2)];
        rules[0].set("IMPEDANCEPROFILE", "90R diff");
        rules[1].set("IMPEDANCEPROFILE", "90r DIFF");
        to_altium(&mut rules, &profiles);
        assert_eq!(rules[0].get("IMPEDANCEPROFILEDRIVEN"), Some("TRUE"));
        assert_eq!(rules[0].get("IMPEDANCEPROFILEVALUE"), Some("90.000000"));
        assert_eq!(rules[0].get("IMPEDANCEPROFILEID"), rules[1].get("IMPEDANCEPROFILEID"));
        assert_eq!(rules[2].get("IMPEDANCEPROFILEDRIVEN"), None);

        // Read back with only Altium's keys: by GUID, then by target and kind.
        let mut back = rules.clone();
        for r in &mut back {
            r.remove("IMPEDANCEPROFILE");
        }
        assert!(from_altium(&mut back, &profiles).is_empty());
        assert_eq!(back[0].get("IMPEDANCEPROFILE"), Some("90R diff"));
        let mut native = Rule::new(RuleKind::Width, "Altium width", 1);
        native.set("IMPEDANCEPROFILEDRIVEN", "TRUE");
        native.set("IMPEDANCEPROFILEID", "{00000000-0000-0000-0000-000000000000}");
        native.set("IMPEDANCEPROFILEVALUE", "50.000000");
        let mut unknown = native.clone();
        unknown.set("NAME", "Odd");
        unknown.set("IMPEDANCEPROFILEVALUE", "75");
        let mut more = vec![native, unknown];
        assert_eq!(from_altium(&mut more, &profiles), vec!["Odd".to_string()]);
        assert_eq!(more[0].get("IMPEDANCEPROFILE"), Some("50R"));
    }
}
