//! Parts made from a supplier search result (JLCPCB / LCSC): the package name decides which of our
//! footprint generators draws the land pattern. Only packages we generate are mapped; the symbol
//! is a plain numbered one because a supplier listing does not give the pinout: [`needs_pin_names`]
//! says which parts must have the datasheet's pin table before they are any use.

use crate::{Part, generate as g, packages as pk};
use coppercraft_model::Param;

/// A generic part for this supplier package and category, or `None` when no generator fits.
/// `package` is the supplier's text (`0603`, `SOT-23-5`, `SOIC-8_3.9x4.9x1.27P`); `category`
/// its type (`Chip Resistor - Surface Mount`, `Voltage Regulators - ...`).
pub fn from_package(package: &str, category: &str) -> Option<Part> {
    let mut token = package.trim().split(['_', ' ', '(']).next()?.to_ascii_uppercase();
    // A maker's suffix after the pin count (Torex SOT-23-3L, SOT-23-5L) names the same land pattern.
    if token.starts_with("SOT-23-") && token.ends_with(|c: char| c.is_ascii_alphabetic()) {
        token.pop();
    }
    let cat = category.to_ascii_lowercase();
    let pins = |t: &str, prefix: &str| t.strip_prefix(prefix)?.parse::<usize>().ok();
    let pre = if cat.contains("transistor") || cat.contains("mosfet") { "Q" } else { "U" };
    let (prefix, mut part) = match token.as_str() {
        "0402" | "0603" | "0805" | "1206" => {
            let p = if cat.contains("resistor") {
                "R"
            } else if cat.contains("capacitor") {
                "C"
            } else if cat.contains("led") || cat.contains("light emitting") {
                "LED"
            } else {
                return None;
            };
            let mut part = g::chip(p, &token)?;
            part.params.retain(|x| x.name != "Value");
            (part.prefix.clone(), part)
        }
        "SOT-23" | "SOT-23-3" => (pre.to_string(), g::ic("", pre, "SOT-23, 3 pins", g::package_symbol(3), g::sot23(3))),
        t if t == "SOT-23-5" || t == "SOT-23-6" => (pre.to_string(), g::ic("", pre, &format!("SOT-23, {} pins", &t[7..]), g::package_symbol(pins(t, "SOT-23-")?), g::sot23(pins(t, "SOT-23-")?))),
        "SOT-223" | "SOT-223-3" => ("U".into(), g::ic("", "U", "SOT-223, 3 pins, tab on pin 2", g::package_symbol(3), pk::sot223())),
        t if matches!(pins(t, "SOIC-"), Some(8 | 14 | 16)) => {
            let n = pins(t, "SOIC-")?;
            ("U".into(), g::ic("", "U", &format!("SOIC-{n}, 1.27 mm pitch"), g::package_symbol(n), g::soic(n, 1.27)))
        }
        t if matches!(pins(t, "TSSOP-"), Some(14 | 20 | 28)) => {
            let n = pins(t, "TSSOP-")?;
            ("U".into(), g::ic("", "U", &format!("TSSOP-{n}, 0.65 mm pitch"), g::package_symbol(n), g::tssop(n)))
        }
        _ => return None,
    };
    part.prefix = prefix;
    Some(part)
}

/// Whether nobody has named this part's pins: every one has only its number. A chip's pins (a
/// resistor's, a capacitor's) need no name.
pub fn needs_pin_names(part: &Part) -> bool {
    part.symbol.pins.len() > 2 && part.symbol.pins.iter().all(|p| p.name.is_empty() || p.name == p.number)
}

/// Fill in the identity of a part made by [`from_package`] from a supplier listing. The part stays
/// unverified: nobody has compared its pins or land pattern with the datasheet.
pub fn name_part(mut part: Part, mpn: &str, manufacturer: &str, description: &str, lcsc: &str, datasheet: &str, today: &str) -> Part {
    part.id = mpn.into();
    part.mpn = mpn.into();
    part.manufacturer = manufacturer.into();
    if !description.is_empty() {
        part.description = format!("{description} ({})", part.description);
    }
    part.params.retain(|p| !p.name.eq_ignore_ascii_case("LCSC"));
    if !lcsc.is_empty() {
        part.params.push(Param { name: "LCSC".into(), value: lcsc.into() });
    }
    part.datasheet = datasheet.into();
    part.source = format!("JLCPCB parts library {lcsc}, {today}: generic symbol; check pins and land pattern against the datasheet");
    part
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packages_map_to_generators() {
        assert_eq!(from_package("0603", "Chip Resistor - Surface Mount").unwrap().prefix, "R");
        assert_eq!(from_package("0402", "Multilayer Ceramic Capacitors MLCC - SMD/SMT").unwrap().prefix, "C");
        assert_eq!(from_package("SOT-23-5", "Voltage Regulators").unwrap().footprint.name, "SOT-23-5");
        assert_eq!(from_package("SOT-23", "MOSFETs").unwrap().prefix, "Q");
        assert_eq!(from_package("SOT-223", "LDO").unwrap().symbol.pins.len(), 3);
        assert_eq!(from_package("SOIC-8_3.9x4.9x1.27P", "Op Amps").unwrap().symbol.pins.len(), 8);
        // Torex's SOT-23-3L and the like are the same land pattern.
        assert_eq!(from_package("SOT-23-3L", "LDO").unwrap().footprint.name, "SOT-23-3");
        assert_eq!(from_package("SOT-23-5L", "LDO").unwrap().footprint.name, "SOT-23-5");
        assert!(from_package("0603", "Crystals").is_none());
        assert!(from_package("QFN-48", "MCU").is_none());
    }
}
