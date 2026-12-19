//! Coppercraft: the desktop editor. Day 1 shell: menu bar, document tabs, Projects /
//! Properties / Messages panels, the Active Bar over the canvas, PCB layer tabs and a status bar.
//! Every menu item and shortcut dispatches a command id; the engine arrives on day 8.

mod shell;
mod splash;
mod view;

fn main() -> eframe::Result {
    let splash = splash::enabled();
    let open = std::env::args_os().nth(1).map(Into::into);
    // Files from Finder arrive as Apple events, not arguments; the guard lives until the app quits.
    #[cfg(target_os = "macos")]
    let (_events, inbox) = fmv_macos_events::Registration::install();
    #[cfg(not(target_os = "macos"))]
    let inbox = ();
    eframe::run_native("Coppercraft", splash::native_options(splash), Box::new(move |cc| Ok(Box::new(splash::Boot::new(&cc.egui_ctx, open, splash, inbox)))))
}
