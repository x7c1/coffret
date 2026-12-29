//! A file one process at a time holds the operating system's lock on.
//!
//! [`ServerLock`] and the lock a join or a Library's creation holds are both
//! built on it. `flock` is released however its holder ends, `SIGKILL`
//! included, so a file left behind
//! is one nobody holds, and the next run takes it with nothing deleted by hand.
//! What the file says is for a refusal's sentence alone and never decides who
//! holds it.
//!
//! [`ServerLock`]: crate::ServerLock

use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;

use coffret_usecase::{LocalIoError, LocalOperation};
use rustix::fs::{flock, FlockOperation};
use rustix::io::Errno;

use crate::error::{Error, Result};
use crate::owner_only;

/// What asking for the lock on a file came to.
pub(crate) enum LockFile {
    /// The lock is this file description's until it is closed.
    Taken(File),
    /// Another holds it, and this is the file to read what it wrote from.
    Held(File),
}

impl LockFile {
    /// Asks for the lock on the file at `path`, made owner-only where it is not
    /// there, without waiting for it.
    ///
    /// An operating system that declined to arbitrate at all is a local failure
    /// and never [`Held`](Self::Held), which would name a holder that is not
    /// there.
    pub(crate) fn take(path: &Path) -> Result<Self> {
        // Opened as a creation, not as a lock: a directory this cannot write
        // into, or a disk with no room, refused the file, and the line a person
        // reads has to send them to that rather than to the filesystem's lock.
        let file = owner_only::open_or_create_file(path, LocalOperation::Creating)?;
        match flock(&file, FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => Ok(Self::Taken(file)),
            // The one errno that is an answer rather than a failure.
            Err(Errno::WOULDBLOCK) => Ok(Self::Held(file)),
            Err(cause) => Err(Error::Local(LocalIoError::new(
                LocalOperation::Locking,
                path,
                cause.into(),
            ))),
        }
    }
}

/// Writes who holds the lock into `file`, in place of what it said.
///
/// After the lock is taken and never before it: what the last holder wrote
/// stays readable to whoever is refused until this one has won.
pub(crate) fn write_holder(file: &mut File, path: &Path, holder: &str) -> Result<()> {
    file.set_len(0)
        .map_err(Error::local(LocalOperation::Writing, path))?;
    file.write_all(holder.as_bytes())
        .map_err(Error::local(LocalOperation::Writing, path))
}

/// What the holder wrote, where it reads.
pub(crate) fn read_holder(file: &mut File) -> Option<String> {
    let mut written = String::new();
    file.read_to_string(&mut written).ok()?;
    Some(written.trim().to_owned())
}
