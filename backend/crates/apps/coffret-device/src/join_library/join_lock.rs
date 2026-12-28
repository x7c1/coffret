use std::fs::File;
use std::process;

use crate::error::{Error, Result};
use crate::library_dir::{join_lock_file, state_directory};
use crate::lock_file::{read_holder, write_holder, LockFile};
use crate::owner_only;

/// The one join a device runs at a time, for as long as it runs.
///
/// A join builds in directories the next one discards: the staging directory of
/// its place, which two joins of one place share, as do any two that are given
/// none, and the new account's, which is called the same whatever the place is.
/// Two at once would delete each other's, and one of them could then publish
/// its Library with the other's Master Key in it. So a join holds this from
/// before the first of them is touched until the last is published or removed,
/// and one that finds it held is refused.
///
/// The file is beside `libraries` and `accounts` rather than in either: nothing
/// that lists them meets it, and no join renames or removes it, which would let
/// a second one lock another file of the same name.
pub(super) struct JoinLock {
    /// Closed as this is dropped, which is what releases the lock.
    _file: File,
}

impl JoinLock {
    /// Takes the hold, or refuses with [`Error::AnotherJoinRunning`].
    pub(super) fn take() -> Result<Self> {
        owner_only::create_dir(&state_directory()?)?;
        let path = join_lock_file()?;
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
