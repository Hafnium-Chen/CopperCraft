//! A STEP model with its shape and nothing else. CAD programs write who drew it, on which
//! computer, from which file and under which names into the header, comments and labels. Here the
//! header is written new and a label is kept only when it is one of a fixed list of STEP's own
//! words, so what is left is geometry, units and colours.

use std::collections::HashSet;

/// STEP's own words: units, colours and the names every exporter writes. In lower case.
const WORDS: &[&str] = &[
    "", "none", "3d", "part", "detail", "assembly", "mechanical", "design", "part definition", "automotive_design", "automotive design", "config_control_design", "configuration controlled 3d designs of mechanical parts and assemblies",
    "core data for automotive mechanical design processes", "managed model based 3d engineering", "ap242_managed_model_based_3d_engineering_mim_lf", "international standard", "draft international standard",
    "distance_accuracy_value", "distance accuracy value", "confusion accuracy", "maximum model space aberration", "maximum tolerance", "inch", "inches", "millimetre", "millimeter", "metre", "meter", "centimetre", "centimeter",
    "micrometre", "foot", "mil", "degree", "degrees", "radian", "steradian", "curve font", "continuous", "red", "green", "blue", "yellow", "magenta", "cyan", "black", "white",
];

/// The kinds of record that a shape, its units, its colours and the usual product wrapping are made
/// of, in ISO 10303. A name outside this list could be anything, so a file with one is refused.
const RECORDS: &str = "
    ADVANCED_BREP_SHAPE_REPRESENTATION ADVANCED_FACE APPLICATION_CONTEXT APPLICATION_CONTEXT_ELEMENT APPLICATION_PROTOCOL_DEFINITION APPLIED_APPROVAL_ASSIGNMENT APPLIED_DATE_AND_TIME_ASSIGNMENT APPLIED_ORGANIZATION_ASSIGNMENT
    APPLIED_PERSON_AND_ORGANIZATION_ASSIGNMENT APPLIED_SECURITY_CLASSIFICATION_ASSIGNMENT APPROVAL APPROVAL_DATE_TIME APPROVAL_PERSON_ORGANIZATION APPROVAL_ROLE APPROVAL_STATUS AREA_MEASURE AREA_UNIT ASSEMBLY_COMPONENT_USAGE
    AXIS1_PLACEMENT AXIS2_PLACEMENT_2D AXIS2_PLACEMENT_3D BEZIER_CURVE BEZIER_SURFACE BLOCK BOUNDARY_CURVE BOUNDED_CURVE BOUNDED_PCURVE BOUNDED_SURFACE BOUNDED_SURFACE_CURVE BREP_WITH_VOIDS B_SPLINE_CURVE B_SPLINE_CURVE_WITH_KNOTS
    B_SPLINE_SURFACE B_SPLINE_SURFACE_WITH_KNOTS CALENDAR_DATE CAMERA_MODEL_D3 CARTESIAN_POINT CARTESIAN_TRANSFORMATION_OPERATOR CARTESIAN_TRANSFORMATION_OPERATOR_3D CC_DESIGN_APPROVAL CC_DESIGN_DATE_AND_TIME_ASSIGNMENT
    CC_DESIGN_PERSON_AND_ORGANIZATION_ASSIGNMENT CC_DESIGN_SECURITY_CLASSIFICATION CIRCLE CLOSED_SHELL COLOUR COLOUR_RGB COLOUR_SPECIFICATION COMPOSITE_CURVE COMPOSITE_CURVE_ON_SURFACE COMPOSITE_CURVE_SEGMENT
    COMPOUND_REPRESENTATION_ITEM COMPOUND_SHAPE_REPRESENTATION CONIC CONICAL_SURFACE CONNECTED_EDGE_SET CONNECTED_FACE_SET CONNECTED_FACE_SUB_SET CONTEXT_DEPENDENT_MEASURE CONTEXT_DEPENDENT_SHAPE_REPRESENTATION
    CONTEXT_DEPENDENT_UNIT CONVERSION_BASED_UNIT COORDINATED_UNIVERSAL_TIME_OFFSET COUNT_MEASURE CURVE CURVE_BOUNDED_SURFACE CURVE_STYLE CURVE_STYLE_FONT CURVE_STYLE_FONT_PATTERN CURVE_STYLE_RENDERING CYLINDRICAL_SURFACE
    DATE_AND_TIME DATE_TIME_ROLE DEFINITIONAL_REPRESENTATION DEGENERATE_PCURVE DEGENERATE_TOROIDAL_SURFACE DERIVED_UNIT DERIVED_UNIT_ELEMENT DESCRIPTIVE_MEASURE DESCRIPTIVE_REPRESENTATION_ITEM DESIGN_CONTEXT DIMENSIONAL_EXPONENTS
    DIRECTION DRAUGHTING_MODEL DRAUGHTING_PRE_DEFINED_COLOUR DRAUGHTING_PRE_DEFINED_CURVE_FONT EDGE EDGE_BASED_WIREFRAME_MODEL EDGE_BASED_WIREFRAME_SHAPE_REPRESENTATION EDGE_CURVE EDGE_LOOP ELEMENTARY_SURFACE ELLIPSE FACE
    FACETED_BREP FACETED_BREP_SHAPE_REPRESENTATION FACE_BASED_SURFACE_MODEL FACE_BOUND FACE_OUTER_BOUND FACE_SURFACE FILL_AREA_STYLE FILL_AREA_STYLE_COLOUR GENERAL_PROPERTY GENERAL_PROPERTY_ASSOCIATION
    GEOMETRICALLY_BOUNDED_SURFACE_SHAPE_REPRESENTATION GEOMETRICALLY_BOUNDED_WIREFRAME_SHAPE_REPRESENTATION GEOMETRIC_CURVE_SET GEOMETRIC_REPRESENTATION_CONTEXT GEOMETRIC_REPRESENTATION_ITEM GEOMETRIC_SET
    GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT GLOBAL_UNIT_ASSIGNED_CONTEXT HYPERBOLA INTERSECTION_CURVE INVISIBILITY ITEM_DEFINED_TRANSFORMATION LENGTH_MEASURE LENGTH_MEASURE_WITH_UNIT LENGTH_UNIT LINE LOCAL_TIME LOOP
    MANIFOLD_SOLID_BREP MANIFOLD_SURFACE_SHAPE_REPRESENTATION MAPPED_ITEM MASS_MEASURE MASS_MEASURE_WITH_UNIT MASS_UNIT MATERIAL_DESIGNATION MEASURE_REPRESENTATION_ITEM MEASURE_WITH_UNIT MECHANICAL_CONTEXT
    MECHANICAL_DESIGN_GEOMETRIC_PRESENTATION_REPRESENTATION MECHANICAL_DESIGN_PRESENTATION_AREA MECHANICAL_DESIGN_SHADED_PRESENTATION_AREA MECHANICAL_DESIGN_SHADED_PRESENTATION_REPRESENTATION NAMED_UNIT
    NEXT_ASSEMBLY_USAGE_OCCURRENCE NON_MANIFOLD_SURFACE_SHAPE_REPRESENTATION NUMERIC_MEASURE OFFSET_CURVE_2D OFFSET_CURVE_3D OFFSET_SURFACE OPEN_SHELL ORGANIZATION ORGANIZATION_ROLE ORIENTED_CLOSED_SHELL ORIENTED_EDGE
    ORIENTED_FACE ORIENTED_OPEN_SHELL OUTER_BOUNDARY_CURVE OVER_RIDING_STYLED_ITEM PARABOLA PARAMETER_VALUE PARAMETRIC_REPRESENTATION_CONTEXT PATH PCURVE PERSON PERSON_AND_ORGANIZATION PERSON_AND_ORGANIZATION_ROLE
    PIECEWISE_BEZIER_CURVE PIECEWISE_BEZIER_SURFACE PLACEMENT PLANAR_BOX PLANAR_EXTENT PLANE PLANE_ANGLE_MEASURE PLANE_ANGLE_MEASURE_WITH_UNIT PLANE_ANGLE_UNIT POINT POINT_ON_CURVE POINT_ON_SURFACE POINT_STYLE POLYLINE POLY_LOOP
    POSITIVE_LENGTH_MEASURE POSITIVE_RATIO_MEASURE PRESENTATION_AREA PRESENTATION_LAYER_ASSIGNMENT PRESENTATION_REPRESENTATION PRESENTATION_SIZE PRESENTATION_STYLE_ASSIGNMENT PRESENTATION_STYLE_BY_CONTEXT PRESENTATION_VIEW
    PRE_DEFINED_COLOUR PRE_DEFINED_CURVE_FONT PRE_DEFINED_MARKER PRE_DEFINED_POINT_MARKER_SYMBOL PRE_DEFINED_SURFACE_SIDE_STYLE PRODUCT PRODUCT_CATEGORY PRODUCT_CATEGORY_RELATIONSHIP PRODUCT_CONTEXT PRODUCT_DEFINITION
    PRODUCT_DEFINITION_CONTEXT PRODUCT_DEFINITION_CONTEXT_ASSOCIATION PRODUCT_DEFINITION_CONTEXT_ROLE PRODUCT_DEFINITION_FORMATION PRODUCT_DEFINITION_FORMATION_WITH_SPECIFIED_SOURCE PRODUCT_DEFINITION_RELATIONSHIP
    PRODUCT_DEFINITION_SHAPE PRODUCT_DEFINITION_USAGE PRODUCT_RELATED_PRODUCT_CATEGORY PRODUCT_TYPE PROPERTY_DEFINITION PROPERTY_DEFINITION_REPRESENTATION QUASI_UNIFORM_CURVE QUASI_UNIFORM_SURFACE RATIONAL_B_SPLINE_CURVE
    RATIONAL_B_SPLINE_SURFACE RATIO_MEASURE RATIO_UNIT RECTANGULAR_TRIMMED_SURFACE REPRESENTATION REPRESENTATION_CONTEXT REPRESENTATION_ITEM REPRESENTATION_MAP REPRESENTATION_REFERENCE REPRESENTATION_RELATIONSHIP
    REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION RIGHT_CIRCULAR_CONE RIGHT_CIRCULAR_CYLINDER SEAM_CURVE SEAM_EDGE SECURITY_CLASSIFICATION SECURITY_CLASSIFICATION_LEVEL SHAPE_ASPECT SHAPE_ASPECT_RELATIONSHIP
    SHAPE_DEFINITION_REPRESENTATION SHAPE_REPRESENTATION SHAPE_REPRESENTATION_RELATIONSHIP SHELL_BASED_SURFACE_MODEL SHELL_BASED_WIREFRAME_MODEL SHELL_BASED_WIREFRAME_SHAPE_REPRESENTATION SI_UNIT SOLID_ANGLE_MEASURE
    SOLID_ANGLE_UNIT SOLID_MODEL SPHERE SPHERICAL_SURFACE STYLED_ITEM SUBEDGE SUBFACE SURFACE SURFACE_CURVE SURFACE_OF_LINEAR_EXTRUSION SURFACE_OF_REVOLUTION SURFACE_SIDE_STYLE SURFACE_STYLE_BOUNDARY SURFACE_STYLE_CONTROL_GRID
    SURFACE_STYLE_FILL_AREA SURFACE_STYLE_PARAMETER_LINE SURFACE_STYLE_REFLECTANCE_AMBIENT SURFACE_STYLE_REFLECTANCE_AMBIENT_DIFFUSE SURFACE_STYLE_REFLECTANCE_AMBIENT_DIFFUSE_SPECULAR SURFACE_STYLE_RENDERING
    SURFACE_STYLE_RENDERING_WITH_PROPERTIES SURFACE_STYLE_SEGMENTATION_CURVE SURFACE_STYLE_SILHOUETTE SURFACE_STYLE_TRANSPARENT SURFACE_STYLE_USAGE SWEPT_SURFACE TIME_UNIT TOPOLOGICAL_REPRESENTATION_ITEM TOROIDAL_SURFACE TORUS
    TRIMMED_CURVE UNCERTAINTY_MEASURE_WITH_UNIT UNIFORM_CURVE UNIFORM_SURFACE VALUE_REPRESENTATION_ITEM VECTOR VERTEX VERTEX_LOOP VERTEX_POINT VIEW_VOLUME VOLUME_MEASURE VOLUME_UNIT
";

/// The values between dots that those records take.
const VALUES: &str = "
    AHEAD BEHIND BOTH BOUGHT CARTESIAN CENTI CENTRAL CIRCULAR_ARC COLOUR_SHADING CONICAL_SURF CONSTANT_SHADING CONTINUOUS CONT_SAME_GRADIENT CONT_SAME_GRADIENT_SAME_CURVATURE CUBIC_METRE CURVE_3D CYLINDRICAL_SURF DECA DECI
    DISCONTINUOUS DOT_SHADING ELLIPTIC_ARC EXACT F GENERALISED_CONE GIGA GRAM HECTO HYPERBOLIC_ARC KILO MADE MEGA METRE MICRO MILLI NANO NEGATIVE NORMAL_SHADING NOT_KNOWN PARABOLIC_ARC PARALLEL PARAMETER PCURVE_S1 PCURVE_S2 PICO
    PIECEWISE_BEZIER_KNOTS PLANE_SURF POLYLINE_FORM POSITIVE QUADRIC_SURF QUASI_UNIFORM_KNOTS RADIAN RULED_SURF SECOND SPHERICAL_SURF SQUARE_METRE STERADIAN SURF_OF_LINEAR_EXTRUSION SURF_OF_REVOLUTION T TOROIDAL_SURF U
    UNIFORM_KNOTS UNSPECIFIED
";

const SCHEMAS: &[&str] = &["AUTOMOTIVE_DESIGN", "CONFIG_CONTROL_DESIGN", "AP203_CONFIGURATION_CONTROLLED_3D_DESIGN_OF_MECHANICAL_PARTS_AND_ASSEMBLIES_MIM_LF", "AP214E3_2010", "AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF"];

/// The model in `bytes` with only its geometry, units and colours. The error says what to do.
pub fn clean(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let bad = |why: &str| format!("the STEP file cannot be cleaned for sharing: {why}; export it again from your CAD tool as STEP AP214");
    let statements = statements(bytes).ok_or_else(|| bad("a text or comment in it never ends"))?;
    let word = |s: &Statement| s.code.trim().to_ascii_uppercase();
    if statements.first().is_none_or(|s| word(s) != "ISO-10303-21") {
        return Err(bad("it does not start like one"));
    }
    let (records, values): (HashSet<_>, HashSet<_>) = (RECORDS.split_whitespace().collect(), VALUES.split_whitespace().collect());
    let (mut schema, mut data, mut section) = (None, None::<String>, String::new());
    for s in &statements[1..] {
        let w = word(s);
        if section.is_empty() {
            section = w.split('(').next().unwrap_or("").trim().to_string();
            if section == "DATA" && data.replace(String::new()).is_some() {
                return Err(bad("it has more than one DATA section"));
            }
            if section.starts_with("END-ISO") { break }
        } else if w == "ENDSEC" {
            section.clear();
        } else if section == "HEADER" && w.starts_with("FILE_SCHEMA") {
            schema = s.texts.iter().find_map(|t| known_schema(t));
        } else if section == "DATA" {
            record(s, &records, &values, data.get_or_insert_default()).map_err(|e| bad(&e))?;
        }
    }
    let data = data.filter(|d| !d.is_empty()).ok_or_else(|| bad("it holds no shape"))?;
    let schema = schema.unwrap_or_else(|| "AUTOMOTIVE_DESIGN".into());
    Ok(format!("ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION((''),'2;1');\nFILE_NAME('','',(''),(''),'','','');\nFILE_SCHEMA(('{schema}'));\nENDSEC;\nDATA;\n{data}ENDSEC;\nEND-ISO-10303-21;\n").into_bytes())
}

/// Write one record of the data section, made of known names only. Dates become one fixed date.
fn record(s: &Statement, records: &HashSet<&str>, values: &HashSet<&str>, out: &mut String) -> Result<(), String> {
    let (code, mut texts, mut i, mut date) = (s.code.trim(), s.texts.iter(), 0, "");
    let odd = || "it has records that are not standard STEP".to_string();
    let known = |name: &str, list: &HashSet<&str>| if list.contains(name) { Ok(()) } else { Err(format!("{name} is not a STEP name CopperCraft knows, and could be a private one")) };
    if !code.starts_with('#') { return Err(odd()) }
    while let Some(c) = code[i..].chars().next() {
        let run = |from: usize, ok: fn(char) -> bool| code[from..].find(|c| !ok(c)).map_or(code.len(), |n| from + n);
        let digits = |from| run(from, |c| c.is_ascii_digit());
        let start = i;
        if c.is_ascii_alphabetic() {
            i = run(i, |c| c.is_ascii_alphanumeric() || c == '_');
            known(&code[start..i], records)?;
            date = if ["CALENDAR_DATE", "LOCAL_TIME", "COORDINATED_UNIVERSAL_TIME_OFFSET"].contains(&&code[start..i]) { &code[start..i] } else { "" };
            out.push_str(&code[start..i]);
        } else if c == '.' && code[i + 1..].starts_with(|c: char| c.is_ascii_alphabetic()) {
            let end = run(i + 1, |c| c.is_ascii_alphanumeric() || c == '_');
            if !code[end..].starts_with('.') { return Err(odd()) }
            known(&code[i + 1..end], values)?;
            i = end + 1;
            out.push_str(if date.is_empty() { &code[start..i] } else { ".EXACT." });
        } else if c == '#' {
            i = digits(i + 1);
            if i == start + 1 { return Err(odd()) }
            out.push_str(&code[start..i]);
        } else if c.is_ascii_digit() || "+-.".contains(c) {
            i = digits(i + usize::from("+-".contains(c)));
            if code[i..].starts_with('.') { i = digits(i + 1) }
            if code[i..].starts_with(['e', 'E']) { i = digits(i + 1 + usize::from(code[i + 1..].starts_with(['+', '-']))) }
            let next = code[i..].trim_start().chars().next();
            if !code[start..i].contains(|c: char| c.is_ascii_digit()) || next.is_some_and(|c| c != ',' && c != ')') { return Err(odd()) }
            // The seconds are a real number, the year is the first of three.
            out.push_str(match date {
                "" => &code[start..i],
                "CALENDAR_DATE" => if out.ends_with("DATE(") { "2000" } else { "1" },
                "LOCAL_TIME" => if out.ends_with("(0,0,") { "0." } else { "0" },
                _ => "0",
            });
        } else if c == '\'' {
            let text = texts.next().map(String::as_str).unwrap_or("");
            out.push('\'');
            if WORDS.contains(&text.to_ascii_lowercase().as_str()) { out.push_str(text) }
            out.push('\'');
            i += 1;
        } else if "=(),*$".contains(c) || c.is_ascii_whitespace() {
            // Blanks say nothing in a date, and would hide which number is the year.
            if date.is_empty() || !c.is_ascii_whitespace() { out.push(c) }
            i += 1;
        } else {
            return Err(odd());
        }
    }
    out.push_str(";\n");
    Ok(())
}

/// The schema a header names, if it is a known one, with its object identifier when that is numbers.
fn known_schema(text: &str) -> Option<String> {
    let mut words = text.split_whitespace();
    let first = words.next()?;
    let name = SCHEMAS.iter().find(|s| s.eq_ignore_ascii_case(first))?;
    let id: Vec<&str> = words.collect();
    let numbers = id.len() > 2 && id[0] == "{" && id[id.len() - 1] == "}" && id[1..id.len() - 1].iter().all(|w| w.len() < 7 && w.bytes().all(|b| b.is_ascii_digit()));
    Some(if numbers { format!("{name} {}", id.join(" ")) } else { name.to_string() })
}

/// One statement: its text up to the `;`, with each string cut to a single `'`, and the strings.
struct Statement {
    code: String,
    texts: Vec<String>,
}

/// The file's statements without its comments, or None when a string or comment does not end.
fn statements(bytes: &[u8]) -> Option<Vec<Statement>> {
    let (mut out, mut now, mut i) = (vec![], Statement { code: String::new(), texts: vec![] }, 0);
    while i < bytes.len() {
        match bytes[i] {
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                i += 2 + bytes[i + 2..].windows(2).position(|w| w == b"*/")? + 2;
                continue;
            }
            b'\'' => {
                let mut text = vec![];
                loop {
                    i += 1;
                    match (*bytes.get(i)?, bytes.get(i + 1)) {
                        (b'\'', Some(b'\'')) => {
                            text.push(b'\'');
                            i += 1;
                        }
                        (b'\'', _) => break,
                        (c, _) => text.push(c),
                    }
                }
                now.code.push('\'');
                now.texts.push(String::from_utf8_lossy(&text).into_owned());
            }
            b';' => out.push(std::mem::replace(&mut now, Statement { code: String::new(), texts: vec![] })),
            c => now.code.push(char::from(c)),
        }
        i += 1;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOX: &str = include_str!("../../../../coppercraft-models/tests/box.step");

    #[test]
    fn a_model_keeps_its_shape_and_loses_every_word_of_its_own() {
        let secret = "SamsLaptop";
        let dirty = BOX
            .replace("'box.step'", "'C:\\\\Users\\\\Sam\\\\SamsLaptop.step'")
            .replace("('t')", "('SamsLaptop')")
            .replace("DATA;\n", "DATA;\n/* SamsLaptop; it''s 'here */\n#9001=PRODUCT('SamsLaptop','it''s; SamsLaptop',\n'SamsLaptop',());\n#9002=(CONVERSION_BASED_UNIT('INCH',#1)LENGTH_UNIT()NAMED_UNIT(#1));\n")
            + "SamsLaptop";
        let out = String::from_utf8(clean(dirty.as_bytes()).unwrap()).unwrap();
        assert!(!out.contains(secret) && !out.contains("Users"), "{out}");
        assert!(out.contains("#9001=PRODUCT('','',\n'',());") && out.contains("CONVERSION_BASED_UNIT('INCH',#1)"), "{out}");
        assert!(out.contains("FILE_SCHEMA(('AUTOMOTIVE_DESIGN { 1 0 10303 214 1 1 1 1 }'));"));
        assert_eq!(clean(out.as_bytes()).unwrap(), out.as_bytes(), "cleaning twice changes nothing");
        let (a, b) = (coppercraft_models::mesh_of_step(BOX.as_bytes()).unwrap(), coppercraft_models::mesh_of_step(&clean(BOX.as_bytes()).unwrap()).unwrap());
        assert_eq!((format!("{:?}", a.positions), a.triangles.len()), (format!("{:?}", b.positions), b.triangles.len()));
    }

    #[test]
    fn a_file_that_cannot_be_cleaned_is_refused() {
        for (text, why) in [
            ("", "does not start"),
            ("ISO-10303-21;\nHEADER;\nENDSEC;\nDATA;\nENDSEC;\nEND-ISO-10303-21;\n", "no shape"),
            ("ISO-10303-21;\nDATA;\n#1=PRODUCT('x);\nENDSEC;", "never ends"),
            ("ISO-10303-21;\nDATA;\n#1=ACME_SECRET(#2);\nENDSEC;", "ACME_SECRET is not"),
            ("ISO-10303-21;\nDATA;\n#1=(LENGTH_UNIT()ACME_SECRET());\nENDSEC;", "ACME_SECRET is not"),
            ("ISO-10303-21;\nDATA;\n#1=PLANE(.ACME_SECRET.);\nENDSEC;", "ACME_SECRET is not"),
            ("ISO-10303-21;\nDATA;\n#1=PLANE(1.T.);\nENDSEC;", "not standard"),
            ("ISO-10303-21;\nDATA;\n#1=!SAMS_OWN('x');\nENDSEC;", "not standard"),
            ("ISO-10303-21;\nDATA;\n#1=PLANE();\nENDSEC;\nDATA;\n#2=PLANE();\nENDSEC;", "more than one"),
        ] {
            let e = clean(text.as_bytes()).unwrap_err();
            assert!(e.contains(why) && e.contains("export it again"), "{e}");
        }
    }

    #[test]
    fn dates_are_written_as_one_fixed_date() {
        let text = "ISO-10303-21;\nDATA;\n#1=CALENDAR_DATE(2026,24,12);\n#2=LOCAL_TIME(17,45,3.5E1,#3);\n#3=COORDINATED_UNIVERSAL_TIME_OFFSET(10,30,.AHEAD.);\n#4=CARTESIAN_POINT('',(1.E-05,-2.,.5));\nENDSEC;";
        let out = String::from_utf8(clean(text.as_bytes()).unwrap()).unwrap();
        assert!(out.contains("#1=CALENDAR_DATE(2000,1,1);\n#2=LOCAL_TIME(0,0,0.,#3);\n#3=COORDINATED_UNIVERSAL_TIME_OFFSET(0,0,.EXACT.);\n#4=CARTESIAN_POINT('',(1.E-05,-2.,.5));"), "{out}");
    }
}
