//! Check the Part: the pins and pads in one list to hold against the manufacturer's datasheet, and
//! the button that records that a person did (`library.verify`). See docs/verifying-parts.md.

use super::props::kind_name;
use super::*;
use crate::shell::dialog::{self, Part as Area, Popup, Size};
use crate::shell::prop_rows::{self as rows, Shown};
use coppercraft_engine::commands::choosefp;
use coppercraft_parts::Part;

/// What has been typed in the window.
#[derive(Clone, Default)]
pub(super) struct Check {
    by: String,
    notes: String,
    /// Why the last try was refused.
    refused: String,
}

/// The pin table: number, name, type and pad ("1.5 x 0.6 mm at -2.7, 1.9").
fn lines(part: &Part) -> Vec<[String; 4]> {
    let pad_of = |n: &str| match pad(part, n) {
        Some(p) => format!("{} x {} mm at {}, {}", mm_num(p.size.x), mm_num(p.size.y), mm_num(p.at.x), mm_num(p.at.y)),
        None => "No pad".into(),
    };
    part.pins().map(|p| [p.number.clone(), p.name.clone(), kind_name(p.electrical).into(), pad_of(&p.number)]).collect()
}

/// What is still missing before the part can be marked, if anything.
fn missing(part: &Part, check: &Check) -> Option<&'static str> {
    if part.datasheet.trim().is_empty() {
        Some("Paste the link to the datasheet first")
    } else if check.by.trim().is_empty() {
        Some("Say who checked it first")
    } else {
        None
    }
}

impl Shell {
    /// The window, while it is open.
    pub(super) fn pe_check(&mut self, ctx: &egui::Context, part: &Part) {
        let Some(mut check) = self.pn.pe.check.clone() else { return };
        let (mut mark, mut cancel) = (false, false);
        let title = format!("Check {}", part.id);
        let shown = Popup { id: "check_part", title: &title, subtitle: "", size: Size::Medium }.show(ctx, |ui, area| match area {
            Area::Body => {
                rows::note(ui, "Open the manufacturer's datasheet and compare every line with it: the pin numbers, names and types, then the pads with the recommended land pattern.");
                rows::row(ui, "Datasheet", "The link to the manufacturer's PDF", |ui| {
                    let link = part.datasheet.trim();
                    let width = ui.available_width() - if link.is_empty() { 0.0 } else { 60.0 };
                    if let Some(v) = rows::field(ui, "check.datasheet", width, Shown { value: &part.datasheet, hint: "Paste a link", unit: "" }) {
                        self.pe_run("part.set", json!({"datasheet": v}));
                    }
                    if !link.is_empty() {
                        ui.hyperlink_to("Open", link);
                    }
                });
                let (pins, pads) = choosefp::pairing(part.pins().map(|p| p.number.as_str()), &part.footprint);
                if let Some(text) = choosefp::mismatch_text(&pins, &pads) {
                    ui.colored_label(solidcraft_theme::Tokens::get().warning, text);
                }
                let height = (ui.available_height() - 90.0).max(80.0);
                egui::ScrollArea::vertical().max_height(height).auto_shrink([false, false]).show(ui, |ui| {
                    egui::Grid::new("pe_check").num_columns(4).striped(true).spacing(vec2(24.0, 6.0)).show(ui, |ui| {
                        for title in ["Pin", "Name", "Type", "Pad"] {
                            ui.weak(title);
                        }
                        ui.end_row();
                        for line in lines(part) {
                            for cell in line {
                                ui.label(cell);
                            }
                            ui.end_row();
                        }
                    });
                });
                for (label, hint, now) in [("Checked by", "Your name", &mut check.by), ("Notes", "Such as revision G, pages 4 and 31", &mut check.notes)] {
                    rows::row(ui, label, "", |ui| {
                        let id = egui::Id::unique(("pe_check", label));
                        let size = vec2(ui.available_width(), 34.0);
                        let focused = ui.memory(|m| m.has_focus(id));
                        ui.add_sized(size, rows::text_box(ui, now, hint, focused, false).id(id).desired_width(size.x - 20.0));
                    });
                }
            }
            Area::Buttons => {
                let wait = missing(part, &check);
                mark |= dialog::main_button(ui, "Mark verified", wait.is_none()).on_disabled_hover_text(wait.unwrap_or_default()).clicked();
                cancel |= dialog::button(ui, "Cancel").clicked();
            }
            Area::Status => {
                match missing(part, &check) {
                    None if !check.refused.is_empty() => dialog::problem(ui, &check.refused),
                    wait => drop(ui.add(egui::Label::new(wait.unwrap_or("This saves the part to the project's library too.")).truncate())),
                }
            }
        });
        let mut open = !shown.close && !cancel;
        // Enter does not mark it: saying a person checked the part takes a click.
        if mark {
            match self.pe_mark_verified(&part.id, &check) {
                Ok(()) => open = false,
                Err(why) => check.refused = why,
            }
        }
        self.pn.pe.check = open.then_some(check);
    }

    /// Save the part and record who checked it. Only the version on screen can be marked, so a
    /// save that did not happen stops here.
    fn pe_mark_verified(&mut self, id: &str, check: &Check) -> Result<(), String> {
        self.pe_command("part.save");
        if self.pn.fp_save.is_some() {
            return Err("Answer the question about the footprint first, then mark it again.".into());
        }
        let open = self.session.editing.iter().find(|p| p.id == id);
        let saved = self.session.library.get(id);
        if !open.zip(saved).is_some_and(|(a, b)| a.symbol == b.symbol && a.units == b.units && a.footprint == b.footprint) {
            return Err("The part is not saved yet, so it is not marked. Messages says why.".into());
        }
        let params = json!({"part": id, "by": check.by.trim(), "notes": check.notes.trim()});
        self.engine("library.verify", params).map(drop).ok_or_else(|| "Not marked. Messages says why.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_is_marked_only_with_a_datasheet_and_a_name_and_an_edit_clears_it() {
        let dir = std::env::temp_dir().join(format!("pe-check-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = Shell::new(&egui::Context::default(), None);
        s.engine_now("project.save", json!({"path": dir.join("check.ccprj")})).expect("saved");
        s.dispatch("app.new.library.schematic_library");
        s.dispatch("part.pin_editor.add");
        let now = |s: &Shell| s.pe_active().unwrap().0;
        let mut check = Check::default();
        assert!(missing(&now(&s), &check).is_some_and(|m| m.contains("datasheet")));
        s.pe_run("part.set", json!({"datasheet": "https://example.com/part.pdf"})).unwrap();
        assert!(missing(&now(&s), &check).is_some_and(|m| m.contains("who")));
        check.by = "Sam".into();
        assert_eq!(missing(&now(&s), &check), None);
        assert_eq!(lines(&now(&s))[0][2..], ["Passive".to_string(), "No pad".to_string()]);
        let id = now(&s).id;
        s.pe_mark_verified(&id, &check).unwrap();
        assert_eq!(now(&s).verified.map(|v| v.by).as_deref(), Some("Sam"), "the open part says so too");
        s.pe_run("part.pin.set", json!({"pin": "1", "name": "A"})).unwrap();
        assert!(now(&s).verified.is_none(), "a changed part has not been checked");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_pin_table_follows_a_pad_renamed_out_of_its_group() {
        let mut s = Shell::new(&egui::Context::default(), None);
        s.pe_open(json!({"part": "HDR-1x02-2.54", "as": "HDR"}));
        s.pe_run("part.pad.remove", json!({"pad": "2"})).unwrap();
        let id = s.pe_run("part.pad.add", json!({"name": "2", "at": ["9mm", 0], "size": ["2mm", "1mm"]})).unwrap()["id"].clone();
        for i in &mut s.session.editing[0].footprint.items {
            if let coppercraft_model::pcb::Kind::Pad(q) = &mut i.kind {
                q.name = "1".into();
            }
        }
        let pads = |s: &Shell| lines(&s.pe_active().unwrap().0).into_iter().map(|l| l[3].clone()).collect::<Vec<_>>();
        let before = pads(&s);
        assert_eq!(before[1], "No pad");
        s.pe_run("part.pad.set", json!({"pad": "1", "id": id, "name": "2"})).unwrap();
        assert_eq!(pads(&s), [before[0].clone(), "2 x 1 mm at 9, 0".into()]);
    }
}
