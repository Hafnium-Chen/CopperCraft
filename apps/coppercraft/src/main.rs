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

/// Human-readable build timestamp for the Home page, splash and About dialog.
pub fn version_label() -> String {
    format_version(version())
}

fn format_version(version: &str) -> String {
    let parts: Vec<_> = version.split('.').collect();
    let ([year, month, day, time] | [year, month, day, time, _]) = parts.as_slice() else {
        return version.to_string();
    };
    if [(*year, 4), (*month, 2), (*day, 2), (*time, 4)].iter().any(|(part, len)| {
        part.len() != *len || !part.bytes().all(|b| b.is_ascii_digit())
    }) || parts.get(4).is_some_and(|run| run.is_empty() || !run.bytes().all(|b| b.is_ascii_digit())) {
        return version.to_string();
    }
    let (hour, minute) = time.split_at(2);
    format!("{year}.{month}.{day} {hour}:{minute}")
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
    #[test]
    fn version_label_formats_dev_and_beta_timestamps() {
        use super::format_version;
        assert_eq!(format_version("2026.12.22.0859"), "2026.12.22 08:59");
        assert_eq!(format_version("2026.12.22.0859.2504"), "2026.12.22 08:59");
        assert_eq!(format_version("0.1.0"), "0.1.0");
        assert_eq!(format_version("2026.12.22.bad!"), "2026.12.22.bad!");
        assert_eq!(super::shell::home_version_line(), format!("Schematic capture and PCB design  ·  Version {}", super::version_label()));
    }
}
