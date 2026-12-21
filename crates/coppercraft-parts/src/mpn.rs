//! Orderable part numbers for the starter parts. Chip resistors, capacitors, LEDs and the
//! regulators depend on the value, so the number is picked when the part is placed. Only common,
//! stocked numbers are listed; anything else returns `None` and the BOM flags the missing MPN.

/// The manufacturer and part number for a starter part with this value, if one is known.
pub fn mpn_for(part_id: &str, value: &str) -> Option<(&'static str, String)> {
    let v = value.trim();
    if let Some(size) = part_id.strip_prefix("RES-") {
        return Some(("Yageo", resistor(size, v)?));
    }
    if let Some(size) = part_id.strip_prefix("CAP-") {
        return Some(("Murata", capacitor(size, v)?.into()));
    }
    if let Some(size) = part_id.strip_prefix("LED-") {
        return Some(("Lite-On", led(size, v)?));
    }
    let volts = |v: &str| v.trim_end_matches(['V', 'v']).parse::<f64>().ok();
    Some(match part_id {
        "LDO-SOT23-5" => {
            let code = match volts(v)? {
                x if (x - 1.2).abs() < 0.01 => "1.2",
                x if (x - 1.8).abs() < 0.01 => "1.8",
                x if (x - 2.5).abs() < 0.01 => "2.5",
                x if (x - 3.3).abs() < 0.01 => "3.3",
                _ => return None,
            };
            ("Diodes Inc", format!("AP2112K-{code}TRG1"))
        }
        "LDO-SOT23-3" => {
            let code = match volts(v)? {
                x if (x - 1.8).abs() < 0.01 => "18",
                x if (x - 2.5).abs() < 0.01 => "25",
                x if (x - 3.3).abs() < 0.01 => "33",
                x if (x - 5.0).abs() < 0.01 => "50",
                _ => return None,
            };
            ("Microchip", format!("MCP1700T-{code}02E/TT"))
        }
        "SOT23-NPN" => ("onsemi", "MMBT3904LT1G".into()),
        "SOT23-NMOS" => ("onsemi", "2N7002LT1G".into()),
        "SW-TACT-6MM" => ("Omron", "B3F-1000".into()),
        "USB-C-16P" => ("HRO", "TYPE-C-31-M-12".into()),
        // Abracon ABM8, 3.2 x 2.5 mm, 18 pF load, 20 ppm.
        "XTAL-3225" if (parse_value(v.trim_end_matches(['z', 'Z']), 'h')? - 24e6).abs() < 1.0 => ("Abracon", "ABM8-24.000MHZ-B2-T".into()),
        id => {
            if let Some(rest) = id.strip_prefix("HDR-") {
                // HDR-1x04-2.54 -> TSW-104-07-G-S, HDR-2x05-2.54 -> TSW-105-07-G-D.
                let (rows, cols) = rest.split_once('-')?.0.split_once('x')?;
                let row = match rows { "1" => "S", "2" => "D", _ => return None };
                return Some(("Samtec", format!("TSW-1{:02}-07-G-{row}", cols.parse::<u32>().ok()?)));
            }
            let pins: u32 = id.strip_prefix("JST-PH-")?.parse().ok()?;
            ("JST", format!("S{pins}B-PH-K-S"))
        }
    })
}

/// A value in base units from text like `4k7`, `4.7k`, `10K`, `100R`, `1M`, `100n`, `4.7uF`.
pub fn parse_value(s: &str, unit: char) -> Option<f64> {
    let s = s.trim().trim_end_matches(|c: char| c == unit || c == unit.to_ascii_uppercase() || c == 'Ω' || c.is_whitespace());
    let scale = |c: char| {
        Some(match c {
            'p' => 1e-12,
            'n' => 1e-9,
            'u' | 'µ' => 1e-6,
            'm' => 1e-3,
            'R' | 'r' => 1.0,
            'k' | 'K' => 1e3,
            'M' => 1e6,
            _ => return None,
        })
    };
    if let Ok(x) = s.parse::<f64>() {
        return Some(x);
    }
    let (i, c) = s.char_indices().find(|(_, c)| !c.is_ascii_digit() && *c != '.')?;
    let m = scale(c)?;
    let (whole, frac) = (&s[..i], &s[i + c.len_utf8()..]);
    if !frac.chars().all(|c| c.is_ascii_digit()) || (whole.contains('.') && !frac.is_empty()) {
        return None;
    }
    let num: f64 = if frac.is_empty() { whole.parse().ok()? } else { format!("{whole}.{frac}").parse().ok()? };
    Some(num * m)
}

/// Yageo RC series, 1 %: RC0603FR-0710KL, RC0603FR-074K7L, RC0603FR-07100RL. Zero ohm is 5 %.
fn resistor(size: &str, v: &str) -> Option<String> {
    if !["0402", "0603", "0805", "1206"].contains(&size) {
        return None;
    }
    let ohms = parse_value(v, 'r')?;
    if ohms == 0.0 {
        return Some(format!("RC{size}JR-070RL"));
    }
    let (n, letter) = match ohms {
        x if x < 1e3 => (x, 'R'),
        x if x < 1e6 => (x / 1e3, 'K'),
        x if x <= 10e6 => (x / 1e6, 'M'),
        _ => return None,
    };
    // Three significant figures at most, written with the multiplier letter as the decimal point.
    let text = format!("{:.2}", n);
    let text = text.trim_end_matches('0').trim_end_matches('.');
    let digits: String = text.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.trim_start_matches('0').len() > 3 || n < 1.0 {
        return None;
    }
    let code = match text.split_once('.') {
        Some((a, b)) => format!("{a}{letter}{b}"),
        None => format!("{text}{letter}"),
    };
    Some(format!("RC{size}FR-07{code}L"))
}

/// Common Murata GRM X7R/X5R/C0G numbers by size and value.
fn capacitor(size: &str, v: &str) -> Option<&'static str> {
    let pf = (parse_value(v, 'f')? * 1e12).round() as u64;
    Some(match (size, pf) {
        ("0402", 100_000) => "GRM155R71C104KA88D",
        ("0402", 1_000_000) => "GRM155R61A105KE15D",
        ("0402", 10_000) => "GRM155R71H103KA88D",
        ("0402", 18) => "GRM1555C1H180JA01D",
        ("0603", 100_000) => "GRM188R71H104KA93D",
        ("0603", 1_000_000) => "GRM188R71E105KA12D",
        ("0603", 4_700_000) => "GRM188R61A475KE15D",
        ("0603", 10_000_000) => "GRM188R61A106KE69D",
        ("0603", 10_000) => "GRM188R71H103KA01D",
        ("0603", 22) => "GRM1885C1H220JA01D",
        ("0603", 18) => "GRM1885C1H180JA01D",
        ("0805", 100_000) => "GRM21BR71H104KA01L",
        ("0805", 1_000_000) => "GRM21BR71H105KA12L",
        ("0805", 4_700_000) => "GRM21BR61E475KA12L",
        ("0805", 10_000_000) => "GRM21BR61E106KA73L",
        ("1206", 10_000_000) => "GRM31CR71E106KA12L",
        ("1206", 22_000_000) => "GRM31CR61C226ME15L",
        _ => return None,
    })
}

/// Lite-On LTST chip LEDs by colour.
fn led(size: &str, v: &str) -> Option<String> {
    let series = match size {
        "0603" => "C191",
        "0805" => "C171",
        "1206" => "C150",
        _ => return None,
    };
    let colour = match v.to_ascii_lowercase().as_str() {
        "red" => "KRKT",
        "green" => "KGKT",
        "yellow" if size == "0603" => "KSKT",
        "orange" if size == "0603" => "KFKT",
        "blue" if size == "0603" => "TBKT",
        _ => return None,
    };
    Some(format!("LTST-{series}{colour}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn value_dependent_part_numbers() {
        let m = |id: &str, v: &str| mpn_for(id, v).map(|(_, m)| m);
        assert_eq!(m("RES-0603", "10k").as_deref(), Some("RC0603FR-0710KL"));
        assert_eq!(m("RES-0603", "4k7").as_deref(), Some("RC0603FR-074K7L"));
        assert_eq!(m("RES-0603", "4.7k").as_deref(), Some("RC0603FR-074K7L"));
        assert_eq!(m("RES-0603", "5.1k").as_deref(), Some("RC0603FR-075K1L"));
        assert_eq!(m("RES-0402", "100").as_deref(), Some("RC0402FR-07100RL"));
        assert_eq!(m("RES-0805", "1M").as_deref(), Some("RC0805FR-071ML"));
        assert_eq!(m("RES-0603", "330R").as_deref(), Some("RC0603FR-07330RL"));
        assert_eq!(m("RES-0603", "0").as_deref(), Some("RC0603JR-070RL"));
        assert_eq!(m("RES-0603", "banana"), None);
        assert_eq!(m("CAP-0603", "100n").as_deref(), Some("GRM188R71H104KA93D"));
        assert_eq!(m("CAP-0603", "1uF").as_deref(), Some("GRM188R71E105KA12D"));
        assert_eq!(m("CAP-0603", "0.1u").as_deref(), Some("GRM188R71H104KA93D"));
        assert_eq!(m("CAP-0603", "3.3n"), None);
        assert_eq!(m("CAP-0402", "18p").as_deref(), Some("GRM1555C1H180JA01D"));
        assert_eq!(m("CAP-0805", "4.7u").as_deref(), Some("GRM21BR61E475KA12L"));
        assert_eq!(m("RES-0603", "12k").as_deref(), Some("RC0603FR-0712KL"));
        assert_eq!(m("XTAL-3225", "24M").as_deref(), Some("ABM8-24.000MHZ-B2-T"));
        assert_eq!(m("XTAL-3225", "24MHz").as_deref(), Some("ABM8-24.000MHZ-B2-T"));
        assert_eq!(m("LED-0603", "Red").as_deref(), Some("LTST-C191KRKT"));
        assert_eq!(m("LDO-SOT23-5", "3.3V").as_deref(), Some("AP2112K-3.3TRG1"));
        assert_eq!(m("LDO-SOT23-3", "3.3").as_deref(), Some("MCP1700T-3302E/TT"));
        assert_eq!(m("HDR-1x04-2.54", "").as_deref(), Some("TSW-104-07-G-S"));
        assert_eq!(m("HDR-2x05-2.54", "").as_deref(), Some("TSW-105-07-G-D"));
        assert_eq!(m("JST-PH-2", "").as_deref(), Some("S2B-PH-K-S"));
        assert_eq!(m("SW-TACT-6MM", "").as_deref(), Some("B3F-1000"));
        assert_eq!(m("XTAL-3225", "16M"), None);
    }
}
