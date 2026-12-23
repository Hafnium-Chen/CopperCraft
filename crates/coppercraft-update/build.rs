fn main() {
    println!("cargo:rerun-if-changed=src/updater.m");
    #[cfg(target_os = "macos")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        cc::Build::new()
            .file("src/updater.m")
            .flag("-fobjc-arc")
            .flag("-fblocks")
            .compile("coppercraft_update_bridge");
        println!("cargo:rustc-link-lib=framework=Foundation");
    }
}
