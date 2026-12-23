//! Running a job: expand templates, generate, write loose files or a zip.

use crate::{Container, Error, Kind, OutJob, Output, Result, outputs};
use coppercraft_gerber::Options;
use coppercraft_geom::mm;
use coppercraft_model::Project;
use std::io::Write;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Default)]
pub struct OutputReport {
    pub container: String,
    pub output: String,
    /// The folder or zip file the files went to.
    pub path: PathBuf,
    /// File names, relative to the folder or inside the zip.
    pub files: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Report {
    pub outputs: Vec<OutputReport>,
}

impl Report {
    pub fn warnings(&self) -> impl Iterator<Item = &str> {
        self.outputs.iter().flat_map(|o| o.warnings.iter().map(|w| w.as_str()))
    }
}

/// The date as `DD/MM/YY` and the time as `HH:MM` (UTC), the way Altium's file headers write them.
pub(crate) fn now_parts() -> (String, String) {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let d = today();
    (format!("{}/{}/{}", &d[8..10], &d[5..7], &d[2..4]), format!("{:02}:{:02}", secs % 86400 / 3600, secs % 3600 / 60))
}

/// Today's date as `YYYY-MM-DD` on the user's clock (local time, as Altium dates its reports).
/// The system `date` knows the time zone; where it is missing the UTC date stands in. Asked once a
/// minute at most, as the app asks every frame.
pub fn today() -> String {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    static CACHE: Mutex<Option<(Instant, String)>> = Mutex::new(None);
    let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, d)) = c.as_ref().filter(|(at, _)| at.elapsed() < Duration::from_secs(60)) {
        return d.clone();
    }
    let local = std::process::Command::new("date").arg("+%Y-%m-%d").output().ok().filter(|o| o.status.success()).and_then(|o| String::from_utf8(o.stdout).ok()).map(|s| s.trim().to_string()).filter(|s| s.len() == 10 && s.as_bytes()[4] == b'-' && s.as_bytes()[7] == b'-');
    let d = local.unwrap_or_else(utc_today);
    *c = Some((Instant::now(), d.clone()));
    d
}

/// Today's date as `YYYY-MM-DD` (UTC).
fn utc_today() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    date_from_epoch_days((secs / 86400) as i64)
}

/// Format a calendar day relative to the Unix epoch as `YYYY-MM-DD`.
pub fn date_from_epoch_days(days: i64) -> String {
    let z = i128::from(days) + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i128::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

fn clean(s: &str) -> String {
    s.chars().map(|c| if c.is_alphanumeric() || "-_.".contains(c) { c } else { '_' }).collect()
}

struct Ctx<'a> {
    project: &'a str,
    board: &'a str,
    variant: &'a str,
    date: String,
}

impl Ctx<'_> {
    fn expand(&self, t: &str) -> String {
        t.replace("{project}", &clean(self.project)).replace("{board}", &clean(self.board)).replace("{variant}", &clean(self.variant)).replace("{date}", &self.date)
    }
}

/// What tells one board's (or panel's) output folders from another's: its name, when the project has
/// more than one, and its number too if another board has that name.
fn board_suffix(project: &Project, index: usize) -> Option<String> {
    if project.boards.len() < 2 {
        return None;
    }
    let name = clean(&project.boards[index].name);
    let shared = project.boards.iter().filter(|b| clean(&b.name).eq_ignore_ascii_case(&name)).count() > 1;
    Some(if shared || name.is_empty() { format!("{name}{}", index + 1) } else { name })
}

/// A relative path that stays under its root: `..`, roots and prefixes are dropped.
fn safe_rel(s: &str) -> PathBuf {
    Path::new(s).components().filter_map(|c| if let Component::Normal(p) = c { Some(p) } else { None }).collect()
}

fn file_name(template: &str, default: &str, ctx: &Ctx) -> String {
    let t = if template.is_empty() { default } else { template };
    let f = ctx.expand(t);
    safe_rel(&f).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| default.to_string())
}

fn gerber_files(board: &coppercraft_model::pcb::Board, s: &crate::GerberSettings, ext: &[&str], filter_layers: bool) -> Vec<(String, Vec<u8>)> {
    let opts = Options { stem: s.stem.clone(), mask_expansion: mm(s.mask_expansion_mm), paste_expansion: mm(s.paste_expansion_mm), profile_width: mm(s.profile_width_mm), mechanical: s.mechanical.clone(), absolute: s.absolute };
    coppercraft_gerber::render(board, &opts)
        .into_iter()
        .filter(|(name, _)| ext.iter().any(|e| name.ends_with(e)))
        .filter(|(name, _)| {
            if !filter_layers {
                return true;
            }
            let base = name.rsplit_once('.').map_or(name.as_str(), |x| x.0);
            let suffix = base.rsplit_once('-').map_or(base, |x| x.1);
            (s.layers.is_empty() || s.layers.iter().any(|l| l == suffix)) && !s.exclude.iter().any(|l| l == suffix)
        })
        .map(|(n, t)| (n, t.into_bytes()))
        .collect()
}

/// Makes the files of the outputs this crate cannot make itself (the check reports, which need
/// the engine's checks): `None` for a kind it does not make.
pub type Made<'a> = dyn Fn(&Kind) -> Option<Vec<(String, Vec<u8>)>> + 'a;

fn generate(out: &Output, project: &Project, board_index: Option<usize>, variant: Option<&str>, ctx: &Ctx, warnings: &mut Vec<String>, made: &Made) -> Result<Vec<(String, Vec<u8>)>> {
    let bi = board_index.unwrap_or(0);
    let board = &project.boards[bi];
    if matches!(out.kind, Kind::Gerber(_) | Kind::NcDrill(_) | Kind::GerberJob(_)) {
        coppercraft_gerber::check_vias(board).map_err(Error::Vias)?;
        warnings.extend(coppercraft_gerber::blind_warning(board).filter(|w| !warnings.contains(w)));
    }
    Ok(match &out.kind {
        Kind::Gerber(s) => gerber_files(board, s, &[".gbr"], true),
        Kind::NcDrill(s) => gerber_files(board, s, &[".drl"], false),
        Kind::GerberJob(s) => gerber_files(board, s, &[".gbrjob"], false),
        Kind::Bom(s) => vec![(file_name(&s.file, &format!("{{project}}-BOM.{}", s.format.extension()), ctx), outputs::bom(project, board_index.map(|_| &**board), variant, s, warnings)?)],
        Kind::PickAndPlace(s) => vec![(file_name(&s.file, "{project}-PnP.csv", ctx), outputs::pnp(project, board, variant, s, warnings).into_bytes())],
        Kind::Netlist(s) => vec![(file_name(&s.file, &format!("{{project}}-netlist.{}", s.format.extension()), ctx), outputs::netlist(project, s, warnings).into_bytes())],
        Kind::FabNotes(s) => {
            let files = coppercraft_gerber::render(board, &Options { stem: s.stem.clone(), ..Options::default() });
            vec![(file_name(&s.file, "readme.txt", ctx), crate::fabnotes::readme(board, &files).into_bytes())]
        }
        Kind::SchematicPdf(_) if project.sheets.is_empty() => {
            warnings.push("no schematic sheets, so no schematic PDF (add sheets with sch.sheet.add, or turn this output off)".into());
            vec![]
        }
        Kind::SchematicPdf(settings) => vec![(ctx.expand("{project}-Schematic.pdf"), crate::pdfs::schematic_variant(project, &ctx.date, settings.unwrap_or_default(), variant).map_err(Error::Pdf)?)],
        Kind::AssemblyPdf => vec![(ctx.expand("{project}-Assembly.pdf"), crate::pdfs::assembly(project, bi, variant, &ctx.date, warnings).map_err(Error::Pdf)?)],
        Kind::FabDrawingPdf => vec![(ctx.expand("{project}-Fab-Drawing.pdf"), crate::pdfs::fab_drawing(project, bi, &ctx.date).map_err(Error::Pdf)?)],
        Kind::Ipc2581 => vec![(ctx.expand("{project}-IPC-2581C.xml"), crate::ipc2581::write(project, bi, variant, &crate::ipc2581::now(), warnings).map_err(Error::Ipc2581)?.into_bytes())],
        Kind::Step => vec![(ctx.expand("{project}-3D.step"), crate::step::write(project, bi, variant, &crate::ipc2581::now(), warnings).map_err(Error::Step)?.into_bytes())],
        Kind::DrcReport | Kind::ErcReport | Kind::DesignCheck => match made(&out.kind) {
            Some(files) => files,
            None => return Err(Error::Soon(format!("{} (check reports are made by the outjob.run command)", out.kind.id()))),
        },
        Kind::Unsupported { type_name } => return Err(Error::Soon(type_name.clone())),
        k => return Err(Error::Soon(k.id().into())),
    })
}

type Generated<'a> = (&'a Output, Vec<(String, Vec<u8>)>, Vec<String>);

fn selected(c: &Container, o: &Output, only: Option<&str>) -> bool {
    o.enabled && only.is_none_or(|w| c.name.eq_ignore_ascii_case(w) || o.name.eq_ignore_ascii_case(w))
}

/// Run the job's enabled outputs for one board. `only` limits the run to the container or
/// output of that name. An enabled output that is not implemented yet fails with
/// [`Error::Soon`] before anything is written for it.
pub fn run(job: &OutJob, project: &Project, board_index: usize, out_root: &Path, only: Option<&str>) -> Result<Report> {
    run_with(job, project, board_index, out_root, only, &|_| None)
}

/// [`run`], with `made` making the check reports.
pub fn run_with(job: &OutJob, project: &Project, board_index: usize, out_root: &Path, only: Option<&str>, made: &Made) -> Result<Report> {
    // A project with no board yet still makes its schematic outputs (BOM, netlist, PDF, ERC) on a
    // blank board.
    let blank;
    let boardless = project.boards.is_empty() && board_index == 0;
    let project = if boardless {
        let mut p = project.clone();
        p.boards.push(coppercraft_model::pcb::Board { name: project.name.clone(), ..Default::default() }.into());
        blank = p;
        &blank
    } else {
        project
    };
    project.boards.get(board_index).ok_or(Error::NoBoard(board_index))?;
    // A panel's outputs cover every copy of its embedded boards.
    let flat = coppercraft_model::panel::flatten_project(project, board_index).map_err(Error::Panel)?;
    // Outputs made from another board (their data source) get that board, flattened once.
    let mut others: std::collections::HashMap<usize, Project> = Default::default();
    let whole = project;
    // Refuse before anything is written: an out-of-date pour would put wrong copper in the files.
    // With no board yet those outputs are skipped below, whatever board they name.
    for c in job.containers.iter().filter(|_| !boardless) {
        for o in c.outputs.iter().filter(|o| selected(c, o, only) && matches!(o.kind, Kind::Gerber(_) | Kind::Ipc2581)) {
            let bi = match o.source.as_deref().filter(|n| !n.is_empty()) {
                Some(n) => whole.boards.iter().position(|b| b.name == n).ok_or_else(|| Error::NoSource(o.name.clone(), n.into()))?,
                None => board_index,
            };
            if let Some(why) = coppercraft_pour::out_of_date(whole, bi) {
                return Err(Error::StalePours(why));
            }
        }
    }
    let project = &flat;
    let board = &project.boards[board_index];
    // A job that names no variant builds the project's active one.
    let variant = job.variant.as_deref().or(project.active_variant().map(|v| v.name.as_str()));
    let ctx = Ctx { project: &project.name, board: &board.name, variant: variant.unwrap_or(""), date: today() };
    let mut report = Report::default();
    for c in &job.containers {
        let chosen: Vec<&Output> = c.outputs.iter().filter(|o| selected(c, o, only)).collect();
        if chosen.is_empty() {
            continue;
        }
        let mut rel = safe_rel(&ctx.expand(&c.folder));
        if !c.folder.contains("{board}") && let Some(board) = board_suffix(whole, board_index) {
            match rel.file_name() {
                Some(last) => {
                    let mut name = last.to_os_string();
                    name.push(format!("-{board}"));
                    rel.set_file_name(name);
                }
                None => rel.push(board),
            }
        }
        let folder = out_root.join(rel);
        let mut generated: Vec<Generated> = vec![];
        for o in chosen {
            let mut warnings = vec![];
            // An output that names its own variant builds that one instead of the job's.
            let variant = o.variant.as_deref().or(variant);
            let ctx = Ctx { variant: variant.unwrap_or(""), date: ctx.date.clone(), ..ctx };
            if boardless && !matches!(o.kind, Kind::Bom(_) | Kind::Netlist(_) | Kind::SchematicPdf(_) | Kind::ErcReport) {
                generated.push((o, vec![], vec!["needs a board, and the project has none yet".into()]));
                continue;
            }
            let bi = match o.source.as_deref().filter(|n| o.kind.from_board() && !n.is_empty()) {
                Some(n) => whole.boards.iter().position(|b| b.name == n).ok_or_else(|| Error::NoSource(o.name.clone(), n.into()))?,
                None => board_index,
            };
            if bi != board_index && !others.contains_key(&bi) {
                others.insert(bi, coppercraft_model::panel::flatten_project(whole, bi).map_err(Error::Panel)?);
            }
            let from = if bi == board_index { project } else { &others[&bi] };
            let files = generate(o, from, (!boardless).then_some(bi), variant, &ctx, &mut warnings, made)?;
            generated.push((o, files, warnings));
        }
        let mut zip = None;
        let path = if c.zip {
            let mut p = folder.clone().into_os_string();
            p.push(".zip");
            let p = PathBuf::from(p);
            if let Some(parent) = p.parent() {
                std::fs::create_dir_all(parent)?;
            }
            zip = Some(zip::ZipWriter::new(std::fs::File::create(&p)?));
            p
        } else {
            if generated.iter().any(|g| !g.1.is_empty()) {
                std::fs::create_dir_all(&folder)?;
            }
            folder.clone()
        };
        let mut seen = std::collections::BTreeSet::new();
        for (o, files, mut warnings) in generated {
            let mut names = vec![];
            for (name, bytes) in files {
                if !seen.insert(name.clone()) {
                    warnings.push(format!("`{name}` was already written by an earlier output in `{}`", c.name));
                    continue;
                }
                match zip.as_mut() {
                    Some(z) => {
                        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
                        z.start_file(name.as_str(), opts)?;
                        z.write_all(&bytes)?;
                    }
                    None => std::fs::write(folder.join(&name), &bytes)?,
                }
                names.push(name);
            }
            report.outputs.push(OutputReport { container: c.name.clone(), output: o.name.clone(), path: path.clone(), files: names, warnings });
        }
        if let Some(z) = zip {
            z.finish()?;
        }
    }
    Ok(report)
}
