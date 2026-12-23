//! Place > Add Sheet From File and Device Sheet Symbol (choose the file, then click to place its
//! symbol), Design > Update Schematics in Sheet, and Reports > Port Cross Reference.

use super::super::Shell;
use serde_json::json;

impl Shell {
    /// Ask for the sheet file to place: any CopperCraft sheet or project, or for a device sheet
    /// one of the `.ccsch` files in the device sheet folders. None when cancelled or none exist.
    pub(in crate::shell) fn sheet_file_pick(&mut self, device: bool) -> Option<String> {
        let sheet = self.sheet_index()?;
        let mut dlg = crate::shell::dialog::FileDialog::new();
        if device {
            // The engine lists what the folders hold, and says where it looked when they are empty.
            let r = self.engine("sch.place.device_sheet_symbol", json!({"sheet": sheet}))?;
            let Some(first) = r["device_sheets"].get(0).and_then(|d| d["path"].as_str()).map(std::path::PathBuf::from) else {
                self.messages.push("Device Sheet Symbol: no device sheets found; put .ccsch files in a Device Sheets folder beside the project, or add folders in Preferences > Data Management > Device Sheets".into());
                return None;
            };
            dlg = dlg.set_title("Device sheet to place").add_filter("CopperCraft sheet", &["ccsch"]);
            if let Some(dir) = first.parent() {
                dlg = dlg.set_directory(dir);
            }
        } else {
            dlg = dlg.set_title("Sheet to add to this project").add_filter("CopperCraft sheet or project", &["ccsch", "ccprj"]);
            if let Some(dir) = self.session.path.as_deref().and_then(|p| p.parent()) {
                dlg = dlg.set_directory(dir);
            }
        }
        dlg.pick_file().map(|p| p.display().to_string())
    }

    /// Update Schematics in Sheet and Port Cross Reference Add/Remove on the active sheet.
    pub(in crate::shell) fn sheet_file_command(&mut self, command: &str) {
        let Some(sheet) = self.sheet_index() else { return };
        let Some(r) = self.engine(command, json!({"sheet": sheet})) else { return };
        let count = |k: &str| r[k].as_array().map_or(0, Vec::len);
        let msg = match command {
            "sch.design.update_schematics_in_sheet" => {
                let missing = r["missing"].as_array().map_or(String::new(), |m| m.iter().map(|x| format!("; could not read {}: {}", x["path"].as_str().unwrap_or(""), x["problem"].as_str().unwrap_or(""))).collect());
                let sum = |k: &str| r["updated"].as_array().map_or(0, |u| u.iter().filter_map(|x| x[k].as_array()).map(Vec::len).sum::<usize>());
                format!("Update Schematics in Sheet: {} device sheet(s) reloaded, {} object(s) added, {} removed{missing}", count("updated"), sum("added"), sum("removed"))
            }
            "reports.port_cross_reference.add_to_sheet" => format!("Port Cross Reference: shown beside {} port(s)", count("shown")),
            _ => "Port Cross Reference: hidden".into(),
        };
        self.messages.push(msg);
    }
}
