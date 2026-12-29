use std::fs::File;
use std::process;

use crate::error::{Error, Result};
use crate::library_dir::{staging_lock_file, state_directory};
use crate::lock_file::{read_holder, write_holder, LockFile};
use crate::owner_only;

/// The one flow a device runs at a time that stages a Library — a join, or the
/// creation of a Library — for as long as it runs (spec: LA-50).
///
/// Both flows build in directories the next one discards: the new account's,
/// which is called the same whatever the place or the Library is, and, for a
/// join, the staging directory of its place, which two joins of one place
/// share, as do any two that are given none. Two at once would delete each
/// other's, and one of them could then publish its Library with the other's
/// Master Key in it, or fail, or leave its account half built. So either flow
/// holds this from before the first of them is touched until the last is
/// published or removed, and one that finds it held is refused.
///
/// The file is beside `libraries` and `accounts` rather than in either: nothing
/// that lists them meets it, and no flow renames or removes it, which would let
/// a second one lock another file of the same name.
pub(crate) struct StagingLock {
    /// Closed as this is dropped, which is what releases the lock.
    _file: File,
}

impl StagingLock {
    /// Takes the hold, or refuses with [`Error::AnotherJoinRunning`].
    pub(crate) fn take() -> Result<Self> {
        owner_only::create_dir(&state_directory()?)?;
        let path = staging_lock_file()?;
        match LockFile::take(&path)? {
            LockFile::Taken(mut file) => {
                write_holder(&mut file, &path, &process::id().to_string())?;
                Ok(Self { _file: file })
            }
            LockFile::Held(mut file) => Err(Error::AnotherJoinRunning {
                by: read_holder(&mut file).and_then(|written| written.parse().ok()),
            }),
        }
    }
}
