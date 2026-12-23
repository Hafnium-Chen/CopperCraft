//! No-lead packages whose leads are not all alike: `lead_overrides` for `dfn` and `qfn`.

use super::{Dim, Dims, PAD_GAP, round};
use serde_json::Value;
use std::collections::BTreeMap;

/// A lead's land: (centre from the middle, length, width).
pub(super) type Land = (f64, f64, f64);

/// The lands of the leads `v` (`lead_overrides`) lists, by lead number. Each group's numbers go
/// through `land`, the same equations as the `rest` (their lead length and width). `side` is the
/// number of leads along one side and `x` the ordinary land's width. A wider land beside ordinary
/// ones is trimmed to keep the least copper gap, as `fit_width` trims every lead to the pitch.
pub(super) fn lead_overrides(v: &Value, pins: usize, side: usize, pitch: f64, x: f64, rest: (Dim, Dim), land: &dyn Fn(Dim, Dim) -> Result<Land, String>) -> Result<BTreeMap<usize, Land>, String> {
    let shape = "`lead_overrides` is a list of {\"pins\": [3, 8], \"lead_w\": [min, max], \"lead_len\": [min, max]} for leads that differ from the rest";
    let mut differ: BTreeMap<usize, Land> = BTreeMap::new();
    for o in v.as_array().ok_or(shape)? {
        let nums: Vec<usize> = o.get("pins").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_u64).map(|n| n as usize).collect()).unwrap_or_default();
        if nums.is_empty() || nums.iter().any(|n| !(1..=pins).contains(n)) {
            return Err(format!("{shape}; each `pins` holds lead numbers from 1 to {pins}"));
        }
        let dim = |k: &str, rest: Dim| match o.get(k).filter(|v| !v.is_null()) {
            None => Ok(rest),
            Some(v) => Dims::parse(v).filter(|x| x.min >= 0.0).ok_or_else(|| format!("`lead_overrides` `{k}` must be mm as [min, max] or a number; got {v}")),
        };
        let l = land(dim("lead_len", rest.0)?, dim("lead_w", rest.1)?)?;
        for n in nums {
            if differ.insert(n, l).is_some() {
                return Err(format!("lead {n} is in more than one `lead_overrides` group"));
            }
        }
    }
    let same_side = |a: usize, b: usize| (a - 1) / side == (b - 1) / side;
    // Two wide leads side by side each keep to the pitch.
    let given_widths = differ.clone();
    for (n, l) in &mut differ {
        for m in [n.saturating_sub(1), n + 1] {
            if (1..=pins).contains(&m) && same_side(*n, m) {
                let room = if given_widths.contains_key(&m) { pitch - PAD_GAP } else { 2.0 * (pitch - PAD_GAP) - x };
                // A trimmed width rounds down, so the 0.01 mm grid never eats into the gap.
                l.2 = if l.2 > room { (room * 100.0 + 1e-9).floor() / 100.0 } else { round(l.2) };
            }
        }
    }
    Ok(differ)
}
