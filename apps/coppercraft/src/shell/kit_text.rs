//! The words the shared controls look up by id: "About CopperCraft" in the Mac app menu, Cut and
//! Copy in a text field's right-click menu, a panel's tooltips and screen reader names.
//!
//! The controls bring part of their English with them (`SHARED_ENGLISH`) and leave the rest to the
//! app; ours is in `ui/kit_text.json`. An id in neither shows as itself, `ui.window_about`.

use serde_json::{Map, Value};
use solidcraft_ui_text::{Catalog, SHARED_ENGLISH};
use std::sync::LazyLock;

const OURS: &str = include_str!("../../ui/kit_text.json");

/// Give the shared controls their words, before the first one is drawn. Again is a no-op.
pub fn install() {
    static ENGLISH: LazyLock<Catalog> = LazyLock::new(|| Catalog::new("en", "English", Box::leak(both().into_boxed_str())));
    static ALL: LazyLock<[&'static Catalog; 1]> = LazyLock::new(|| [&*ENGLISH]);
    solidcraft_ui_text::install(&*ALL);
}

/// The controls' own messages and ours, as one JSON object.
fn both() -> String {
    let read = |source| serde_json::from_str::<Map<String, Value>>(source).unwrap_or_default();
    let mut all = read(SHARED_ENGLISH);
    all.extend(read(OURS));
    Value::Object(all).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::{Shell, popout::fake};
    use solidcraft_ui_text::{format, tr_by_id};

    #[test]
    fn the_mac_app_menu_names_the_app() {
        Shell::new(&egui::Context::default(), None);
        let title = [("title", "CopperCraft")];
        assert_eq!(format("ui.window_about", &title), "About CopperCraft");
        assert_eq!(format("ui.window_hide", &title), "Hide CopperCraft");
    }

    #[test]
    fn every_id_reads_as_text() {
        install();
        let read = |source| serde_json::from_str::<Map<String, Value>>(source).expect("a JSON object");
        let (shared, ours) = (read(SHARED_ENGLISH), read(OURS));
        assert!(ours.keys().all(|id| !shared.contains_key(id)), "a message the controls bring themselves");
        for id in shared.keys().chain(ours.keys()) {
            assert!(!tr_by_id(id).is_empty() && tr_by_id(id) != id, "{id} has no text");
        }
    }

    /// What is drawn and what a screen reader hears, so an id a later version of the controls adds is found.
    #[test]
    fn the_window_shows_no_message_ids() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut shell = Shell::new(&ctx, None);
        let mut said = vec![];
        for _ in 0..3 {
            let mut out = ctx.run_ui(fake::main(vec![], false), |ui| shell.docks(ui, |_, _, _, _| {}));
            out.textures_delta.clear();
            said.extend(fake::text(&out.shapes).into_iter().map(|(text, _)| text));
            let nodes = out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default();
            said.extend(nodes.iter().flat_map(|(_, n)| [n.label(), n.description(), n.tooltip()]).flatten().map(str::to_string));
        }
        assert!(said.iter().any(|s| s == "Panel actions" || s == "Close panel"), "the panels' own controls are there: {said:?}");
        let ids: Vec<_> = said.iter().filter(|s| s.starts_with("ui.")).collect();
        assert!(ids.is_empty(), "{ids:?}");
    }
}
