//! ERC options of a project: Altium's connection matrix and the level each kind of violation is
//! reported at (Project Options, Error Reporting and Connection Matrix tabs).
//!
//! The matrix is stored in the project as the parameter `ErcMatrix` (17 rows joined by `|`) and
//! each level as `ErcLevel.<kind>`; a project with neither has Altium's defaults.

use coppercraft_model::sch::PinType;
use coppercraft_model::{Param, param};
use serde::Serialize;
use std::collections::BTreeMap;

/// How a violation is reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    NoReport,
    Warning,
    Error,
    Fatal,
}

impl Level {
    pub fn parse(s: &str) -> Option<Level> {
        match s.trim().to_ascii_lowercase().replace([' ', '_', '-'], "").as_str() {
            "noreport" | "none" | "n" => Some(Level::NoReport),
            "warning" | "w" => Some(Level::Warning),
            "error" | "e" => Some(Level::Error),
            "fatalerror" | "fatal" | "f" => Some(Level::Fatal),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Level::NoReport => "No Report",
            Level::Warning => "Warning",
            Level::Error => "Error",
            Level::Fatal => "Fatal Error",
        }
    }
    /// Severity in ERC output. No Report suppresses the violation.
    pub fn report_code(self) -> Option<&'static str> {
        match self {
            Level::NoReport => None,
            Level::Warning => Some("warning"),
            Level::Error => Some("error"),
            Level::Fatal => Some("fatal"),
        }
    }

    pub fn blocking(self) -> bool {
        matches!(self, Level::Error | Level::Fatal)
    }

    fn letter(self) -> char {
        match self {
            Level::NoReport => 'N',
            Level::Warning => 'W',
            Level::Error => 'E',
            Level::Fatal => 'F',
        }
    }
}

/// Size of Altium's connection matrix.
const ALTIUM_SLOTS: usize = 17;

/// Altium's matrix plus CopperCraft's Power Output pin, which is the last row and column.
pub const SLOTS: usize = ALTIUM_SLOTS + 1;

/// Altium's default connection matrix, as its documentation draws it (the "Connection Matrix"
/// tab of Project Options, <https://www.altium.com/documentation/altium-designer/project-options-connection-matrix>,
/// where the colours are the default levels: green No Report, yellow Warning, orange Error).
/// Rows and columns, in the documentation's order: Input Pin, IO Pin, Output Pin, Open Collector
/// Pin, Passive Pin, HiZ Pin, Open Emitter Pin, Power Pin, Input Port, Output Port, Bidirectional
/// Port, Unspecified Port, Input Sheet Entry, Output Sheet Entry, Bidirectional Sheet Entry,
/// Unspecified Sheet Entry, Unconnected. Only the pin slots are checked so far.
///
/// The last row and column, Power Output, are CopperCraft's: an output that may feed Power pins,
/// and clashes with another Output or Power Output.
pub const DEFAULT_MATRIX: [&str; SLOTS] = [
    "NNNNNNNNNNNWNNNWWN",
    "NNWNNNNWWWNWNWNWNW",
    "NWEENEEEENEWNEEWNE",
    "NNENNNWEENNWNENWNE",
    "NNNNNNNNNNNNNNNNNN",
    "NNENNNNEENNWNENWNE",
    "NNEWNNWEENNWNENWNE",
    "NWEENEENEEENNEENNN",
    "NWEENEEEENEWNEEWWE",
    "NWNNNNNENNEWNNEWNN",
    "NNENNNNEEENWNENWNE",
    "WWWWNWWNWWWNWWWNNW",
    "NNNNNNNNNNNWNNNWWN",
    "NWEENEEEENEWNEEWWE",
    "NNENNNNEEENWNENWWE",
    "WWWWNWWNWWWNWWWNWW",
    "WNNNNNNNWNNNWWWWNN",
    "NWEENEENENEWNEEWNE",
];

/// The matrix slot of a pin type.
pub fn slot(t: PinType) -> usize {
    match t {
        PinType::Input => 0,
        PinType::Io => 1,
        PinType::Output => 2,
        PinType::OpenCollector => 3,
        PinType::Passive => 4,
        PinType::HiZ => 5,
        PinType::OpenEmitter => 6,
        PinType::Power => 7,
        PinType::PowerOutput => ALTIUM_SLOTS,
    }
}

/// Every kind of violation the check reports: its id, its name in plain words and the level it has
/// unless one is set for it. `None`: the level comes from the connection matrix. A kind whose own
/// level is No Report is not checked until a level is set for it.
pub const KINDS: &[(&str, &str, Option<Level>)] = &[
    ("unannotated", "Part not numbered", Some(Level::Error)),
    ("duplicate_designator", "Two parts with the same designator", Some(Level::Error)),
    ("missing_unit", "Unit of a multi-part component not placed", Some(Level::Warning)),
    ("no_footprint", "Part with no footprint", Some(Level::Warning)),
    ("unconnected_pin", "Pin not connected to anything", Some(Level::Error)),
    ("single_pin_net", "Net with only one pin", Some(Level::Error)),
    ("undriven_input", "Inputs with nothing driving them", Some(Level::Error)),
    ("power_without_source", "Power pins with no source", Some(Level::Error)),
    ("output_conflict", "Outputs driving each other", None),
    ("pin_conflict", "Pin types that should not share a net", None),
    ("wire_through_pin", "Wire running across both ends of a part", Some(Level::Warning)),
    ("wire_over_pin", "Wire running over a pin without ending on it", Some(Level::Warning)),
    ("net_short", "One net with two names", Some(Level::Error)),
    ("corner_on_wire", "Wire corner on the side of another wire", Some(Level::Warning)),
    ("netlist", "Other net naming problems", Some(Level::Warning)),
    ("bus_width_mismatch", "Bus widths differ between sheet entry and port", Some(Level::Error)),
    ("sheet_entry_no_port", "Sheet entry with no matching port", Some(Level::Warning)),
    ("repeated_sheet", "Repeated sheet set up wrongly", Some(Level::Error)),
    ("harness_entry_unmatched", "Harness entry with no partner", Some(Level::Warning)),
    ("harness_type_mismatch", "Mixed harness types", Some(Level::Warning)),
    ("harness_dangling", "Harness connector left unconnected", Some(Level::Warning)),
    ("overlapping_text", "Text overlapping something", Some(Level::Warning)),
    ("overlapping_objects", "Objects overlapping", Some(Level::Warning)),
    ("outside_sheet", "Object outside the sheet border", Some(Level::Warning)),
    ("under_title_block", "Object under the title block", Some(Level::Warning)),
    ("duplicate_sub_parts", "One unit of a part placed twice", Some(Level::Error)),
    ("unconnected_wire", "Wire end on nothing", Some(Level::Warning)),
    ("floating_net_label", "Net label on nothing", Some(Level::Warning)),
    ("floating_power_object", "Power port on nothing", Some(Level::Warning)),
    ("floating_directive", "Directive on no net", Some(Level::Warning)),
    ("net_parameter_no_name", "Net parameter with no name", Some(Level::Warning)),
    ("net_parameter_no_value", "Net parameter with no value", Some(Level::Warning)),
    ("parameter_value_conflict", "Net parameter with two values", Some(Level::Warning)),
    ("diff_pair_missing_positive", "Differential pair with no positive net", Some(Level::Error)),
    ("diff_pair_missing_negative", "Differential pair with no negative net", Some(Level::Error)),
    ("diff_pair_polarity_inverted", "Differential pair wired the wrong way round", Some(Level::Warning)),
    ("diff_pair_multiple", "Net in two differential pairs", Some(Level::Error)),
    ("bus_range_syntax", "Bus range written wrongly", Some(Level::Warning)),
    ("bus_illegal_range", "Bus range with a negative index", Some(Level::Warning)),
    ("bus_ordering", "Bus ranges running opposite ways", Some(Level::Warning)),
    ("bus_index_out_of_range", "Bus index outside the bus range", Some(Level::Warning)),
    ("bus_wire_mismatch", "Wire ending on a bus", Some(Level::Warning)),
    ("missing_child_sheet", "Sheet symbol with no sheet", Some(Level::Error)),
    ("ambiguous_sheet_path", "Sheet symbol file fitting several sheets", Some(Level::Warning)),
    ("sheet_name_clash", "Sheet symbols with one name", Some(Level::Warning)),
    ("sheet_symbol_duplicate_entry", "Sheet entry repeated", Some(Level::Warning)),
    ("port_not_linked", "Port with no sheet entry above", Some(Level::Warning)),
    ("duplicate_ports", "Port repeated on a sheet", Some(Level::NoReport)),
    ("multiple_top_level", "More than one top sheet", Some(Level::Warning)),
    ("duplicate_project_files", "Two sheets stored as one file", Some(Level::Warning)),
    ("component_duplicate_pins", "Symbol with a pin number twice", Some(Level::Warning)),
    ("pin_visibility_mismatch", "Pin hidden on one unit only", Some(Level::Warning)),
    ("harness_missing_type", "Harness connector with no type", Some(Level::Warning)),
    ("harness_unknown_type", "Harness connector of an unknown type", Some(Level::Warning)),
    ("harness_conflicting_definition", "Harness type defined twice", Some(Level::Warning)),
    ("harness_on_wire", "Wire ending on a signal harness", Some(Level::Warning)),
    ("bus_on_harness", "Bus ending on a signal harness", Some(Level::Warning)),
    ("harness_on_bus", "Signal harness ending on a bus", Some(Level::Warning)),
    ("harness_invalid_connection", "Wire on a harness connector's exit", Some(Level::Warning)),
    ("harness_unconnected_entry", "Harness entry connected to nothing", Some(Level::Warning)),
    ("port_no_match", "Port name used once", Some(Level::Warning)),
    ("unconnected_object", "Port or sheet entry wired to nothing", None),
    ("connection_problem", "Port type against what shares its net", Some(Level::NoReport)),
    ("invalid_pin_mapping", "Pin with no pad on the footprint", Some(Level::Error)),
];

/// The matrix slot a name means: a pin type (`Input`, `IO`, `Open Collector`, `Power Output`...),
/// a port or sheet entry type (`Input Port`, `Unspecified Sheet Entry`) or `Unconnected`.
/// Spaces, case and `_ / -` do not matter.
pub fn slot_named(name: &str) -> Option<usize> {
    const NAMES: [&str; SLOTS] = ["input", "io", "output", "opencollector", "passive", "hiz", "openemitter", "power", "inputport", "outputport", "bidirectionalport", "unspecifiedport", "inputsheetentry", "outputsheetentry", "bidirectionalsheetentry", "unspecifiedsheetentry", "unconnected", "poweroutput"];
    let n = name.trim().to_ascii_lowercase().replace([' ', '_', '/', '-'], "");
    let n = match n.as_str() {
        "bidirectional" => "io",
        "powerout" => "poweroutput",
        n => n,
    };
    NAMES.iter().position(|x| *x == n)
}

pub const MATRIX_PARAM: &str = "ErcMatrix";
pub const LEVEL_PREFIX: &str = "ErcLevel.";

#[derive(Debug, Clone, PartialEq)]
pub struct ErcOptions {
    pub matrix: [[Level; SLOTS]; SLOTS],
    /// Levels set for a kind of violation; kinds not listed keep their own default.
    pub levels: BTreeMap<String, Level>,
}

impl Default for ErcOptions {
    fn default() -> Self {
        ErcOptions::from_rows(&DEFAULT_MATRIX.map(String::from)).unwrap_or_else(|| unreachable!("the default matrix is well formed"))
    }
}

impl ErcOptions {
    /// 18 rows, or Altium's 17 with Power Output at its defaults.
    fn from_rows(rows: &[String]) -> Option<ErcOptions> {
        let n = rows.len();
        if n != SLOTS && n != ALTIUM_SLOTS {
            return None;
        }
        let mut matrix = [[Level::NoReport; SLOTS]; SLOTS];
        for (i, row) in DEFAULT_MATRIX.iter().enumerate() {
            for (j, c) in row.chars().enumerate() {
                matrix[i][j] = Level::parse(&c.to_string())?;
            }
        }
        for (i, row) in rows.iter().enumerate() {
            if row.chars().count() != n {
                return None;
            }
            for (j, c) in row.chars().enumerate() {
                matrix[i][j] = Level::parse(&c.to_string())?;
            }
        }
        Some(ErcOptions { matrix, levels: BTreeMap::new() })
    }

    /// The options stored in a project's parameters (defaults for whatever is missing or unreadable).
    pub fn from_params(params: &[Param]) -> ErcOptions {
        let mut o = param(params, MATRIX_PARAM)
            .and_then(|m| ErcOptions::from_rows(&m.split('|').map(str::to_string).collect::<Vec<_>>()))
            .unwrap_or_default();
        for p in params {
            if let Some(kind) = p.name.strip_prefix(LEVEL_PREFIX)
                && let Some(l) = Level::parse(&p.value)
            {
                o.levels.insert(kind.to_string(), l);
            }
        }
        o
    }

    /// Writes the options into a project's parameters, leaving out what is at its default.
    pub fn store(&self, params: &mut Vec<Param>) {
        params.retain(|p| !p.name.eq_ignore_ascii_case(MATRIX_PARAM) && !p.name.to_ascii_lowercase().starts_with(&LEVEL_PREFIX.to_ascii_lowercase()));
        let mut rows: Vec<String> = self.matrix.iter().map(|r| r.iter().map(|l| l.letter()).collect()).collect();
        if rows.iter().map(String::as_str).ne(DEFAULT_MATRIX) {
            // With Power Output untouched, keep Altium's 17 x 17 form.
            let default = ErcOptions::default().matrix;
            if self.matrix[ALTIUM_SLOTS] == default[ALTIUM_SLOTS] {
                rows.truncate(ALTIUM_SLOTS);
                rows.iter_mut().for_each(|r| r.truncate(ALTIUM_SLOTS));
            }
            params.push(Param { name: MATRIX_PARAM.into(), value: rows.join("|") });
        }
        for (k, l) in &self.levels {
            params.push(Param { name: format!("{LEVEL_PREFIX}{k}"), value: l.name().into() });
        }
    }

    /// What two pin types on one net are reported as.
    pub fn pins(&self, a: PinType, b: PinType) -> Level {
        self.matrix[slot(a)][slot(b)]
    }

    /// Sets a matrix cell (both halves: the matrix stays symmetric).
    pub fn set_pins(&mut self, a: PinType, b: PinType, l: Level) {
        self.matrix[slot(a)][slot(b)] = l;
        self.matrix[slot(b)][slot(a)] = l;
    }

    /// Sets the cell of two matrix slots, as [`slot_named`] finds them.
    pub fn set_slots(&mut self, a: usize, b: usize, l: Level) {
        self.matrix[a][b] = l;
        self.matrix[b][a] = l;
    }

    /// The level a kind of violation is reported at: the one set for it, else `default`.
    pub fn level(&self, kind: &str, default: Level) -> Level {
        self.levels.get(kind).copied().unwrap_or(default)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_matrix_is_symmetric_and_altiums() {
        let o = ErcOptions::default();
        for i in 0..SLOTS {
            for j in 0..SLOTS {
                assert_eq!(o.matrix[i][j], o.matrix[j][i], "slot {i},{j}");
            }
        }
        assert_eq!(o.pins(PinType::Output, PinType::Output), Level::Error);
        assert_eq!(o.pins(PinType::Output, PinType::Power), Level::Error);
        assert_eq!(o.pins(PinType::PowerOutput, PinType::Power), Level::NoReport);
        assert_eq!(o.pins(PinType::PowerOutput, PinType::Output), Level::Error);
        assert_eq!(o.pins(PinType::PowerOutput, PinType::PowerOutput), Level::Error);
        assert_eq!(o.pins(PinType::Output, PinType::Io), Level::Warning);
        assert_eq!(o.pins(PinType::Input, PinType::Output), Level::NoReport);
        assert_eq!(o.pins(PinType::Passive, PinType::Output), Level::NoReport);
    }

    #[test]
    fn options_round_trip_through_project_parameters_and_defaults_store_nothing() {
        let mut params = vec![];
        ErcOptions::default().store(&mut params);
        assert!(params.is_empty());
        let mut o = ErcOptions::default();
        o.set_pins(PinType::Output, PinType::Power, Level::NoReport);
        o.levels.insert("unconnected_pin".into(), Level::Warning);
        o.store(&mut params);
        let back = ErcOptions::from_params(&params);
        assert_eq!(back, o);
        assert_eq!(back.pins(PinType::Power, PinType::Output), Level::NoReport);
        assert_eq!(back.level("unconnected_pin", Level::Error), Level::Warning);
        assert_eq!(back.level("single_pin_net", Level::Error), Level::Error);
        assert_eq!(params[0].value.split('|').count(), ALTIUM_SLOTS);
        o.set_pins(PinType::PowerOutput, PinType::Power, Level::Warning);
        o.store(&mut params);
        assert_eq!(ErcOptions::from_params(&params), o);
    }
}
