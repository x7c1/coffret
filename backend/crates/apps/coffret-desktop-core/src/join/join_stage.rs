use coffret_device::Step;
use serde::Serialize;

/// Where a join stands, as a window that asks is told (spec: LA-50).
///
/// The sentences name no path, no folder and nothing entered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
#[serde(tag = "stage", rename_all = "snake_case")]
pub(crate) enum JoinStage {
    /// None was begun, or one was given up after its Library was put here.
    #[default]
    Idle,
    /// It is being joined, and nobody is waited for.
    Joining,
    /// It waits for the consent, in the system browser.
    Waiting,
    /// The Library's catalog is being read, `percent` of it so far where it is
    /// known how much there is.
    Reading { percent: Option<u8> },
    /// The catalog was read, and is being put on this device.
    Saving,
    /// The Library is on this device, and there is something to be told before
    /// it is opened: the join waits until the window says it was read.
    Notice { message: String },
    /// The Library is on this device, and is being opened.
    Opening,
    /// The Library is on this device and open.
    Ended,
    /// The Library is on this device, and opening it was refused: the ordinary
    /// Passphrase form lists it now.
    Unopened { message: String },
    /// It was refused or cancelled, and nothing of it is on this device.
    Refused { message: String },
}

impl JoinStage {
    /// Where a join stands that has got to `step` of reading the catalog.
    pub(super) fn reading(step: Step) -> Self {
        match step.total {
            Some(total) if step.done >= total => Self::Saving,
            Some(total) => Self::Reading {
                percent: u8::try_from(step.done * 100 / total).ok(),
            },
            None => Self::Reading { percent: None },
        }
    }

    /// The fixed word the log records it by (spec: EL-1).
    pub(super) fn word(&self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Joining => "joining",
            Self::Waiting => "waiting",
            Self::Reading { .. } => "reading",
            Self::Saving => "saving",
            Self::Notice { .. } => "notice",
            Self::Opening => "opening",
            Self::Ended => "ended",
            Self::Unopened { .. } => "unopened",
            Self::Refused { .. } => "refused",
        }
    }
}
