use std::time::Duration;

use serde::Serialize;

/// Why a device holds its Library locked, where it knows (spec: DK-4).
///
/// Kept beside the lock it explains and gone with it at the next unlock. Only
/// what the server itself can vouch for is a cause: a lock whose cause it
/// cannot tell is said with none, since a wrong reason told to whoever comes
/// back to the window is worse than no reason.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockCause {
    /// Nobody wanted the Library for `interval`, the idle interval the server
    /// was running with, so it locked itself.
    Idle {
        /// The idle interval that ran out.
        interval: Duration,
    },
}

/// Why the Library is locked, as a browser is told it: in the work answer
/// and, behind the explorer host, in its session answer (spec: DK-4).
///
/// Carries no key and nothing a key opens: a cause and a length of time.
#[derive(Serialize, Debug, PartialEq, Eq)]
pub struct LockDto {
    /// `idle`: the Library locked itself after the idle interval. The one
    /// cause there is today; a page reading a word it does not know says no
    /// reason rather than a guessed one.
    cause: &'static str,
    /// The idle interval that ran out, in whole seconds.
    ///
    /// Seconds rather than the minutes the interval is set in, so that the
    /// value is exact whatever it was set to; the page words it.
    idle_seconds: u64,
}

impl LockDto {
    /// The cause as the wire carries it.
    pub fn of(cause: LockCause) -> Self {
        match cause {
            LockCause::Idle { interval } => Self {
                cause: "idle",
                idle_seconds: interval.as_secs(),
            },
        }
    }
}
