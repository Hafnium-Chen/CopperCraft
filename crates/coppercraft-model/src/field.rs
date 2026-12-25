//! The impedance of a track's cross-section from its electric field, by the boundary element
//! method: the charge on short flat pieces of the copper and of the faces between two materials
//! is solved for, the planes being mirrors. Copper thickness, solder mask and the gap of a pair
//! are part of the shape, so none of them needs a correction.
//!
//! Only half is solved: a track alone is even about its middle, a pair driven differentially odd.

use std::collections::HashMap;
use std::f64::consts::PI;
use std::sync::{LazyLock, Mutex};

/// The impedance of free space, ohms.
pub(crate) const ETA0: f64 = 376.730_313;

/// A track, or a pair of them, over a plane. Any one unit of length.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Section {
    /// Width and thickness of the copper.
    pub w: f64,
    pub t: f64,
    /// From the plane up to the copper, and the Dk there.
    pub h: f64,
    pub er: f64,
    /// A second plane: from the top of the copper up to it, and the Dk there and beside the copper.
    pub top: Option<(f64, f64)>,
    /// Without a second plane, the coating that follows the copper: its thickness and Dk.
    pub mask: Option<(f64, f64)>,
    /// Between the two tracks of a pair.
    pub gap: Option<f64>,
}

/// What each cross-section came to, by its numbers: the impedance and the effective Dk.
type Known = HashMap<[u64; 9], (f64, f64)>;

/// How finely it is cut: pieces over half a track's width, and over its thickness.
#[derive(Clone, Copy)]
struct Mesh(usize, usize);

/// Within 1 % of a mesh three times as fine, over what a board is made of (see the tests).
const MESH: Mesh = Mesh(10, 6);

/// A flat piece with an even charge: its middle, half its length, and along x or along y.
#[derive(Clone, Copy)]
struct Piece {
    x: f64,
    y: f64,
    half: f64,
    flat: bool,
    /// The Dk below it (or to its left; none for copper) and above it (for copper, outside it).
    below: Option<f64>,
    above: f64,
}

/// Something at a point and its slope along x and y.
type Field = [f64; 3];

fn add(a: Field, b: Field, k: f64) -> Field {
    [a[0] + k * b[0], a[1] + k * b[1], a[2] + k * b[2]]
}

/// `ln r` over the piece, `r` being the distance to `(x, y)`.
fn log_over(p: &Piece, x: f64, y: f64) -> Field {
    let (u, v) = if p.flat { (x - p.x, y - p.y) } else { (y - p.y, x - p.x) };
    let (a, b) = (u + p.half, u - p.half);
    let ln = |d: f64| if d > 0.0 { d.ln() } else { 0.0 };
    let (la, lb) = (ln(a * a + v * v), ln(b * b + v * v));
    let turn = if v.abs() > 1e-15 { (a / v).atan() - (b / v).atan() } else { 0.0 };
    let along = 0.5 * (la - lb);
    let sum = 0.5 * (a * la - b * lb) - 2.0 * p.half + v * turn;
    if p.flat { [sum, along, turn] } else { [sum, turn, along] }
}

/// The potential, times 2 pi e0, of an even charge on `p` over a plane at 0 and under one at `top`.
fn potential(p: &Piece, x: f64, y: f64, top: Option<f64>) -> Field {
    let mirrored = |y| Piece { y, ..*p };
    let near = add(log_over(&mirrored(-p.y), x, y), log_over(p, x, y), -1.0);
    let Some(b) = top else { return near };
    // Two planes mirror each other without end, which has a sum. The nearest three are taken over
    // the piece, and the rest, smooth there, at its middle.
    let near = add(near, log_over(&mirrored(2.0 * b - p.y), x, y), 1.0);
    let (k, u) = (PI / b, x - p.x);
    let all = |at: f64| {
        let v = y - at;
        // Past 300 a cosh overflows, and the sum is nothing.
        let (c, s) = ((k * u).abs().min(300.0).cosh(), (k * u).clamp(-300.0, 300.0).sinh());
        let q = c - (k * v).cos();
        [0.5 * q.ln(), 0.5 * k * s / q, 0.5 * k * (k * v).sin() / q]
    };
    let one = |at: f64| {
        let v = y - at;
        let r = u * u + v * v;
        [0.5 * r.ln(), u / r, v / r]
    };
    let own = if u.hypot(y - p.y) < 1e-5 * b { [0.5 * (k * k / 2.0).ln(), 0.0, 0.0] } else { add(all(p.y), one(p.y), -1.0) };
    let rest = add(add(add(all(-p.y), one(-p.y), -1.0), one(2.0 * b - p.y), -1.0), own, -1.0);
    add(near, rest, 2.0 * p.half)
}

/// Solve `a x = b` for the rows of `a`, `b` being the last number of each.
fn solve(a: &mut [Vec<f64>]) -> Vec<f64> {
    let n = a.len();
    for c in 0..n {
        let best = (c..n).max_by(|i, j| a[*i][c].abs().total_cmp(&a[*j][c].abs())).unwrap_or(c);
        a.swap(c, best);
        let (done, left) = a.split_at_mut(c + 1);
        let row = &done[c];
        for r in left {
            let f = r[c] / row[c];
            r[c..].iter_mut().zip(&row[c..]).for_each(|(x, y)| *x -= f * y);
        }
    }
    let mut x = vec![0.0; n];
    for c in (0..n).rev() {
        let known: f64 = (c + 1..n).map(|k| a[c][k] * x[k]).sum();
        x[c] = (a[c][n] - known) / a[c][c];
    }
    x
}

/// The charge on one track at 1 V, over e0: its capacitance.
fn capacitance(pieces: &[Piece], odd: bool, top: Option<f64>) -> f64 {
    let sign = if odd { -1.0 } else { 1.0 };
    let mut rows: Vec<Vec<f64>> = pieces.iter().enumerate().map(|(i, p)| {
        let of = |(j, q): (usize, &Piece)| {
            let g = add(potential(q, p.x, p.y, top), potential(&Piece { x: -q.x, ..*q }, p.x, p.y, top), sign);
            let g = g.map(|v| v / (2.0 * PI));
            match p.below {
                None => g[0],
                // What goes into a face comes out of it.
                Some(below) => (below - p.above) * g[if p.flat { 2 } else { 1 }] + if i == j { (below + p.above) / 2.0 } else { 0.0 },
            }
        };
        pieces.iter().enumerate().map(of).chain([if p.below.is_none() { 1.0 } else { 0.0 }]).collect()
    }).collect();
    let charge = solve(&mut rows);
    let half: f64 = pieces.iter().zip(&charge).filter(|(p, _)| p.below.is_none()).map(|(p, q)| p.above * q * 2.0 * p.half).sum();
    if odd { half } else { 2.0 * half }
}

/// `length` cut into `n`, finer toward its end, where charge crowds, or toward both ends.
fn cut(length: f64, n: usize, both: bool) -> impl Iterator<Item = (f64, f64)> {
    let at = move |i: usize| {
        let s = i as f64 / n as f64;
        length * if both { (1.0 - (PI * s).cos()) / 2.0 } else { (PI / 2.0 * s).sin() }
    };
    (0..n).map(move |i| ((at(i) + at(i + 1)) / 2.0, (at(i + 1) - at(i)) / 2.0))
}

/// Pieces from 0 out to `far`, each half as long again as the last.
fn outward(first: f64, far: f64) -> impl Iterator<Item = (f64, f64)> {
    std::iter::successors(Some((0.0, first)), |(x, d)| Some((x + d, d * 1.5))).take_while(move |(x, _)| *x < far).map(|(x, d)| (x + d / 2.0, d / 2.0))
}

impl Section {
    /// The copper, and with `faces` where one material meets another.
    fn pieces(&self, m: Mesh, faces: bool) -> Vec<Piece> {
        let s = self;
        let beside = s.top.or(s.mask).map_or(1.0, |x| x.1);
        let dk = |e: f64| if faces { e } else { 1.0 };
        let (y0, y1) = (s.h, s.h + s.t);
        let (xl, xr) = s.gap.map_or((0.0, s.w / 2.0), |g| (g / 2.0, g / 2.0 + s.w));
        let pair = s.gap.is_some();
        let across = if pair { 2 * m.0 } else { m.0 };
        let flat = |x: f64, y: f64, half: f64, below, above| Piece { x, y, half, flat: true, below, above };
        let wall = |x: f64, y: f64, half: f64, below, above| Piece { x, y, half, flat: false, below, above };
        let mut v: Vec<Piece> = cut(xr - xl, across, pair).flat_map(|(x, a)| [flat(xl + x, y0, a, None, dk(s.er)), flat(xl + x, y1, a, None, dk(beside))]).collect();
        let last = v.last().map_or(s.w, |p| 2.0 * p.half);
        for (y, a) in cut(s.t, m.1, true) {
            v.push(wall(xr, y0 + y, a, None, dk(beside)));
            v.extend(pair.then(|| wall(xl, y0 + y, a, None, dk(beside))));
        }
        if !faces {
            return v;
        }
        // A gap much wider than the plane is far needs more pieces to be as fine beside the track.
        let between = |x: f64| (m.0 as f64 * (x / (2.0 * s.h)).sqrt().clamp(1.0, 3.0)) as usize;
        let far = 15.0 * (s.top.map_or(s.h, |t| y1 + t.0) + s.w + s.t);
        if (s.er - beside).abs() > 1e-9 {
            v.extend(outward(last, far).map(|(x, a)| flat(xr + x, y0, a, Some(s.er), beside)));
            if pair {
                v.extend(cut(xl, between(xl), false).map(|(x, a)| flat(x, y0, a, Some(s.er), beside)));
            }
        }
        let (None, Some((c, em))) = (s.top, s.mask) else { return v };
        v.extend(cut(s.t, m.1, true).map(|(y, a)| wall(xr + c, y0 + c + y, a, Some(em), 1.0)));
        v.extend(outward(c.min(s.h) / 4.0, far).map(|(x, a)| flat(xr + c + x, y0 + c, a, Some(em), 1.0)));
        // Coating fills a gap that is narrower than twice its thickness.
        let inner = (xl - c).max(0.0);
        if inner > 0.0 {
            v.extend(cut(s.t, m.1, true).map(|(y, a)| wall(inner, y0 + c + y, a, Some(1.0), em)));
            v.extend(cut(inner, between(inner), false).map(|(x, a)| flat(x, y0 + c, a, Some(em), 1.0)));
        }
        v.extend(cut(xr + c - inner, across, inner > 0.0).map(|(x, a)| flat(inner + x, y1 + c, a, Some(em), 1.0)));
        v
    }

    /// The impedance, and the effective Dk: how many times more charge it holds than in air.
    fn solved(&self, m: Mesh) -> (f64, f64) {
        let (odd, top) = (self.gap.is_some(), self.top.map(|t| self.h + self.t + t.0));
        let c = |faces| capacitance(&self.pieces(m, faces), odd, top);
        let (air, real) = (c(false), c(true));
        (ETA0 / (air * real).sqrt() * if odd { 2.0 } else { 1.0 }, real / air)
    }

    /// The impedance in ohms: of the track, or with a gap the differential one of the pair.
    pub fn z(&self) -> f64 {
        self.line().0
    }

    /// The Dk of one material all round that would carry a signal as fast.
    pub fn effective_dk(&self) -> f64 {
        self.line().1
    }

    /// [`Self::solved`]. The window and the checks ask for the same few again and again, so they
    /// are remembered.
    fn line(&self) -> (f64, f64) {
        static KNOWN: LazyLock<Mutex<Known>> = LazyLock::new(Mutex::default);
        let (t, m) = (self.top.unwrap_or_default(), self.mask.unwrap_or_default());
        let key = [self.w, self.t, self.h, self.er, t.0, t.1, m.0, m.1, self.gap.unwrap_or(-1.0)].map(f64::to_bits);
        let known = || KNOWN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(line) = known().get(&key) {
            return *line;
        }
        let line = self.solved(MESH);
        let mut known = known();
        if known.len() > 20_000 {
            known.clear();
        }
        known.insert(key, line);
        line
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUILD: Section = Section { w: 0.24, t: 0.035, h: 0.14, er: 4.0, top: None, mask: None, gap: None };

    fn off(z: f64, want: f64) -> f64 {
        (z / want - 1.0).abs()
    }

    /// Cohn's exact striplines of no thickness, alone and in a pair: `30 pi / sqrt(er) K(k') / K(k)`,
    /// `k` being `tanh(pi w / 2b)`, times `coth(pi (w + s) / 2b)` for one track of a pair.
    #[test]
    fn thin_striplines_are_cohns_exact_ones() {
        let agm = |mut a: f64, mut g: f64| {
            for _ in 0..40 {
                (a, g) = ((a + g) / 2.0, (a * g).sqrt());
            }
            a
        };
        let exact = |k: f64| 30.0 * PI / 4.3f64.sqrt() * agm(1.0, (1.0 - k * k).sqrt()) / agm(1.0, k);
        for w in [0.05, 0.1, 0.2, 0.4, 0.8, 2.0] {
            let (line, k) = (Section { w, t: 1e-4, h: 0.2, er: 4.3, top: Some((0.2, 4.3)), ..BUILD }, (PI * w / 0.8).tanh());
            assert!(off(line.z(), exact(k)) < 0.004, "w {w}: {} vs {}", line.z(), exact(k));
            for s in [0.05, 0.15, 0.5] {
                let (z, want) = (Section { gap: Some(s), ..line }.z(), 2.0 * exact(k / (PI * (w + s) / 0.8).tanh()));
                assert!(off(z, want) < 0.006, "w {w}, gap {s}: {z} vs {want}");
            }
        }
    }

    /// Worked out another way, by finite differences on a grid of 5 um and finer, carried on to
    /// one of no size: thick copper, mask, pairs and a stripline off the middle.
    #[test]
    fn finite_differences_agree() {
        let (mask, gap) = (Some((0.02, 3.5)), Some(0.15));
        let top = Some((0.3, 4.6));
        let known = [
            (BUILD, 51.92), (Section { mask, ..BUILD }, 49.87),
            (Section { t: 0.07, mask: Some((0.03, 3.5)), ..BUILD }, 47.45),
            (Section { gap, ..BUILD }, 87.63),
            (Section { mask, gap, ..BUILD }, 82.58),
            (Section { mask, gap: Some(0.03), ..BUILD }, 48.12),
            (Section { top, ..BUILD }, 38.04),
            (Section { top, gap: Some(0.1), ..BUILD }, 59.34),
        ];
        for (s, want) in known {
            assert!(off(s.z(), want) < 0.007, "{s:?}: {} vs {want}", s.z());
        }
    }

    /// The accuracy the window states, over what boards are made of: half to 3 oz of copper, a
    /// plane from 0.075 to 1.5 mm away, bare, masked and between planes, alone and in pairs.
    #[test]
    fn a_finer_mesh_changes_it_by_less_than_one_percent() {
        for t in [0.0175, 0.035, 0.105] {
            for h in [0.075, 0.2, 1.5] {
                for (top, mask) in [(None, None), (None, Some((0.02, 3.5))), (Some((0.2, 4.6)), None)] {
                    for (w, gap) in [(0.1, None), (0.5, None), (0.1, Some(0.1)), (0.5, Some(0.2))] {
                        let s = Section { w, t, h, er: 4.2, top, mask, gap };
                        let fine = s.solved(Mesh(24, 14)).0;
                        assert!(off(s.z(), fine) < 0.01, "{s:?}: {} vs {fine}", s.z());
                    }
                }
            }
        }
    }

    #[test]
    fn a_far_plane_and_a_far_partner_change_nothing() {
        let alone = BUILD.z();
        for gap in [2.0, 5.0, 20.0] {
            let apart = Section { gap: Some(gap), ..BUILD }.z();
            assert!(off(apart, 2.0 * alone) < 0.01, "{gap}: {apart} vs twice {alone}");
        }
        let lidded = Section { top: Some((20.0, 1.0)), ..BUILD }.z();
        assert!(off(lidded, alone) < 0.01, "{lidded} vs {alone}");
    }
}
