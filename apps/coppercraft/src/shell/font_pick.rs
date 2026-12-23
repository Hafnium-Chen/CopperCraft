//! The board text font picker, as Altium's Font Type and Font rows: Stroke, or a bundled
//! TrueType family with Bold and Italic. Properties uses it for a selected text and for the
//! board's default font.

use coppercraft_model::pcb::TextFont;

pub(super) const STROKE_HOVER: &str = "Single-line vector font: thin, fast to plot, the fab default";

/// Draw the picker for `now` (one Font row, then Bold and Italic for TrueType). Returns the
/// font the user picked when it differs from `now`.
pub fn picker(ui: &mut egui::Ui, id: &str, now: &TextFont) -> Option<TextFont> {
    picker_as(ui, id, now, "Stroke", STROKE_HOVER)
}

/// [`picker`] with its own name and hover for [`TextFont::Stroke`]: a schematic calls it
/// "Default" (the sheet's own font on screen, stroke letters in PDF).
pub fn picker_as(ui: &mut egui::Ui, id: &str, now: &TextFont, stroke: &str, stroke_hover: &str) -> Option<TextFont> {
    picker_mixed(ui, id, now, stroke, stroke_hover, false)
}

/// A mixed selection has no common font until the user explicitly chooses one.
pub(super) fn picker_mixed(ui: &mut egui::Ui, id: &str, now: &TextFont, stroke: &str, stroke_hover: &str, mixed: bool) -> Option<TextFont> {
    let mut out = now.clone();
    let mut selected = false;
    let shown = if mixed { "Mixed" } else { match now {
        TextFont::Stroke => stroke,
        TextFont::StrokeAltium => "Stroke (Altium spacing)",
        TextFont::TrueType { family, .. } => family.as_str(),
    }};
    ui.horizontal(|ui| {
        ui.label("Font");
        egui::ComboBox::from_id_salt(id).selected_text(shown).show_ui(ui, |ui| {
            if ui.selectable_label(!mixed && now.is_default(), stroke).on_hover_text(stroke_hover).clicked() {
                out = TextFont::Stroke;
                selected = true;
            }
            // Board text only: a schematic's "Default" is not the Stroke font.
            if stroke == "Stroke" && ui.selectable_label(!mixed && now.altium_spacing(), "Stroke (Altium spacing)").on_hover_text("The Stroke font, one text height a character, as text imported from Altium").clicked() {
                out = TextFont::StrokeAltium;
                selected = true;
            }
            for f in coppercraft_gerber::ttf::FAMILIES {
                let on = !mixed && matches!(now, TextFont::TrueType { family, .. } if family.eq_ignore_ascii_case(f));
                if ui.selectable_label(on, f).on_hover_text("TrueType: filled letters, as the font draws them").clicked() {
                    let (bold, italic) = match now {
                        TextFont::TrueType { bold, italic, .. } if !mixed => (*bold && coppercraft_gerber::ttf::has_bold(f), *italic),
                        _ => (false, false),
                    };
                    out = TextFont::TrueType { family: f.to_string(), bold, italic };
                    selected = true;
                }
            }
        });
    });
    if (!mixed || selected) && let TextFont::TrueType { family, bold, italic } = &mut out {
        let can_bold = coppercraft_gerber::ttf::has_bold(family);
        ui.horizontal(|ui| {
            ui.add_enabled(can_bold, egui::Checkbox::new(bold, "Bold")).on_disabled_hover_text("This font has no bold face");
            ui.checkbox(italic, "Italic");
        });
    }
    ((mixed && selected) || out != *now).then_some(out)
}

/// The params `pcb.set_text` and `pcb.board.options` take for `f`, under `prefix` (`""` or
/// `"text_"`).
pub fn params(f: &TextFont, prefix: &str) -> serde_json::Map<String, serde_json::Value> {
    let mut m = serde_json::Map::new();
    match f {
        TextFont::Stroke => {
            m.insert(format!("{prefix}font"), "stroke".into());
        }
        TextFont::StrokeAltium => {
            m.insert(format!("{prefix}font"), f.label("stroke").into());
        }
        TextFont::TrueType { family, bold, italic } => {
            m.insert(format!("{prefix}font"), family.clone().into());
            m.insert(format!("{prefix}bold"), (*bold).into());
            m.insert(format!("{prefix}italic"), (*italic).into());
        }
    }
    m
}
