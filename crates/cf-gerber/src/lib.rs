//! Fabrication output from a [`Board`]: Gerber X2 (RS-274X) copper, mask, paste, legend and
//! profile layers, Excellon drill files and a Gerber job file.

mod collect;
mod drill;
pub mod font;
mod gbr;
#[cfg(test)]
mod tests;

use cf_geom::{Coord, mm};
use cf_model::pcb::Board;
use gbr::{Attr, Gerber, Prim};
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone)]
pub struct Options {
    /// File name stem; empty means the board name.
    pub stem: String,
    /// Solder mask opening growth per side. A board `SolderMaskExpansion` rule overrides it.
    pub mask_expansion: Coord,
    /// Paste opening growth per side. A board `PasteMaskExpansion` rule overrides it.
    pub paste_expansion: Coord,
    /// Line width of the board profile.
    pub profile_width: Coord,
}

impl Default for Options {
    fn default() -> Self {
        Options { stem: String::new(), mask_expansion: mm(0.05), paste_expansion: 0, profile_width: mm(0.1) }
    }
}

/// Write every output file into `dir` (created if missing) and return their paths.
pub fn export(board: &Board, dir: &Path, opts: &Options) -> Result<Vec<PathBuf>, Error> {
    std::fs::create_dir_all(dir)?;
    let mut paths = vec![];
    for (name, text) in render(board, opts) {
        let p = dir.join(name);
        std::fs::write(&p, text)?;
        paths.push(p);
    }
    Ok(paths)
}

fn layer_file(prims: &[(Prim, Attr)], attrs: &[String]) -> String {
    let mut g = Gerber::new();
    // Regions first: their clear-polarity holes must not erase tracks and pads drawn later.
    for (p, a) in prims.iter().filter(|p| matches!(p.0, Prim::Region(_))) {
        g.add(p, a);
    }
    for (p, a) in prims.iter().filter(|p| !matches!(p.0, Prim::Region(_))) {
        g.add(p, a);
    }
    g.finish(attrs)
}

fn plain(prims: &[Prim], func: Option<&'static str>) -> Vec<(Prim, Attr)> {
    prims.iter().map(|p| (p.clone(), Attr { func, ..Default::default() })).collect()
}

/// All output files as `(file name, contents)`, without touching the disk.
pub fn render(board: &Board, opts: &Options) -> Vec<(String, String)> {
    let stem = if opts.stem.is_empty() { board.name.clone() } else { opts.stem.clone() };
    let stem = if stem.is_empty() { "board".to_string() } else { stem };
    let c = collect::collect(board, opts);
    let n = c.copper.len();
    let mut files: Vec<(String, String, String, String)> = vec![]; // name, text, function, polarity
    for (i, prims) in c.copper.iter().enumerate() {
        let (suffix, side) = match i {
            0 => ("F_Cu".to_string(), "Top"),
            i if i == n - 1 => ("B_Cu".to_string(), "Bot"),
            i => (format!("In{i}_Cu"), "Inr"),
        };
        let function = format!("Copper,L{},{side}", i + 1);
        files.push((format!("{stem}-{suffix}.gbr"), layer_file(prims, &[format!("FileFunction,{function}"), "FilePolarity,Positive".into()]), function, "Positive".into()));
    }
    let sides = ["F", "B"];
    let words = ["Top", "Bot"];
    let push = |files: &mut Vec<_>, name: String, prims: &[Prim], function: String, pol: &str| {
        let func = function.starts_with("Profile").then_some("Profile");
        let text = layer_file(&plain(prims, func), &[format!("FileFunction,{function}"), format!("FilePolarity,{pol}")]);
        files.push((name, text, function, pol.to_string()));
    };
    for s in 0..2 {
        push(&mut files, format!("{stem}-{}_Mask.gbr", sides[s]), &c.mask[s], format!("Soldermask,{}", words[s]), "Negative");
        push(&mut files, format!("{stem}-{}_Paste.gbr", sides[s]), &c.paste[s], format!("Paste,{}", words[s]), "Positive");
        push(&mut files, format!("{stem}-{}_Silkscreen.gbr", sides[s]), &c.silk[s], format!("Legend,{}", words[s]), "Positive");
    }
    push(&mut files, format!("{stem}-Edge_Cuts.gbr"), &c.edge, "Profile,NP".into(), "Positive");

    let mut out: Vec<(String, String)> = files.iter().map(|f| (f.0.clone(), f.1.clone())).collect();
    let (pth, npth) = drill::files(&c.drills);
    out.push((format!("{stem}-PTH.drl"), pth));
    out.push((format!("{stem}-NPTH.drl"), npth));
    let job = job_file(board, &stem, &files, n);
    out.push((format!("{stem}-job.gbrjob"), job));
    out
}

fn job_file(board: &Board, stem: &str, files: &[(String, String, String, String)], copper: usize) -> String {
    let mut bbox = cf_geom::Rect::EMPTY;
    for e in board.outline.iter() {
        match e {
            cf_model::pcb::Edge::Line { a, b } => {
                bbox.add(*a);
                bbox.add(*b);
            }
            cf_model::pcb::Edge::Arc { arc } => bbox = bbox.union(arc.bbox()),
        }
    }
    let (w, h) = if bbox.is_empty() { (0.0, 0.0) } else { (cf_geom::to_mm(bbox.width()), cf_geom::to_mm(bbox.height())) };
    let thickness: Coord = board.stack.layers.iter().map(|l| l.thickness).sum();
    let mut list: Vec<serde_json::Value> = files
        .iter()
        .map(|f| serde_json::json!({"Path": f.0, "FileFunction": f.2.split(',').next().unwrap_or(""), "FilePolarity": f.3}))
        .collect();
    for (suffix, f) in [("PTH", "Plated,1,2,PTH,Drill"), ("NPTH", "NonPlated,1,2,NPTH,Drill")] {
        list.push(serde_json::json!({"Path": format!("{stem}-{suffix}.drl"), "FileFunction": f}));
    }
    let v = serde_json::json!({
        "Header": {"GenerationSoftware": {"Vendor": "Coppercraft", "Application": "Coppercraft", "Version": "0.1.0"}},
        "GeneralSpecs": {
            "ProjectId": {"Name": stem},
            "Size": {"X": w, "Y": h},
            "LayerNumber": copper,
            "BoardThickness": cf_geom::to_mm(thickness),
        },
        "FilesAttributes": list,
    });
    serde_json::to_string_pretty(&v).unwrap_or_default()
}
