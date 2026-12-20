//! Excellon drill files.

use cf_geom::{Coord, Point};
use std::fmt::Write;

#[derive(Debug, Clone)]
pub struct Drill {
    pub at: Point,
    pub dia: Coord,
    /// End points of a routed slot; the hole is round when absent.
    pub slot: Option<(Point, Point)>,
    pub plated: bool,
}

/// Millimetres with up to six decimals, at least one.
fn mm(nm: Coord) -> String {
    let s = crate::gbr::mm6(nm);
    let t = s.trim_end_matches('0');
    if t.ends_with('.') { format!("{t}0") } else { t.to_string() }
}

fn file(drills: &[&Drill], function: &str) -> String {
    let mut dias: Vec<Coord> = drills.iter().map(|d| d.dia).collect();
    dias.sort_unstable();
    dias.dedup();
    let mut s = String::from("M48\n; DRILL file {CopperCraft} date unknown\n; FORMAT={-:-/ absolute / metric / decimal}\n");
    let _ = writeln!(s, "; #@! TF.FileFunction,{function}");
    // Absolute coordinates are a header setting (gerbonara and CAM tools read G90 there).
    s.push_str("FMAT,2\nMETRIC\nG90\n");
    for (i, d) in dias.iter().enumerate() {
        let _ = writeln!(s, "T{}C{}", i + 1, mm(*d));
    }
    s.push_str("%\nG05\n");
    for (i, dia) in dias.iter().enumerate() {
        let _ = writeln!(s, "T{}", i + 1);
        for d in drills.iter().filter(|d| d.dia == *dia) {
            match d.slot {
                None => {
                    let _ = writeln!(s, "X{}Y{}", mm(d.at.x), mm(d.at.y));
                }
                Some((a, b)) => {
                    let _ = writeln!(s, "X{}Y{}G85X{}Y{}", mm(a.x), mm(a.y), mm(b.x), mm(b.y));
                }
            }
        }
    }
    s.push_str("M30\n");
    s
}

/// The plated and non-plated files; every hole goes through all `copper` layers.
pub fn files(drills: &[Drill], copper: usize) -> (String, String) {
    let p: Vec<&Drill> = drills.iter().filter(|d| d.plated).collect();
    let n: Vec<&Drill> = drills.iter().filter(|d| !d.plated).collect();
    let n_cu = copper.max(2);
    (file(&p, &format!("Plated,1,{n_cu},PTH")), file(&n, &format!("NonPlated,1,{n_cu},NPTH")))
}
