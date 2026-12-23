//! Which builds an installed copy updates to, and how: through Sparkle in the packaged Mac app, and
//! with [`fetch`] on Windows. On Linux the system's own updater installs the package.

#[cfg(any(windows, test))]
mod feed;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{Installer, fetch, installed};

/// The builds a copy updates to. Each has its own signed feed in the public downloads repository.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    /// Every change, as soon as it lands.
    Staging,
    /// Releases only.
    Main,
}

impl Channel {
    pub const ALL: [Self; 2] = [Self::Staging, Self::Main];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Staging => "staging",
            Self::Main => "main",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.id() == id)
    }

    /// The only addresses an update is looked for at. `scripts/ci/beta_release.py` writes them.
    pub const fn feed(self) -> &'static str {
        match self {
            Self::Staging => "https://git.example.com/public/coppercraft-downloads/raw/branch/main/staging.xml",
            Self::Main => "https://git.example.com/public/coppercraft-downloads/raw/branch/main/main.xml",
        }
    }

    /// The channel the packaging job built this copy for; None for a development build, which never updates.
    pub fn built() -> Option<Self> {
        option_env!("COPPERCRAFT_CHANNEL").and_then(Self::from_id)
    }
}

/// The channel this copy follows, given the one chosen in Preferences; None when it does not update.
pub fn channel(chosen: Option<Channel>) -> Option<Channel> {
    Channel::built().map(|built| chosen.unwrap_or(built))
}

/// This copy's build number, which the feeds compare; None for a development build.
pub fn build() -> Option<&'static str> {
    option_env!("COPPERCRAFT_BUILD_NUMBER")
}

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::{CString, c_char};

    unsafe extern "C" {
        fn coppercraft_update_start(feed: *const c_char) -> bool;
        fn coppercraft_update_check();
    }

    /// Follow `channel`: check now, then every hour. False when this app carries no updater.
    pub fn start(channel: super::Channel) -> bool {
        let Ok(feed) = CString::new(channel.feed()) else { return false };
        // The bridge copies the address, and checks the main thread before calling Sparkle.
        unsafe { coppercraft_update_start(feed.as_ptr()) }
    }

    pub fn check() {
        // The bridge ignores calls off the main thread or before startup.
        unsafe { coppercraft_update_check() }
    }
}
#[cfg(target_os = "macos")]
pub use mac::{check, start};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_channel_is_one_of_two_https_feeds() {
        for c in Channel::ALL {
            assert_eq!(Channel::from_id(c.id()), Some(c));
            assert!(c.feed().starts_with("https://") && c.feed().ends_with(&format!("/{}.xml", c.id())));
        }
        assert_eq!(Channel::from_id("https://example.com/main.xml"), None);
    }

    #[test]
    fn a_development_build_never_updates() {
        assert_eq!((Channel::built(), channel(Some(Channel::Main)), build()), (None, None, None));
    }
}
