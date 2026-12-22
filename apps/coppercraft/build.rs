//! Give local builds a date version and a separate clock time. Packaging supplies both in CI.
fn main() {
    for key in ["COPPERCRAFT_VERSION", "COPPERCRAFT_BUILD_TIME"] {
        println!("cargo:rerun-if-env-changed={key}");
    }
    // A fresh timestamp belongs to a recompiled app, not an unchanged Cargo invocation.
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-changed=build.rs");

    let needs_date = std::env::var_os("COPPERCRAFT_VERSION").is_none();
    let needs_time = std::env::var_os("COPPERCRAFT_BUILD_TIME").is_none();
    if !needs_date && !needs_time {
        return;
    }
    let stamp = std::process::Command::new("date").arg("+%Y.%m.%d %H%M").output().ok()
        .filter(|out| out.status.success())
        .and_then(|out| String::from_utf8(out.stdout).ok());
    if let Some((date, time)) = stamp.as_deref().map(str::trim).and_then(|stamp| stamp.split_once(' ')) {
        if needs_date {
            println!("cargo:rustc-env=COPPERCRAFT_VERSION={date}");
        }
        if needs_time {
            println!("cargo:rustc-env=COPPERCRAFT_BUILD_TIME={time}");
        }
    }
}
