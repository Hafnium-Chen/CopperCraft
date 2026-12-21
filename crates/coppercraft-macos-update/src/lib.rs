//! Main-thread entry points for Sparkle in a packaged macOS app.
#![cfg(target_os = "macos")]

unsafe extern "C" {
    fn coppercraft_update_start() -> bool;
    fn coppercraft_update_check();
    fn coppercraft_update_set_dirty(dirty: bool);
}

/// Start the updater when an app bundle includes Sparkle and a feed.
pub fn start() -> bool {
    // The Objective-C bridge checks the main thread before calling Sparkle.
    unsafe { coppercraft_update_start() }
}

pub fn check() {
    // The bridge ignores calls off the main thread or before startup.
    unsafe { coppercraft_update_check() }
}

pub fn set_dirty(dirty: bool) {
    // Non-main-thread calls leave the native updater state untouched.
    unsafe { coppercraft_update_set_dirty(dirty) }
}
