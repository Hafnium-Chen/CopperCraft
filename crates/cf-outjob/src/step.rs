//! STEP export of the assembled board (ISO 10303-21, AP214): the board's laminate with its
//! holes and slots, and every fitted component's body, each a solid of planar triangular faces (`MANIFOLD_SOLID_BREP`)
//! in colour. Millimetres, Z up, the board's bottom face at z = 0, as in the 3D view.
//!
//! Component bodies come from cf-3d, so they match the 3D view: a part's own 3D model is not
//! read yet and its body is built from the footprint's body outline, courtyard or pads.

use cf_3d::{Material, NoModels, Source, What};
use cf_model::Project;
use std::collections::HashMap;
use std::fmt::Write;

/// A real the way STEP writes it: always with a decimal point, never `-0`.
fn num(v: f64) -> String {
    let s = format!("{v:.6}");
    if s == "-0.000000" { "0.000000".into() } else { s }
}

/// A STEP string: ASCII only, quotes doubled.
fn text(s: &str) -> String {
    s.chars().map(|c| if c == '\'' { "''".to_string() } else if c.is_ascii() && !c.is_ascii_control() && c != '\\' { c.to_string() } else { "_".to_string() }).collect()
}

struct Data {
    out: String,
    n: usize,
}

impl Data {
    fn add(&mut self, entity: &str) -> usize {
        self.n += 1;
        let _ = writeln!(self.out, "#{}={entity};", self.n);
        self.n
    }
}

fn refs(ids: &[usize]) -> String {
    ids.iter().map(|i| format!("#{i}")).collect::<Vec<_>>().join(",")
}

/// A direction or length with enough digits that a long edge still lands on its end points.
fn fine(v: f64) -> String {
    let s = format!("{v:.12}");
    if s.starts_with("-0.000000000000") { "0.000000000000".into() } else { s }
}

type V = [f64; 3];

fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: V, b: V) -> V {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn len(a: V) -> f64 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

fn unit(a: V) -> V {
    let l = len(a);
    [a[0] / l, a[1] / l, a[2] / l]
}

/// One mesh as a solid: points welded by position, each triangle a planar `ADVANCED_FACE` whose
/// edges are shared with its neighbours. Planar faces and straight edges are what every CAD
/// reader takes (a bare `FACE` with no surface is not read by OpenCascade). Returns the
/// `MANIFOLD_SOLID_BREP`'s id, or none when the mesh has no faces.
fn solid_brep(d: &mut Data, name: &str, m: &cad_mesh::Mesh) -> Option<usize> {
    let mut welded: HashMap<[i64; 3], usize> = HashMap::new();
    let mut coords: Vec<V> = vec![];
    let mut corner: Vec<usize> = Vec::with_capacity(m.positions.len());
    for p in &m.positions {
        let key = [(p.x * 1e6).round() as i64, (p.y * 1e6).round() as i64, (p.z * 1e6).round() as i64];
        let i = *welded.entry(key).or_insert_with(|| {
            coords.push([key[0] as f64 / 1e6, key[1] as f64 / 1e6, key[2] as f64 / 1e6]);
            coords.len() - 1
        });
        corner.push(i);
    }
    let mut vertex: HashMap<usize, usize> = HashMap::new();
    let mut edge: HashMap<(usize, usize), usize> = HashMap::new();
    let mut faces = vec![];
    for t in &m.triangles {
        let c = [corner[t[0] as usize], corner[t[1] as usize], corner[t[2] as usize]];
        let (pa, pb, pc) = (coords[c[0]], coords[c[1]], coords[c[2]]);
        let n = cross(sub(pb, pa), sub(pc, pa));
        // Welding can collapse a sliver to a line or a point: a face needs an area.
        if c[0] == c[1] || c[1] == c[2] || c[0] == c[2] || len(n) < 1e-9 {
            continue;
        }
        let mut oriented = vec![];
        for k in 0..3 {
            let (a, b) = (c[k], c[(k + 1) % 3]);
            let key = (a.min(b), a.max(b));
            let id = match edge.get(&key) {
                Some(id) => *id,
                None => {
                    let mut vp = |d: &mut Data, i: usize| *vertex.entry(i).or_insert_with(|| {
                        let p = d.add(&format!("CARTESIAN_POINT('',({},{},{}))", num(coords[i][0]), num(coords[i][1]), num(coords[i][2])));
                        d.add(&format!("VERTEX_POINT('',#{p})"))
                    });
                    let (va, vb) = (vp(d, key.0), vp(d, key.1));
                    let (p0, p1) = (coords[key.0], coords[key.1]);
                    let dir = sub(p1, p0);
                    let origin = d.add(&format!("CARTESIAN_POINT('',({},{},{}))", num(p0[0]), num(p0[1]), num(p0[2])));
                    let u = unit(dir);
                    let dd = d.add(&format!("DIRECTION('',({},{},{}))", fine(u[0]), fine(u[1]), fine(u[2])));
                    let vec = d.add(&format!("VECTOR('',#{dd},{})", fine(len(dir))));
                    let line = d.add(&format!("LINE('',#{origin},#{vec})"));
                    let id = d.add(&format!("EDGE_CURVE('',#{va},#{vb},#{line},.T.)"));
                    edge.insert(key, id);
                    id
                }
            };
            oriented.push(d.add(&format!("ORIENTED_EDGE('',*,*,#{id},{})", if a < b { ".T." } else { ".F." })));
        }
        let l = d.add(&format!("EDGE_LOOP('',({}))", refs(&oriented)));
        let bound = d.add(&format!("FACE_OUTER_BOUND('',#{l},.T.)"));
        let nu = unit(n);
        let ru = unit(sub(pb, pa));
        let o = d.add(&format!("CARTESIAN_POINT('',({},{},{}))", num(pa[0]), num(pa[1]), num(pa[2])));
        let nd = d.add(&format!("DIRECTION('',({},{},{}))", fine(nu[0]), fine(nu[1]), fine(nu[2])));
        let rd = d.add(&format!("DIRECTION('',({},{},{}))", fine(ru[0]), fine(ru[1]), fine(ru[2])));
        let ax = d.add(&format!("AXIS2_PLACEMENT_3D('',#{o},#{nd},#{rd})"));
        let plane = d.add(&format!("PLANE('',#{ax})"));
        faces.push(d.add(&format!("ADVANCED_FACE('',(#{bound}),#{plane},.T.)")));
    }
    if faces.is_empty() {
        return None;
    }
    let shell = d.add(&format!("CLOSED_SHELL('',({}))", refs(&faces)));
    Some(d.add(&format!("MANIFOLD_SOLID_BREP('{}',#{shell})", text(name))))
}

/// Write the assembled board `bi` as a STEP file. `variant` decides which parts are fitted.
pub fn write(project: &Project, bi: usize, variant: Option<&str>, when: &str, warnings: &mut Vec<String>) -> Result<String, String> {
    let mut board = project.boards.get(bi).ok_or_else(|| format!("no board {bi}"))?.clone();
    let var = variant.and_then(|v| project.variants.iter().find(|x| x.name == v));
    if let (Some(v), None) = (variant, var) {
        warnings.push(format!("variant `{v}` is not in the project: building the base design"));
    }
    if let Some(v) = var {
        board.components.retain(|c| !v.not_fitted.contains(&c.designator));
    }
    if board.outline.is_empty() {
        return Err("the board has no outline, so there is no board body to export (draw a board shape first)".into());
    }
    let b3 = cf_3d::build(&board, &NoModels);

    let mut d = Data { out: String::new(), n: 0 };
    let mut solids: Vec<(usize, (u8, u8, u8))> = vec![];
    let mut board_body = false;
    let mut generated = 0;
    for p in &b3.pieces {
        let name = match p.what {
            // The laminate carries the holes and slots; the mask, copper and silk are
            // coatings thinner than a STEP viewer can show, and the plating is open tubes.
            What::Board(Material::Core) => "Board".to_string(),
            What::Board(_) => continue,
            What::Body(i) => b3.bodies[i].designator.clone(),
        };
        if let Some(id) = solid_brep(&mut d, &name, &p.mesh) {
            board_body |= matches!(p.what, What::Board(_));
            solids.push((id, (p.color.0, p.color.1, p.color.2)));
        }
    }
    for i in &b3.bodies {
        if matches!(i.source, Source::Generated { .. }) {
            generated += 1;
        }
    }
    if !board_body {
        return Err("the board outline encloses no area, so there is no board body to export".into());
    }
    if generated > 0 {
        warnings.push(format!("{generated} component bodies are built from their footprints (the parts' own 3D models are not exported yet)"));
    }

    // Colours: one style chain per distinct colour, a STYLED_ITEM per solid.
    let mut style_of: HashMap<(u8, u8, u8), usize> = HashMap::new();
    let mut styled = vec![];
    for (brep, rgb) in &solids {
        let psa = match style_of.get(rgb) {
            Some(s) => *s,
            None => {
                let c = d.add(&format!("COLOUR_RGB('',{},{},{})", num(f64::from(rgb.0) / 255.0), num(f64::from(rgb.1) / 255.0), num(f64::from(rgb.2) / 255.0)));
                let fac = d.add(&format!("FILL_AREA_STYLE_COLOUR('',#{c})"));
                let fas = d.add(&format!("FILL_AREA_STYLE('',(#{fac}))"));
                let sfa = d.add(&format!("SURFACE_STYLE_FILL_AREA(#{fas})"));
                let sss = d.add(&format!("SURFACE_SIDE_STYLE('',(#{sfa}))"));
                let ssu = d.add(&format!("SURFACE_STYLE_USAGE(.BOTH.,#{sss})"));
                let psa = d.add(&format!("PRESENTATION_STYLE_ASSIGNMENT((#{ssu}))"));
                style_of.insert(*rgb, psa);
                psa
            }
        };
        styled.push(d.add(&format!("STYLED_ITEM('',(#{psa}),#{brep})")));
    }

    // The product and the representation that holds every solid.
    let app = d.add("APPLICATION_CONTEXT('automotive design')");
    d.add(&format!("APPLICATION_PROTOCOL_DEFINITION('international standard','automotive_design',2000,#{app})"));
    let mech = d.add(&format!("MECHANICAL_CONTEXT('none',#{app},'mechanical')"));
    let name = if project.name.is_empty() { board.name.as_str() } else { project.name.as_str() };
    let product = d.add(&format!("PRODUCT('{0}','{0}','',(#{mech}))", text(name)));
    d.add(&format!("PRODUCT_RELATED_PRODUCT_CATEGORY('part','',(#{product}))"));
    let formation = d.add(&format!("PRODUCT_DEFINITION_FORMATION_WITH_SPECIFIED_SOURCE('','',#{product},.NOT_KNOWN.)"));
    let pdc = d.add(&format!("PRODUCT_DEFINITION_CONTEXT('part definition',#{app},'design')"));
    let pd = d.add(&format!("PRODUCT_DEFINITION('design','',#{formation},#{pdc})"));
    let pds = d.add(&format!("PRODUCT_DEFINITION_SHAPE('','',#{pd})"));
    let len = d.add("(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.))");
    let ang = d.add("(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.))");
    let sol = d.add("(NAMED_UNIT(*)SI_UNIT($,.STERADIAN.)SOLID_ANGLE_UNIT())");
    let unc = d.add(&format!("UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-05),#{len},'distance_accuracy_value','')"));
    let ctx = d.add(&format!("(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#{unc}))GLOBAL_UNIT_ASSIGNED_CONTEXT((#{len},#{ang},#{sol}))REPRESENTATION_CONTEXT('','3D'))"));
    let origin = d.add("CARTESIAN_POINT('',(0.,0.,0.))");
    let z = d.add("DIRECTION('',(0.,0.,1.))");
    let x = d.add("DIRECTION('',(1.,0.,0.))");
    let axis = d.add(&format!("AXIS2_PLACEMENT_3D('',#{origin},#{z},#{x})"));
    let mut items = vec![axis];
    items.extend(solids.iter().map(|s| s.0));
    let rep = d.add(&format!("ADVANCED_BREP_SHAPE_REPRESENTATION('',({}),#{ctx})", refs(&items)));
    d.add(&format!("SHAPE_DEFINITION_REPRESENTATION(#{pds},#{rep})"));
    d.add(&format!("MECHANICAL_DESIGN_GEOMETRIC_PRESENTATION_REPRESENTATION('',({}),#{ctx})", refs(&styled)));

    let file = format!("{}.step", text(name));
    Ok(format!(
        "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('CopperCraft assembled board: laminate and component bodies as solid B-reps'),'2;1');\nFILE_NAME('{file}','{}',('CopperCraft'),(''),'CopperCraft','CopperCraft','');\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN {{ 1 0 10303 214 1 1 1 1 }}'));\nENDSEC;\nDATA;\n{}ENDSEC;\nEND-ISO-10303-21;\n",
        text(when),
        d.out
    ))
}
