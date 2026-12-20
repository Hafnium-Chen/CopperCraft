//! Dev builds take their version from the build date and time (2026.12.20.1430);
//! scripts/bundle-macos.sh sets COPPERCRAFT_VERSION to the same form for the bundle.
fn main() {
    println!("cargo:rerun-if-env-changed=COPPERCRAFT_VERSION");
    // Without these the script would rerun on every build; with them it reruns only when the
    // app's own sources change, which recompiles the app anyway.
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var_os("COPPERCRAFT_VERSION").is_none() {
        let stamp = std::process::Command::new("date").arg("+%Y.%m.%d.%H%M").output().ok().and_then(|o| String::from_utf8(o.stdout).ok()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        println!("cargo:rustc-env=COPPERCRAFT_BUILD_TIME={}", stamp.unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string()));
    }
}
