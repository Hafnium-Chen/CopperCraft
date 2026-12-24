//! Controlled impedance: named profiles (Layer Stack Manager > Impedance) and the field solver
//! that turns a profile into a track width, and for a differential pair a gap, on each signal
//! layer from the stack's dielectric heights, Dk and copper thickness.
//!
//! The formulas are the published closed forms:
//! - surface microstrip: Hammerstad and Jensen (1980), with their copper thickness correction,
//!   as given in Wadell, "Transmission Line Design Handbook" (1991), section 3.4;
//! - stripline: Wheeler (1978) with thickness, Wadell section 3.5, and the asymmetric (offset)
//!   strip as the parallel combination of two symmetric striplines;
//! - edge-coupled pairs: IPC-2141A, `Zdiff = 2 Z0 (1 - 0.48 e^(-0.96 s/h))` for microstrip and
//!   `Zdiff = 2 Z0 (1 - 0.347 e^(-2.9 s/b))` for stripline.
//!
//! Solder mask over a surface microstrip is off by default (bare copper). A profile with
//! `solder_mask` applies the embedded-microstrip correction of the IPC Design Guide for
//! Electronic Packaging Utilizing High-Speed Techniques (IPC-2251, 4th working draft, 2001):
//! `Z = Z_surface (1 - c / 0.1 in)`, `c` the coating over the track, here the stack's solder mask
//! thickness on that side (10 um when the stack lists no mask). The guide calls it an
//! approximation; it is gentle for thin masks, which field solvers put a little lower still.

use crate::pcb::{DEFAULT_MASK, Layer, LayerStack, StackKind};
use crate::rules::Rule;
use coppercraft_geom::Coord;
use serde::{Deserialize, Serialize};
use std::f64::consts::{E, PI};

/// A differential pair's gap when the profile gives neither a gap nor a ratio: 0.15 mm, a
/// common fab's comfortable minimum spacing for outer layers.
pub const DEFAULT_GAP: Coord = 150_000;

/// The impedance of free space, ohms.
const ETA0: f64 = 376.730_313;

/// A named impedance target, such as "50R" single ended or "90R USB" differential.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ImpedanceProfile {
    pub name: String,
    /// Edge-coupled pair; the target is the differential impedance.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub differential: bool,
    /// Target impedance, ohms.
    pub target: f64,
    /// A differential profile's fixed edge-to-edge gap. Without one (and without `gap_ratio`) the
    /// pair is solved at [`DEFAULT_GAP`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gap: Option<Coord>,
    /// The gap as a multiple of the solved width (2.0 for gap = 2 w), used when `gap` is unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gap_ratio: Option<f64>,
    /// Surface microstrip covered by the stack's solder mask (the IPC-2251 correction).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub solder_mask: bool,
    /// Layers set by hand. Every other signal layer uses its nearest copper layers above and
    /// below as references.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<ProfileLayer>,
}

/// One signal layer's settings in a profile.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProfileLayer {
    pub layer: Layer,
    /// Not routed with this profile.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub off: bool,
    /// The reference plane above; none means nothing above (a surface microstrip).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_ref: Option<Layer>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bottom_ref: Option<Layer>,
}

/// The transmission line a signal layer and its references make.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Structure {
    Microstrip,
    Stripline,
}

/// A profile solved on one layer. Lengths in nm; `z` is what the rounded width (and gap) achieve.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Solved {
    pub layer: Layer,
    pub name: String,
    pub top_ref: Option<Layer>,
    pub bottom_ref: Option<Layer>,
    pub structure: Structure,
    /// Dielectric between the track and the reference above / below.
    pub h_top: Coord,
    pub h_bottom: Coord,
    /// Thickness-weighted Dk of that dielectric.
    pub dk: f64,
    pub copper: Coord,
    pub width: Coord,
    pub gap: Option<Coord>,
    pub z: f64,
    /// For a pair, each track's own single-ended impedance.
    pub z_single: f64,
}

/// A layer the profile could not be solved on, and why.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Unsolved {
    pub layer: Layer,
    pub name: String,
    pub error: String,
}

/// The layer and default references of every signal layer, top to bottom.
fn signal_layers(stack: &LayerStack) -> Vec<(usize, Layer)> {
    stack.layers.iter().enumerate().filter_map(|(i, l)| (l.kind == StackKind::Signal).then_some((i, l.layer?))).collect()
}

fn is_copper(k: StackKind) -> bool {
    matches!(k, StackKind::Signal | StackKind::Plane)
}

/// The nearest copper layers above and below stack row `i`.
pub fn default_refs(stack: &LayerStack, i: usize) -> (Option<Layer>, Option<Layer>) {
    let up = stack.layers[..i].iter().rev().find(|l| is_copper(l.kind)).and_then(|l| l.layer);
    let down = stack.layers[i + 1..].iter().find(|l| is_copper(l.kind)).and_then(|l| l.layer);
    (up, down)
}

/// Height and weighted Dk of everything between stack rows `a` and `b` (exclusive). Copper in
/// between counts as height with the neighbouring Dk.
fn between(stack: &LayerStack, a: usize, b: usize) -> Result<(f64, f64), String> {
    let (lo, hi) = (a.min(b), a.max(b));
    let (mut h, mut dk_h, mut dk_sum) = (0.0, 0.0, 0.0);
    for l in &stack.layers[lo + 1..hi] {
        let t = l.thickness as f64 / 1e6;
        h += t;
        if l.kind == StackKind::Dielectric {
            let dk = l.dielectric_constant.ok_or_else(|| format!("dielectric \"{}\" has no Dk: set it with pcb.stackup.layer {{\"layer\": \"{}\", \"dk\": 4.3}}", l.name, l.name))?;
            dk_h += t;
            dk_sum += dk * t;
        }
    }
    if dk_h <= 0.0 {
        return Err("no dielectric between the layer and its reference".into());
    }
    Ok((h, dk_sum / dk_h))
}

/// Hammerstad and Jensen's zero-thickness microstrip impedance in air for `u = w/h`.
fn z01(u: f64) -> f64 {
    let f = 6.0 + (2.0 * PI - 6.0) * (-(30.666 / u).powf(0.7528)).exp();
    ETA0 / (2.0 * PI) * (f / u + (1.0 + 4.0 / (u * u)).sqrt()).ln()
}

/// Hammerstad and Jensen's effective permittivity for `u = w/h`.
fn eps_eff(u: f64, er: f64) -> f64 {
    let a = 1.0 + ((u.powi(4) + (u / 52.0).powi(2)) / (u.powi(4) + 0.432)).ln() / 49.0 + (1.0 + (u / 18.1).powi(3)).ln() / 18.7;
    let b = 0.564 * ((er - 0.9) / (er + 3.0)).powf(0.053);
    (er + 1.0) / 2.0 + (er - 1.0) / 2.0 * (1.0 + 10.0 / u).powf(-a * b)
}

/// Surface microstrip impedance: width `w`, dielectric height `h`, copper `t` (any one unit).
pub fn microstrip(w: f64, h: f64, t: f64, er: f64) -> f64 {
    let u = w / h;
    let tn = t / h;
    let (u1, ur) = if tn > 0.0 {
        let coth = 1.0 / (6.517 * u).sqrt().tanh();
        let du1 = tn / PI * (1.0 + 4.0 * E / (tn * coth * coth)).ln();
        let dur = 0.5 * (1.0 + 1.0 / (er - 1.0).max(0.0).sqrt().cosh()) * du1;
        (u + du1, u + dur)
    } else {
        (u, u)
    };
    let ee = eps_eff(ur, er) * (z01(u1) / z01(ur)).powi(2);
    z01(ur) / ee.sqrt()
}

/// Symmetric stripline (Wheeler): width `w` centred between planes `b` apart, copper `t`.
pub fn stripline_sym(w: f64, b: f64, t: f64, er: f64) -> f64 {
    let x = t / b;
    let dw = if x > 0.0 {
        let n = 2.0 / (1.0 + 2.0 / 3.0 * x / (1.0 - x));
        x / (PI * (1.0 - x)) * (1.0 - 0.5 * ((x / (2.0 - x)).powi(2) + (0.0796 * x / (w / b + 1.1 * x)).powf(n)).ln())
    } else {
        0.0
    };
    let m = w / (b - t) + dw;
    let k = 8.0 / (PI * m);
    30.0 / er.sqrt() * (1.0 + 4.0 / (PI * m) * (k + (k * k + 6.27).sqrt())).ln()
}

/// Offset stripline: dielectric `h1` above and `h2` below the track.
pub fn stripline(w: f64, h1: f64, h2: f64, t: f64, er: f64) -> f64 {
    let za = stripline_sym(w, 2.0 * h1 + t, t, er);
    let zb = stripline_sym(w, 2.0 * h2 + t, t, er);
    2.0 * za * zb / (za + zb)
}

/// One layer's geometry, in mm.
#[derive(Clone, Copy)]
struct Geo {
    structure: Structure,
    h1: f64,
    h2: f64,
    t: f64,
    er: f64,
    /// Coating over a microstrip, mm.
    coat: f64,
}

impl Geo {
    fn z0(&self, w: f64) -> f64 {
        match self.structure {
            Structure::Microstrip => microstrip(w, self.h1.max(self.h2), self.t, self.er) * (1.0 - self.coat / 2.54).max(0.5),
            Structure::Stripline => stripline(w, self.h1, self.h2, self.t, self.er),
        }
    }

    fn zdiff(&self, w: f64, s: f64) -> f64 {
        let z0 = self.z0(w);
        match self.structure {
            Structure::Microstrip => 2.0 * z0 * (1.0 - 0.48 * (-0.96 * s / self.h1.max(self.h2)).exp()),
            Structure::Stripline => 2.0 * z0 * (1.0 - 0.347 * (-2.9 * s / (self.h1 + self.h2 + self.t)).exp()),
        }
    }

    fn z(&self, w: f64, gap: Option<f64>, diff: bool) -> f64 {
        if diff { self.zdiff(w, gap.unwrap_or(w)) } else { self.z0(w) }
    }
}

impl ImpedanceProfile {
    /// The pair's gap for width `w` (mm), in mm: the fixed gap, else the ratio, else [`DEFAULT_GAP`].
    fn gap_mm(&self, w: f64) -> f64 {
        match (self.gap, self.gap_ratio) {
            (Some(g), _) => g as f64 / 1e6,
            (None, Some(r)) if r > 0.0 => r * w,
            _ => DEFAULT_GAP as f64 / 1e6,
        }
    }
}

fn row_of(stack: &LayerStack, l: Layer) -> Option<usize> {
    stack.layers.iter().position(|x| x.layer == Some(l))
}

/// The solder mask over stack row `si` on its open side (`up` is toward the top), mm: none when
/// other copper lies between it and the mask, [`DEFAULT_MASK`] when the stack lists no mask layers.
fn coating(stack: &LayerStack, si: usize, up: bool) -> f64 {
    let side: Box<dyn Iterator<Item = &crate::pcb::StackLayer>> = if up { Box::new(stack.layers[..si].iter().rev()) } else { Box::new(stack.layers[si + 1..].iter()) };
    for l in side {
        match l.kind {
            k if is_copper(k) => return 0.0,
            StackKind::SolderMask => return l.thickness as f64 / 1e6,
            _ => {}
        }
    }
    if stack.has_masks() { 0.0 } else { DEFAULT_MASK as f64 / 1e6 }
}

/// The structure stack row `si` makes with references `top` and `bot`.
fn geometry(stack: &LayerStack, si: usize, top: Option<Layer>, bot: Option<Layer>, mask: bool) -> Result<Geo, String> {
    let find = |r: Layer, above: bool| -> Result<usize, String> {
        let i = row_of(stack, r).filter(|&i| is_copper(stack.layers[i].kind)).ok_or_else(|| format!("reference {r:?} is not a copper layer of the stack"))?;
        if above != (i < si) {
            return Err(format!("reference {r:?} is not {} the layer", if above { "above" } else { "below" }));
        }
        Ok(i)
    };
    let t = stack.layers[si].thickness as f64 / 1e6;
    let up = top.map(|r| find(r, true).and_then(|i| between(stack, i, si))).transpose()?;
    let down = bot.map(|r| find(r, false).and_then(|i| between(stack, si, i))).transpose()?;
    Ok(match (up, down) {
        (Some((h1, e1)), Some((h2, e2))) => Geo { structure: Structure::Stripline, h1, h2, t, er: (e1 * h1 + e2 * h2) / (h1 + h2), coat: 0.0 },
        (Some((h, er)), None) => Geo { structure: Structure::Microstrip, h1: h, h2: 0.0, t, er, coat: if mask { coating(stack, si, false) } else { 0.0 } },
        (None, Some((h, er))) => Geo { structure: Structure::Microstrip, h1: 0.0, h2: h, t, er, coat: if mask { coating(stack, si, true) } else { 0.0 } },
        (None, None) => return Err("no reference plane: give it a top_ref or bottom_ref".into()),
    })
}

/// The narrowest width step the solver reports, nm.
const STEP: Coord = 100;

/// Solve `p` on every signal layer of `stack` it routes on, top to bottom.
pub fn solve(stack: &LayerStack, p: &ImpedanceProfile) -> Vec<Result<Solved, Unsolved>> {
    let mut out = vec![];
    for (si, layer) in signal_layers(stack) {
        let set = p.layers.iter().find(|x| x.layer == layer);
        if set.is_some_and(|x| x.off) {
            continue;
        }
        let (top, bot) = set.map_or_else(|| default_refs(stack, si), |x| (x.top_ref, x.bottom_ref));
        let name = stack.layers[si].name.clone();
        let fail = |error: String| Err(Unsolved { layer, name: name.clone(), error });
        let g = match geometry(stack, si, top, bot, p.solder_mask) {
            Ok(g) => g,
            Err(e) => {
                out.push(fail(e));
                continue;
            }
        };
        // Impedance falls as the width grows: bisect between 1 um and 20 mm.
        let zw = |w: f64| g.z(w, Some(p.gap_mm(w)), p.differential);
        let f = |w: f64| zw(w) - p.target;
        let (mut lo, mut hi) = (0.001, 20.0);
        if f(lo) < 0.0 || f(hi) > 0.0 {
            let (zmax, zmin) = (zw(lo), zw(hi));
            out.push(fail(format!("{:.0} ohm is out of reach on this layer ({zmin:.0} to {zmax:.0} ohm): change the target or the dielectric", p.target)));
            continue;
        }
        for _ in 0..80 {
            let mid = (lo + hi) / 2.0;
            if f(mid) > 0.0 { lo = mid } else { hi = mid }
        }
        let width = ((lo + hi) / 2.0 * 1e6 / STEP as f64).round() as Coord * STEP;
        let wmm = width as f64 / 1e6;
        let gap_nm = p.differential.then(|| p.gap.unwrap_or_else(|| (p.gap_mm(wmm) * 1e6 / STEP as f64).round() as Coord * STEP));
        let nm = |x: f64| (x * 1e6).round() as Coord;
        out.push(Ok(Solved {
            layer,
            name,
            top_ref: top,
            bottom_ref: bot,
            structure: g.structure,
            h_top: nm(g.h1),
            h_bottom: nm(g.h2),
            dk: (g.er * 1000.0).round() / 1000.0,
            copper: stack.layers[si].thickness,
            width,
            gap: gap_nm,
            z: round2(g.z(wmm, gap_nm.map(|x| x as f64 / 1e6), p.differential)),
            z_single: round2(g.z0(wmm)),
        }));
    }
    out
}

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

/// The width and gap profile `name` sets on `layer`, for Width and DiffPairsRouting rules that
/// reference it. None when there is no such profile or it cannot be solved there.
pub fn resolve(stack: &LayerStack, profiles: &[ImpedanceProfile], name: &str, layer: Layer) -> Option<(Coord, Option<Coord>)> {
    let p = profiles.iter().find(|p| p.name.eq_ignore_ascii_case(name))?;
    solve(stack, p).into_iter().flatten().find(|s| s.layer == layer).map(|s| (s.width, s.gap))
}

/// 64 bit FNV-1a of `text` from `basis`.
fn fnv(basis: u64, text: &str) -> u64 {
    text.bytes().fold(basis, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3))
}

/// The GUID a profile goes by in Altium files we write: fixed by its name, so every export of
/// the same board gives the same id.
pub fn profile_guid(name: &str) -> String {
    let name = name.to_ascii_lowercase();
    let (a, b) = (fnv(0xcbf2_9ce4_8422_2325, &name), fnv(0x6c62_272e_07bb_0142, &name));
    format!("{{{:08X}-{:04X}-{:04X}-{:04X}-{:012X}}}", a >> 32, (a >> 16) & 0xFFFF, a & 0xFFFF, b >> 48, b & 0xFFFF_FFFF_FFFF)
}

/// Our own key on a rule from Altium, beside Altium's: what its sizes were worked out for, as
/// `layer:hash` for each signal layer. Where the board still gives the same hash Altium's sizes
/// stand; elsewhere the rule asks for ours.
pub const BASIS: &str = "IMPEDANCEBASIS";

/// What `p` is solved from on each signal layer, as [`BASIS`] has it: the geometry and the
/// profile's own numbers. Without a geometry it is the whole stack, as any change to it may matter.
fn basis(stack: &LayerStack, p: &ImpedanceProfile) -> Vec<(Layer, String)> {
    let layers = signal_layers(stack);
    let last = stack.layers.iter().rposition(|l| is_copper(l.kind));
    let one = |(si, layer): (usize, Layer)| {
        let set = p.layers.iter().find(|x| x.layer == layer);
        let (top, bot) = set.map_or_else(|| default_refs(stack, si), |x| (x.top_ref, x.bottom_ref));
        let nm = |x: f64| (x * 1e6).round();
        let from = match geometry(stack, si, top, bot, p.solder_mask) {
            _ if set.is_some_and(|x| x.off) => "off".into(),
            Ok(g) => format!("{:?} {} {} {} {:.3} {}", g.structure, nm(g.h1), nm(g.h2), nm(g.t), g.er, nm(g.coat)),
            Err(e) => format!("{e} {:?}", stack.layers.iter().filter(|l| is_copper(l.kind) || l.kind == StackKind::Dielectric).map(|l| (l.kind, l.thickness, l.dielectric_constant)).collect::<Vec<_>>()),
        };
        let hash = fnv(0xcbf2_9ce4_8422_2325, &format!("{from} {:.3} {} {:?} {:?}", p.target, p.differential, p.gap, p.gap_ratio));
        let at = match layer {
            _ if Some(si) == last => "BOTTOM".into(),
            Layer::Copper(0) => "TOP".into(),
            Layer::Copper(n) => format!("MID{n}"),
            l => format!("{l:?}"),
        };
        (layer, format!("{at}:{hash:016x}"))
    };
    layers.into_iter().map(one).collect()
}

fn named<'a>(rule: &Rule, profiles: &'a [ImpedanceProfile]) -> Option<&'a ImpedanceProfile> {
    let name = rule.get("IMPEDANCEPROFILE")?;
    profiles.iter().find(|p| p.name.eq_ignore_ascii_case(name))
}

/// Whether Altium worked out `rule`'s sizes from a profile of its own (one with our id is from a
/// file we wrote, whose sizes nobody worked out).
fn from_altium(rule: &Rule, profiles: &[ImpedanceProfile]) -> bool {
    rule.get("IMPEDANCEPROFILEDRIVEN").is_some_and(|v| v.eq_ignore_ascii_case("TRUE"))
        && rule.get("IMPEDANCEPROFILEID").is_some_and(|id| !profiles.iter().any(|p| id.eq_ignore_ascii_case(&profile_guid(&p.name))))
}

/// The layers where the sizes Altium worked out for `rule` still stand, as another solver's answer
/// differs by a few micrometres: those where the profile `p` it names is solved from the same
/// numbers as then. All of them for a rule whose [`BASIS`] is not known.
fn altiums(rule: &Rule, stack: &LayerStack, profiles: &[ImpedanceProfile], p: &ImpedanceProfile) -> Vec<Layer> {
    let target = rule.get("IMPEDANCEPROFILEVALUE").and_then(|v| v.trim().parse::<f64>().ok());
    if !from_altium(rule, profiles) || !target.is_some_and(|z| (z - p.target).abs() < 0.01) {
        return vec![];
    }
    let known = rule.get(BASIS);
    basis(stack, p).into_iter().filter(|(_, b)| known.is_none_or(|k| k.split(' ').any(|k| k == b))).map(|(l, _)| l).collect()
}

/// The [`BASIS`] of `rule` on this board, for a rule Altium worked out the sizes of.
pub fn basis_of(rule: &Rule, stack: &LayerStack, profiles: &[ImpedanceProfile]) -> Option<String> {
    let p = named(rule, profiles).filter(|_| from_altium(rule, profiles))?;
    Some(basis(stack, p).into_iter().map(|(_, b)| b).collect::<Vec<_>>().join(" "))
}

/// The solved widths and gaps `rule` asks for, by layer: its impedance profile's, where the profile
/// can be solved and the sizes Altium worked out do not stand. On other layers the rule's own hold.
pub fn asked(rule: &Rule, stack: &LayerStack, profiles: &[ImpedanceProfile]) -> Vec<Solved> {
    let Some(p) = named(rule, profiles) else { return vec![] };
    let stand = altiums(rule, stack, profiles, p);
    if signal_layers(stack).iter().all(|(_, l)| stand.contains(l)) {
        return vec![];
    }
    solve(stack, p).into_iter().flatten().filter(|s| !stand.contains(&s.layer)).collect()
}

/// Where the sizes a rule from Altium asks for on a layer come from.
#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    /// Altium worked them out, and what it did so from is unchanged.
    Altium,
    /// Our solution: width and gap.
    Ours(Coord, Option<Coord>),
    /// Altium's, though they are for another stack or profile: ours cannot be solved, and why.
    Stale(String),
}

/// The [`Source`] of `rule`'s sizes on each signal layer, for a rule whose sizes came from Altium.
pub fn sources(rule: &Rule, stack: &LayerStack, profiles: &[ImpedanceProfile]) -> Vec<(Layer, Source)> {
    let Some(name) = rule.get("IMPEDANCEPROFILE").filter(|_| from_altium(rule, profiles)) else { return vec![] };
    let p = named(rule, profiles);
    let stand = p.map(|p| altiums(rule, stack, profiles, p)).unwrap_or_default();
    let solved = p.map(|p| solve(stack, p));
    let of = |l: Layer| match &solved {
        _ if stand.contains(&l) => Source::Altium,
        None => Source::Stale(format!("the board has no impedance profile {name}")),
        Some(all) => all.iter().find_map(|s| match s {
            Ok(s) if s.layer == l => Some(Source::Ours(s.width, s.gap)),
            Err(e) if e.layer == l => Some(Source::Stale(e.error.clone())),
            _ => None,
        }).unwrap_or_else(|| Source::Stale("the profile is off there".into())),
    };
    signal_layers(stack).into_iter().map(|(_, l)| (l, of(l))).collect()
}

/// Parse a target such as `50`, `"90R"`, `"90 ohm"` or `"100Ω"`.
pub fn parse_target(s: &str) -> Option<f64> {
    let t = s.trim().to_ascii_lowercase();
    let t = t.trim_end_matches("ohms").trim_end_matches("ohm").trim_end_matches('r').trim_end_matches('Ω').trim();
    t.parse::<f64>().ok().filter(|z| *z > 0.0 && z.is_finite())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pcb::StackLayer;

    fn cu(n: u8, kind: StackKind, t: Coord) -> StackLayer {
        StackLayer { layer: Some(Layer::Copper(n)), name: format!("L{}", n + 1), kind, thickness: t, material: "Copper".into(), dielectric_constant: None, ply: None, altium: None }
    }
    fn diel(t: Coord, dk: f64) -> StackLayer {
        StackLayer { layer: None, name: "Diel".into(), kind: StackKind::Dielectric, thickness: t, material: "FR-4".into(), dielectric_constant: Some(dk), ply: None, altium: None }
    }
    const OZ: Coord = 35_000;

    /// Top Layer over a ground plane 0.2 mm below, then a stripline between two planes.
    fn four_layer() -> LayerStack {
        LayerStack {
            layers: vec![
                cu(0, StackKind::Signal, OZ),
                diel(200_000, 4.3),
                cu(1, StackKind::Plane, OZ),
                diel(200_000, 4.3),
                cu(2, StackKind::Signal, OZ / 2),
                diel(200_000, 4.3),
                cu(3, StackKind::Plane, OZ),
                diel(200_000, 4.3),
                cu(4, StackKind::Signal, OZ),
            ],
        }
    }

    fn profile(target: f64, differential: bool) -> ImpedanceProfile {
        ImpedanceProfile { name: "p".into(), differential, target, ..Default::default() }
    }

    #[test]
    fn fifty_ohm_microstrip_on_0_2mm_fr4_is_about_0_37mm() {
        let r = solve(&four_layer(), &profile(50.0, false));
        let top = r[0].as_ref().unwrap();
        assert_eq!(top.structure, Structure::Microstrip);
        assert_eq!(top.bottom_ref, Some(Layer::Copper(1)));
        // Hammerstad and Jensen give 0.373 mm for bare (uncoated) copper.
        let w = top.width as f64 / 1e6;
        assert!((w - 0.373).abs() < 0.004, "width {w}");
        assert!((top.z - 50.0).abs() < 0.2, "z {}", top.z);
        // IPC-2141's cruder closed form, 87/sqrt(er+1.41) ln(5.98h/(0.8w+t)), solved for 50 ohm,
        // gives 0.335 mm: within its own stated accuracy of the same answer.
        let ipc = ((5.98 * 0.2) / (50.0 / (87.0 / (4.3f64 + 1.41).sqrt())).exp() - 0.035) / 0.8;
        assert!((w - ipc).abs() / ipc < 0.15, "ipc {ipc} vs {w}");
    }

    /// IPC-2251's coating factor: 20 um of mask over the top layer takes 0.79 % off the
    /// impedance, so 50 ohm needs a slightly wider track; inner striplines are untouched.
    #[test]
    fn solder_mask_is_optional_and_only_covers_surface_layers() {
        let mut s = four_layer();
        let mask = |n: &str| StackLayer { layer: None, name: n.into(), kind: StackKind::SolderMask, thickness: 20_000, material: "Solder Resist".into(), dielectric_constant: Some(3.5), ply: None, altium: None };
        s.layers.insert(0, mask("Top Solder"));
        s.layers.push(mask("Bottom Solder"));
        let bare = solve(&s, &profile(50.0, false));
        let mut p = profile(50.0, false);
        p.solder_mask = true;
        let coated = solve(&s, &p);
        let (b0, c0) = (bare[0].as_ref().unwrap(), coated[0].as_ref().unwrap());
        assert_eq!(b0.width, solve(&four_layer(), &profile(50.0, false))[0].as_ref().unwrap().width);
        assert!(c0.width < b0.width, "{} vs {}", c0.width, b0.width);
        let g = geometry(&s, 1, None, Some(Layer::Copper(1)), true).unwrap();
        let w = b0.width as f64 / 1e6;
        assert!((g.z0(w) / microstrip(w, 0.2, 0.035, 4.3) - (1.0 - 0.02 / 2.54)).abs() < 1e-9);
        assert_eq!(coated[1].as_ref().unwrap().width, bare[1].as_ref().unwrap().width);
        assert!((coated[2].as_ref().unwrap().z - 50.0).abs() < 0.2);
    }

    #[test]
    fn ninety_ohm_differential_microstrip() {
        // No gap given: the pair is solved at the 0.15 mm default, not gap = width.
        let r = solve(&four_layer(), &profile(90.0, true));
        let top = r[0].as_ref().unwrap();
        let w = top.width as f64 / 1e6;
        assert_eq!(top.gap, Some(DEFAULT_GAP));
        assert!((top.z - 90.0).abs() < 0.3, "z {}", top.z);
        // Coupling lowers the pair below twice a single track.
        assert!(top.z_single > 50.0 && top.z_single < 65.0, "z single {}", top.z_single);
        assert!((0.24..0.29).contains(&w), "width {w}");
        // A wider fixed gap couples less, so the tracks must be wider for the same target.
        let mut p = profile(90.0, true);
        p.gap = Some(300_000);
        let loose = solve(&four_layer(), &p)[0].clone().unwrap();
        assert!(loose.width > top.width && loose.gap == Some(300_000));
        // A ratio sets the gap from the solved width (gap = width at 1.0, as the old default).
        p.gap = None;
        p.gap_ratio = Some(1.0);
        let even = solve(&four_layer(), &p)[0].clone().unwrap();
        assert!((0.33..0.40).contains(&(even.width as f64 / 1e6)) && even.gap == Some(even.width), "{even:?}");
        assert!((even.z - 90.0).abs() < 0.3, "z {}", even.z);
    }

    /// Cohn's exact zero-thickness stripline, `30 pi / sqrt(er) K(k) / K(k')`, `k = sech(pi w / 2b)`.
    fn cohn(w: f64, b: f64, er: f64) -> f64 {
        let agm = |mut a: f64, mut g: f64| {
            for _ in 0..40 {
                (a, g) = ((a + g) / 2.0, (a * g).sqrt());
            }
            a
        };
        let kk = |k: f64| PI / (2.0 * agm(1.0, (1.0 - k * k).sqrt()));
        let k = 1.0 / (PI * w / (2.0 * b)).cosh();
        30.0 * PI / er.sqrt() * kk(k) / kk((1.0 - k * k).sqrt())
    }

    #[test]
    fn thin_stripline_matches_cohns_exact_solution() {
        for w in [0.1, 0.2, 0.4, 0.8] {
            let (z, exact) = (stripline_sym(w, 0.4, 0.0, 4.3), cohn(w, 0.4, 4.3));
            assert!((z - exact).abs() / exact < 0.01, "w {w}: {z} vs {exact}");
        }
    }

    #[test]
    fn inner_layers_are_striplines_and_outer_layers_mirror() {
        let r = solve(&four_layer(), &profile(50.0, false));
        assert_eq!(r.len(), 3);
        let mid = r[1].as_ref().unwrap();
        assert_eq!(mid.structure, Structure::Stripline);
        assert_eq!((mid.top_ref, mid.bottom_ref), (Some(Layer::Copper(1)), Some(Layer::Copper(3))));
        assert!(mid.width < r[0].as_ref().unwrap().width);
        assert!((mid.z - 50.0).abs() < 0.2);
        assert_eq!(r[2].as_ref().unwrap().width, r[0].as_ref().unwrap().width);
        // A thicker dielectric needs a wider track.
        let mut s = four_layer();
        s.layers[1].thickness = 300_000;
        assert!(solve(&s, &profile(50.0, false))[0].as_ref().unwrap().width > r[0].as_ref().unwrap().width);
        assert_eq!(resolve(&four_layer(), &[profile(50.0, false)], "P", Layer::Copper(2)), Some((mid.width, None)));
    }

    #[test]
    fn unsolvable_layers_say_why() {
        let mut p = profile(50.0, false);
        p.layers.push(ProfileLayer { layer: Layer::Copper(0), off: false, top_ref: None, bottom_ref: None });
        p.layers.push(ProfileLayer { layer: Layer::Copper(4), off: true, top_ref: None, bottom_ref: None });
        let r = solve(&four_layer(), &p);
        assert_eq!(r.len(), 2);
        assert!(r[0].as_ref().unwrap_err().error.contains("top_ref"));
        let mut s = four_layer();
        s.layers[1].dielectric_constant = None;
        assert!(solve(&s, &profile(50.0, false))[0].as_ref().unwrap_err().error.contains("dk"));
        assert!(solve(&four_layer(), &profile(5000.0, false))[0].as_ref().unwrap_err().error.contains("out of reach"));
        assert_eq!(parse_target("90R"), Some(90.0));
        assert_eq!(parse_target(" 100 ohm"), Some(100.0));
        assert_eq!(parse_target("50Ω"), Some(50.0));
        assert_eq!(parse_target("x"), None);
    }
}
