use std::path::PathBuf;

use super::FoundOnStorage;
use crate::device_settings::DeviceSettings;
use crate::findings::Findings;

/// What a Library this device has just joined hands back.
///
/// No Recovery Code, which is the whole difference from
/// [`CreatedLibrary`](crate::CreatedLibrary): the code went in rather than
/// coming out, and the device that entered it already has it written down.
/// Asking for it again is [`recovery_code`](crate::recovery_code), which any
/// device holding the Library can answer.
#[derive(Debug)]
pub struct JoinedLibrary {
    /// What the device recorded about where the Library lives.
    pub settings: DeviceSettings,
    /// The directory the Library now occupies on this device.
    pub path: PathBuf,
    /// What the place given turned out to hold.
    ///
    /// A join writes nothing to Storage and this does not change that: it is
    /// one read, and it is here because the alternative is a join that succeeds
    /// on a mistyped Library ID and a device that then reports an empty Library
    /// for the rest of its life.
    pub found: FoundOnStorage,
    /// Whether the Recovery Code opened the Library's Keyring.
    ///
    /// `false` where the place that was given holds no Keyring, or one that
    /// could not be read or is damaged. Nothing there contradicted the code, so
    /// the join stands, and the code may still be another Library's: where the
    /// Library's name could not be read either, a caller says so.
    pub code_opened: bool,
    /// What the catch-up the join ends with found that a person is to be
    /// told: the committed Keyring set its read found short (spec: KL-15).
    ///
    /// Here rather than only in the log because that catch-up keeps the
    /// envelopes it read, so the fetches after the join open their Containers
    /// without reading the set again, and would never say it (spec: KL-19).
    pub findings: Findings,
}
