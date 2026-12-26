//! What apt knows about CopperCraft. Reading it needs no rights and no connection: the system's
//! updater fetches the lists and installs the package.

use crate::{Channel, State};

/// The source the package writes, and the copy that `packaging/linux/postinst` writes it from.
const SOURCE: &str = "/etc/apt/sources.list.d/coppercraft.sources";
const SHIPPED: &str = "/usr/share/coppercraft/apt.sources";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Known {
    /// The channel the source follows; None without a source.
    pub channel: Option<Channel>,
    pub state: State,
}

/// Whether this copy came as a package that brings the source.
pub fn packaged() -> bool {
    std::path::Path::new(SHIPPED).is_file() && std::env::current_exe().is_ok_and(|exe| exe.starts_with("/usr"))
}

pub fn followed() -> Option<Channel> {
    channel(&std::fs::read_to_string(SOURCE).ok()?)
}

pub fn look() -> Result<Known, String> {
    let (installed, candidate) = versions(&apt(&["policy", "coppercraft"])?).ok_or("the system does not know the package coppercraft")?;
    let state = if candidate == installed {
        State::Current
    } else {
        // The package's number is for apt. People know a version by the name of its release.
        let shown = apt(&["show", &format!("coppercraft={candidate}")])?;
        State::Offered(release(&shown).unwrap_or(candidate))
    };
    // When it last looked is not told: apt leaves no trace of an update that brought nothing new.
    Ok(Known { channel: followed(), state })
}

fn apt(arguments: &[&str]) -> Result<String, String> {
    let out = std::process::Command::new("apt-cache").args(arguments).env("LC_ALL", "C").output().map_err(|e| format!("apt-cache did not start: {e}"))?;
    if out.status.success() { Ok(String::from_utf8_lossy(&out.stdout).into_owned()) } else { Err("the system's package lists could not be read".into()) }
}

/// The channel a source file follows, unless it is switched off.
fn channel(source: &str) -> Option<Channel> {
    let field = |name: &str| source.lines().find_map(|l| l.split_once(':').filter(|(n, _)| n.eq_ignore_ascii_case(name))).map(|(_, v)| v.trim());
    if field("Enabled").is_some_and(|v| v.eq_ignore_ascii_case("no")) {
        return None;
    }
    // Packages from before 0.2 wrote raw/branch/main/apt/<channel>/, and a changed source still says so.
    Channel::from_id(field("Suites")?.trim_end_matches('/').rsplit('/').next()?)
}

/// The installed version and the one apt would install, from `apt-cache policy`.
fn versions(policy: &str) -> Option<(String, String)> {
    let field = |name: &str| policy.lines().find_map(|l| l.trim().strip_prefix(name)).map(str::trim).filter(|v| *v != "(none)").map(str::to_string);
    Some((field("Installed:")?, field("Candidate:")?))
}

/// The release a package belongs to, from where `scripts/ci/apt_repository.py` says its file is.
fn release(show: &str) -> Option<String> {
    let file = show.lines().find_map(|l| l.strip_prefix("Filename: "))?;
    let tag = file.split_once("releases/download/")?.1.split_once('/')?.0;
    Some(tag.trim_start_matches('v').trim_end_matches("-beta").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_source_names_the_channel() {
        let source = "# For the other channel, write staging or main in the Suites line.\nTypes: deb\nSuites: staging/\n";
        assert_eq!(channel(source), Some(Channel::Staging));
        assert_eq!(channel(&source.replace("staging/", "main/")), Some(Channel::Main));
        assert_eq!(channel(&source.replace("staging/", "raw/branch/main/apt/staging/")), Some(Channel::Staging));
        assert_eq!(channel(&format!("{source}Enabled: no\n")), None);
        assert_eq!(channel("Suites: noble\n"), None);
    }

    #[test]
    fn apt_tells_what_is_installed_and_what_it_offers() {
        let policy = "coppercraft:\n  Installed: 1.33.80\n  Candidate: 1.34.10\n  Version table:\n     1.34.10 500\n";
        assert_eq!(versions(policy), Some(("1.33.80".into(), "1.34.10".into())));
        assert_eq!(versions("coppercraft:\n  Installed: (none)\n  Candidate: 1.34.10\n"), None);
        assert_eq!(release("Package: coppercraft\nFilename: releases/download/v2026.12.24.3410-beta/a.deb\n").as_deref(), Some("2026.12.24.3410"));
        assert_eq!(release("Filename: releases/download/v0.1.3/a.deb\n").as_deref(), Some("0.1.3"));
        assert_eq!(release("Filename: pool/a.deb\n"), None);
    }
}
