use std::path::PathBuf;

use super::{StubDrive, DRIVE};
use crate::library_dir::isolated::{self, Isolated};

/// A device of the calling thread's own, for as long as it is held: its
/// Libraries and accounts are kept under a directory of the case's, and its
/// calls to Drive go out to a [`StubDrive`].
///
/// The calling thread's, which is every thread a flow driven by a
/// current-thread runtime reads either on.
pub struct StubDevice {
    _isolated: Isolated,
}

impl StubDevice {
    /// A device keeping its state under `state`, with no Drive to reach yet.
    pub fn under(state: PathBuf) -> Self {
        Self {
            _isolated: isolated::under(state),
        }
    }

    /// Has the device's calls to Drive go out to `drive` from now on, which
    /// a folder alone is one of.
    pub fn reaches(&self, drive: impl Into<StubDrive>) {
        let reached = drive.into();
        DRIVE.with(|drive| *drive.borrow_mut() = Some(reached));
    }
}

impl Drop for StubDevice {
    fn drop(&mut self) {
        DRIVE.with(|drive| *drive.borrow_mut() = None);
    }
}
