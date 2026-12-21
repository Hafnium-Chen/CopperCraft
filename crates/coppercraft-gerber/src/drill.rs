//! Excellon drill files.

use coppercraft_geom::{Coord, Point};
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

/// Now, on this computer's clock and in its time zone: `2026-12-21T03:40:00+09:00`.
pub(crate) fn local_stamp() -> String {
    let ts = jiff::Timestamp::now();
    let off = i64::from(jiff::tz::TimeZone::system().to_offset(ts).seconds());
    let t = ts.as_second() + off;
    let (sign, a) = if off < 0 { ('-', -off) } else { ('+', off) };
    let day = t.rem_euclid(86400);
    format!("{}T{:02}:{:02}:{:02}{sign}{:02}:{:02}", coppercraft_model::frame::date_of(t), day / 3600, day % 3600 / 60, day % 60, a / 3600, a % 3600 / 60)
}

fn file(drills: &[&Drill], function: &str) -> String {
    let mut dias: Vec<Coord> = drills.iter().map(|d| d.dia).collect();
    dias.sort_unstable();
    dias.dedup();
    // The local date and time the file was written, with its UTC offset, as KiCad and Altium stamp theirs.
    let date = local_stamp();
    let mut s = format!("M48\n; DRILL file {{CopperCraft}} date {date}\n; FORMAT={{-:-/ absolute / metric / decimal}}\n");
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
                    // Routed form, as KiCad writes it: move, tool down, cut to the end, tool up, back to drilling.
                    let _ = writeln!(s, "G00X{}Y{}\nM15\nG01X{}Y{}\nM16\nG05", mm(a.x), mm(a.y), mm(b.x), mm(b.y));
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
