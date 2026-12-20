//! Coppercraft: the desktop editor. Day 1 shell: menu bar, document tabs, Projects /
//! Properties / Messages panels, the Active Bar over the canvas, PCB layer tabs and a status bar.
//! Every menu item and shortcut dispatches a command id; the engine arrives on day 8.

mod shell;
mod splash;
mod view;

/// The app version: the build date and time, as 2026.12.20.1430 (`COPPERCRAFT_VERSION` from
/// scripts/bundle-macos.sh, or the time build.rs ran for a dev build).
pub fn version() -> &'static str {
    match option_env!("COPPERCRAFT_VERSION") {
        Some(v) => v,
        None => match option_env!("COPPERCRAFT_BUILD_TIME") {
            Some(v) => v,
            None => env!("CARGO_PKG_VERSION"),
        },
    }
}

fn main() -> eframe::Result {
    let splash = splash::enabled();
    let open = std::env::args_os().nth(1).map(Into::into);
    // Files from Finder arrive as Apple events, not arguments; the guard lives until the app quits.
    #[cfg(target_os = "macos")]
    let (_events, inbox) = fmv_macos_events::Registration::install();
    #[cfg(not(target_os = "macos"))]
    let inbox = ();
    eframe::run_native("CopperCraft", splash::native_options(splash), Box::new(move |cc| Ok(Box::new(splash::Boot::new(&cc.egui_ctx, open, splash, inbox)))))
}

#[cfg(test)]
mod version_tests {
    /// The version reads as a date and time: four dotted numbers, the year first.
    #[test]
    fn version_is_the_build_date_and_time() {
        let v = super::version();
        let parts: Vec<&str> = v.split('.').collect();
        assert_eq!(parts.len(), 4, "{v}");
        assert!(parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())), "{v}");
        assert!(parts[0].len() == 4 && parts[3].len() == 4, "{v}");
        assert_eq!(super::shell::home_version_line(), format!("Schematic capture and PCB design  ·  Version {v}"));
    }
}
