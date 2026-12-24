fn main() {
    println!("cargo:rerun-if-changed=src/updater.m");
    number();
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

/// A copy that updates itself must know which build it is, and on Windows whose signature to trust
/// (on a Mac the bundle says so). A packaging job that forgets either stops here.
fn number() {
    let var = |key: &str| {
        println!("cargo:rerun-if-env-changed={key}");
        std::env::var(key).ok().filter(|v| !v.is_empty())
    };
    let (channel, build, key) = (var("COPPERCRAFT_CHANNEL"), var("COPPERCRAFT_BUILD"), var("COPPERCRAFT_UPDATE_KEY"));
    if channel.is_none() {
        return;
    }
    let run = build.as_deref().and_then(|b| b.rsplit_once('.')?.1.parse::<u32>().ok());
    let run = run.expect("a build with COPPERCRAFT_CHANNEL also needs COPPERCRAFT_BUILD as YYYY.MM.DD.RUN");
    // As scripts/bundle-macos.sh numbers the Mac app, and so the feed.
    println!("cargo:rustc-env=COPPERCRAFT_BUILD_NUMBER={}.{}.{}", run / 10000 + 1, run / 100 % 100, run % 100);
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        assert!(key.is_some(), "a Windows build with COPPERCRAFT_CHANNEL also needs COPPERCRAFT_UPDATE_KEY, the public key of the feeds");
    }
}
