//! 3D models: a footprint named like one of KiCad's standard SMD chip footprints points at KiCad's
//! own model, through the `KICAD10_3DMODEL_DIR` variable KiCad defines.

use crate::sexpr::{Node, node};

/// Imperial size code to the metric code KiCad puts in the name.
fn metric(imperial: &str) -> Option<&'static str> {
    Some(match imperial {
        "0201" => "0603",
        "0402" => "1005",
        "0603" => "1608",
        "0805" => "2012",
        "1206" => "3216",
        "1210" => "3225",
        "1812" => "4532",
        "2010" => "5025",
        "2512" => "6332",
        _ => return None,
    })
}

/// The KiCad model path for a footprint called `R_0603_1608Metric` (and the C, L, LED, D, F
/// families), when the name is exactly KiCad's.
pub fn model_path(footprint: &str) -> Option<String> {
    let mut parts = footprint.split('_');
    let (family, imperial, metric_code) = (parts.next()?, parts.next()?, parts.next()?);
    let dir = match family {
        "R" => "Resistor_SMD",
        "C" => "Capacitor_SMD",
        "L" => "Inductor_SMD",
        "LED" => "LED_SMD",
        "D" => "Diode_SMD",
        "F" => "Fuse",
        _ => return None,
    };
    if parts.next().is_some() || metric_code != format!("{}Metric", metric(imperial)?) {
        return None;
    }
    Some(format!("${{KICAD10_3DMODEL_DIR}}/{dir}.3dshapes/{footprint}.step"))
}

/// The `(model ...)` node for a footprint, if it maps to a stock model.
pub fn model_node(footprint: &str) -> Option<Node> {
    let xyz = |v: f64| node("xyz").num(v).num(v).num(v);
    Some(
        node("model")
            .str(&model_path(footprint)?)
            .child(node("offset").child(xyz(0.0)))
            .child(node("scale").child(xyz(1.0)))
            .child(node("rotate").child(xyz(0.0))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_chip_names_map_and_others_do_not() {
        assert_eq!(model_path("R_0603_1608Metric").unwrap(), "${KICAD10_3DMODEL_DIR}/Resistor_SMD.3dshapes/R_0603_1608Metric.step");
        assert!(model_path("LED_0805_2012Metric").unwrap().contains("LED_SMD.3dshapes"));
        assert!(model_path("R_0603_9999Metric").is_none());
        assert!(model_path("SOT-23-3").is_none());
        assert!(model_path("R_0603_1608Metric_Pad1.05x0.95mm").is_none());
    }

    /// Every mapped model exists in a local KiCad install (skipped when there is none).
    #[test]
    fn mapped_models_exist_in_kicad() {
        let root = std::path::Path::new("/Applications/KiCad/KiCad.app/Contents/SharedSupport/3dmodels");
        if !root.exists() {
            return;
        }
        for (f, i, m) in [("R", "0603", "1608"), ("C", "0402", "1005"), ("LED", "0805", "2012"), ("R", "1206", "3216")] {
            let name = format!("{f}_{i}_{m}Metric");
            let p = model_path(&name).unwrap().replace("${KICAD10_3DMODEL_DIR}", root.to_str().unwrap());
            assert!(std::path::Path::new(&p).exists(), "{p}");
        }
    }
}
