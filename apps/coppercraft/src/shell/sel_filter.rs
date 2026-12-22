//! The Selection Filter the schematic and PCB Properties panels share: a row of buttons, one bit of
//! a `u16` per kind of object. Each editor keeps its own list of kinds and its own filter word.

use std::sync::atomic::{AtomicU16, Ordering::Relaxed};

/// Whether button `i` of filter `f` is on.
pub fn on(f: u16, i: usize) -> bool {
    f & (1 << i) != 0
}

/// A filter with all `n` buttons on.
pub const fn all(n: usize) -> u16 {
    ((1u32 << n) - 1) as u16
}

/// The "All" button and one button per kind of `objects`; clicking flips that bit of `filter`.
pub fn buttons(ui: &mut egui::Ui, objects: &[&str], filter: &AtomicU16) {
    buttons_for(ui, objects, filter, "Whether clicks and box selection pick");
}

/// The same buttons for another choice of kinds; each one's hover text is `tip` and its name.
pub fn buttons_for(ui: &mut egui::Ui, objects: &[&str], filter: &AtomicU16, tip: &str) {
    let every = all(objects.len());
    let f = filter.load(Relaxed);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
        if ui.selectable_label(f == every, "All").on_hover_text("Every kind on, or every kind off").clicked() {
            filter.store(if f == every { 0 } else { every }, Relaxed);
        }
        for (i, name) in objects.iter().enumerate() {
            if ui.selectable_label(on(f, i), *name).on_hover_text(format!("{tip} {}", name.to_lowercase())).clicked() {
                filter.fetch_xor(1 << i, Relaxed);
            }
        }
    });
}

/// Dev hook: turn the button called `name` (any case) off, or say which name was wrong.
pub fn turn_off(objects: &[&str], filter: &AtomicU16, name: &str) -> Result<(), String> {
    let i = objects.iter().position(|o| o.eq_ignore_ascii_case(name)).ok_or_else(|| format!("no Selection Filter button {name}"))?;
    filter.fetch_and(!(1 << i), Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_and_turn_off() {
        assert_eq!(all(12), 0xfff);
        let f = AtomicU16::new(all(3));
        turn_off(&["A", "B", "C"], &f, "b").unwrap();
        assert!(on(f.load(Relaxed), 0) && !on(f.load(Relaxed), 1) && on(f.load(Relaxed), 2));
        assert!(turn_off(&["A"], &f, "Z").is_err());
    }
}
