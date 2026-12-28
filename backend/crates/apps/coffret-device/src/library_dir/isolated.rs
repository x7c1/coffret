//! A state directory one case has to itself.
//!
//! Libraries are told apart by ID, so cases sharing one state directory stay
//! out of each other's way; accounts are the device's and not a Library's, so a
//! case that counts them, or removes the Libraries that reference one, needs a
//! device of its own. The override is the calling thread's, which is every
//! thread a `#[tokio::test]` runs its flow on.
//!
//! Compiled for this crate's own cases, and for another crate's through the
//! `stub-drive` feature ([`stub_drive`](crate::stub_drive)).

use std::cell::RefCell;
use std::path::PathBuf;

thread_local! {
    static ROOT: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

/// The directory this thread's state is kept under, where a case set one.
pub(super) fn root() -> Option<PathBuf> {
    ROOT.with(|root| root.borrow().clone())
}

/// Keeps this thread's state under `directory` until the guard is dropped.
pub(crate) fn under(directory: PathBuf) -> Isolated {
    ROOT.with(|root| *root.borrow_mut() = Some(directory));
    Isolated(())
}

/// Gives this thread a fresh state directory until the guard is dropped.
#[cfg(test)]
pub(crate) fn device() -> Device {
    let directory = tempfile::tempdir().expect("a temporary directory must be available");
    let isolated = under(directory.path().to_path_buf());
    Device {
        _isolated: isolated,
        directory,
    }
}

/// The override, for as long as it is held.
pub(crate) struct Isolated(());

impl Drop for Isolated {
    fn drop(&mut self) {
        ROOT.with(|root| *root.borrow_mut() = None);
    }
}

/// One case's device, for as long as it is held.
#[cfg(test)]
pub(crate) struct Device {
    _isolated: Isolated,
    directory: tempfile::TempDir,
}

#[cfg(test)]
impl Device {
    /// Where this device keeps everything.
    pub(crate) fn path(&self) -> &std::path::Path {
        self.directory.path()
    }
}
