//! What Preferences > General shows about updates (#841), and per system who looks for them and
//! installs them. Dev: `COPPERCRAFT_UPDATES=<who>,<state>,<channel>,<version>` shows a state without
//! an update to have it: itself, system or never; unchecked, checking, current, ready, offered or
//! failed; staging or main; beta or release.

use super::Shell;
use coppercraft_update::{Channel, State};
use std::time::{Duration, SystemTime};

#[cfg_attr(target_os = "macos", path = "updates/mac.rs")]
#[cfg_attr(windows, path = "updates/windows.rs")]
#[cfg_attr(not(any(target_os = "macos", windows)), path = "updates/linux.rs")]
mod platform;

#[derive(Default)]
pub struct Updates {
    platform: platform::Platform,
    /// Shown in place of the real state, in tests and pictures.
    pub(super) forced: Option<View>,
}

/// Who installs updates of this copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Nobody, and why.
    Never(&'static str),
    /// CopperCraft, from the channel followed; `built` is the one it came from.
    Itself { built: Channel, followed: Channel },
    /// The system, from this channel, or from none when its software source is gone.
    System(Option<Channel>),
}

#[derive(Clone, Debug)]
pub struct View {
    pub kind: Kind,
    pub version: String,
    pub state: State,
    /// When a check last succeeded, if that is known.
    pub checked: Option<SystemTime>,
}

impl Shell {
    pub(super) fn update_view(&mut self) -> View {
        if let Some(view) = self.updates.forced.clone().or_else(|| forced(&std::env::var("COPPERCRAFT_UPDATES").ok()?)) {
            return view;
        }
        let kind = if Channel::built().is_none() { Kind::Never("This is a development build. It does not update itself.") } else { self.update_kind() };
        let (state, checked) = self.update_state();
        View { kind, version: crate::version_label(), state, checked }
    }
}

/// The view the dev setting names.
pub(super) fn forced(names: &str) -> Option<View> {
    let mut names = names.split(',');
    let (who, state, channel, beta) = (names.next()?, names.next()?, Channel::from_id(names.next()?)?, names.next()? == "beta");
    let newer = if channel == Channel::Staging { "2026.12.24.3412" } else { "0.1.3" };
    let (state, days) = match state {
        "unchecked" => (State::Unchecked, None),
        "checking" => (State::Checking, Some(0)),
        "current" => (State::Current, Some(0)),
        "ready" => (State::Ready(newer.into()), Some(0)),
        "offered" => (State::Offered(newer.into()), Some(0)),
        "failed" => (State::Failed("no connection".into()), Some(1)),
        _ => return None,
    };
    let kind = match who {
        "itself" => Kind::Itself { built: channel, followed: channel },
        "system" => Kind::System(Some(channel)),
        "system-no-source" => Kind::System(None),
        "never" => Kind::Never("This is a development build. It does not update itself."),
        _ => return None,
    };
    let checked = days.filter(|_| !who.starts_with("system")).map(|d| SystemTime::now() - Duration::from_secs(d * 86400));
    Some(View { kind, version: if beta { "2026.12.24.3410" } else { "0.1.2" }.into(), state, checked })
}
