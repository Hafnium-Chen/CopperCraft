//! The board text font picker, as Altium's Font Type and Font rows: Stroke, or a bundled
//! TrueType family with Bold and Italic. Properties uses it for a selected text and for the
//! board's default font.

use coppercraft_model::pcb::TextFont;

/// Draw the picker for `now` (one Font row, then Bold and Italic for TrueType). Returns the
/// font the user picked when it differs from `now`.
pub fn picker(ui: &mut egui::Ui, id: &str, now: &TextFont) -> Option<TextFont> {
    picker_as(ui, id, now, "Stroke", "Single-line vector font: thin, fast to plot, the fab default")
}

/// [`picker`] with its own name and hover for [`TextFont::Stroke`]: a schematic calls it
/// "Default" (the sheet's own font on screen, stroke letters in PDF).
pub fn picker_as(ui: &mut egui::Ui, id: &str, now: &TextFont, stroke: &str, stroke_hover: &str) -> Option<TextFont> {
    let mut out = now.clone();
    let shown = match now {
        TextFont::Stroke => stroke,
        TextFont::TrueType { family, .. } => family.as_str(),
    };
    ui.horizontal(|ui| {
        ui.label("Font");
        egui::ComboBox::from_id_salt(id).selected_text(shown).show_ui(ui, |ui| {
            if ui.selectable_label(now.is_stroke(), stroke).on_hover_text(stroke_hover).clicked() {
                out = TextFont::Stroke;
            }
            for f in coppercraft_gerber::ttf::FAMILIES {
                let on = matches!(now, TextFont::TrueType { family, .. } if family.eq_ignore_ascii_case(f));
                if ui.selectable_label(on, f).on_hover_text("TrueType: filled letters, as the font draws them").clicked() {
                    let (bold, italic) = match now {
                        TextFont::TrueType { bold, italic, .. } => (*bold && coppercraft_gerber::ttf::has_bold(f), *italic),
                        TextFont::Stroke => (false, false),
                    };
                    out = TextFont::TrueType { family: f.to_string(), bold, italic };
                }
            }
        });
    });
    if let TextFont::TrueType { family, bold, italic } = &mut out {
        let can_bold = coppercraft_gerber::ttf::has_bold(family);
        ui.horizontal(|ui| {
            ui.add_enabled(can_bold, egui::Checkbox::new(bold, "Bold")).on_disabled_hover_text("This font has no bold face");
            ui.checkbox(italic, "Italic");
        });
    }
    (out != *now).then_some(out)
}

/// The params `pcb.set_text` and `pcb.board.options` take for `f`, under `prefix` (`""` or
/// `"text_"`).
pub fn params(f: &TextFont, prefix: &str) -> serde_json::Map<String, serde_json::Value> {
    let mut m = serde_json::Map::new();
    match f {
        TextFont::Stroke => {
            m.insert(format!("{prefix}font"), "stroke".into());
        }
        TextFont::TrueType { family, bold, italic } => {
            m.insert(format!("{prefix}font"), family.clone().into());
            m.insert(format!("{prefix}bold"), (*bold).into());
            m.insert(format!("{prefix}italic"), (*italic).into());
        }
    }
    m
}
