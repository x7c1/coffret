//! Writing a device's own files so that only their owner can read them.
//!
//! Three of the seven things a Library directory holds are worth nobody else's
//! account on the machine reading: the stored Master Key, the envelope that
//! opens its account's grant, and the catalog — which is plaintext, and is the
//! one file that names Entry Paths. An account's sealed grant and its settings
//! are kept the same way, under the device's accounts.
//! The settings file joins them because it carries the OAuth client secret for
//! a Drive Library, and the running server's key joins them because whoever can
//! read it can ask that server for the Library's plaintext. So all of them are
//! created owner-only, from the moment they exist rather than by a `chmod` after
//! the fact. The catalog is the one of them this module does not write: SQLite
//! creates it, so the Index's own open is where its mode is set, and every
//! caller that opens a catalog gets it from there.
//!
//! The server's lock file joins them for a reason of its own: nothing in it is
//! secret, but a file another account could take the lock on is a file another
//! account could keep this device's own server from ever starting (spec: LA-8).
//! The one a join or a Library's creation holds is kept the same way for the
//! same reason.
//!
//! A file is written to a temporary neighbour and renamed over the target, so a
//! run that dies mid-write leaves the previous contents rather than a truncated
//! file. That matters most for the grant: a device whose token cache was
//! truncated by an interrupted write would have to authorize again, and the
//! whole point of the cache is that it does not.
//!
//! A lock file is the one exception, and [`open_or_create_file`] is why it
//! needs one: what a lock belongs to is an open file description rather than a
//! name, so the file has to be opened where it is and the descriptor kept. A
//! rename under a holder would leave it holding a lock on a file nothing can
//! reach.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use coffret_usecase::{LocalIoError, LocalOperation};

use crate::error::{Error, Result};

/// The permissions a device's own files are kept at: readable and writable by
/// their owner, and by nobody else.
#[cfg(unix)]
pub(crate) const OWNER_ONLY_FILE: u32 = 0o600;

/// The same for a directory, which needs the execute bit to be entered at all.
#[cfg(unix)]
pub(crate) const OWNER_ONLY_DIRECTORY: u32 = 0o700;

/// Writes `bytes` to `path`, owner-only, replacing whatever was there.
pub(crate) fn write_file(path: &Path, bytes: &[u8]) -> Result<()> {
    replace(path, |file, temporary| {
        file.write_all(bytes)
            .map_err(Error::local(LocalOperation::Writing, temporary))?;
        file.sync_all()
            .map_err(Error::local(LocalOperation::Flushing, temporary))
    })
}

/// Creates a temporary neighbour of `path`, lets `fill` write it, and renames
/// it over `path`.
///
/// The neighbour is this call's own litter from the moment it exists, so every
/// way out after that — `fill` failing as much as the rename — removes it:
/// leaving one would be a second copy of what may be a secret, lying beside
/// the first under a name nothing reads.
fn replace(path: &Path, fill: impl FnOnce(&mut fs::File, &Path) -> Result<()>) -> Result<()> {
    let temporary = temporary_neighbour(path);
    let mut file = create(&temporary)?;
    let filled = fill(&mut file, &temporary);
    drop(file);

    let outcome = filled.and_then(|()| {
        fs::rename(&temporary, path)
            .map_err(|cause| LocalIoError::new(LocalOperation::Renaming, path, cause).into())
    });
    if outcome.is_err() {
        // The failure being reported is the one that matters; a neighbour that
        // will not go either is left behind, where it blocks nobody: no two
        // runs pick the same name.
        let _ = fs::remove_file(&temporary);
    }
    outcome
}

/// Creates a directory and everything above it, owner-only.
pub(crate) fn create_dir(path: &Path) -> Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);

    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(OWNER_ONLY_DIRECTORY);
    }

    builder
        .create(path)
        .map_err(Error::local(LocalOperation::Creating, path))
}

/// Opens a file for reading and writing, creating it owner-only where it is
/// not there.
///
/// The mode applies only where this call is what creates the file, which is all
/// it can do: a file already there keeps whatever it was made with, and there is
/// no moment here at which one exists at another mode.
///
/// Unlike [`write_file`], nothing is renamed and nothing is truncated. The
/// caller wants the open file description itself — a `flock` belongs to one, and
/// releasing it is closing it — so what it gets back is the handle rather than
/// the fact that some bytes landed.
///
/// `operation` is the caller's to name, and a failure is reported as that. One
/// call here creates the file or opens one already there depending on what the
/// last run left, so neither word is true of both; what the handle was wanted
/// for is true of either, and is what a person is owed.
pub(crate) fn open_or_create_file(path: &Path, operation: LocalOperation) -> Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.read(true).write(true).create(true);

    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(OWNER_ONLY_FILE);
    }

    options.open(path).map_err(Error::local(operation, path))
}

/// Creates a file that is not there, owner-only, and opens it for writing.
fn create(path: &Path) -> Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);

    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Applies as the file is created, which is the case that matters: none
        // of these files may exist as a world-readable file, not even for the
        // instant before a `chmod`.
        options.mode(OWNER_ONLY_FILE);
    }

    options
        .open(path)
        .map_err(Error::local(LocalOperation::Creating, path))
}

/// How many temporary neighbours this process has named, so that no two of its
/// own writes pick the same name.
static NEXT_NEIGHBOUR: AtomicU64 = AtomicU64::new(0);

/// A name in the same directory nothing else is using.
///
/// The same directory, because a rename is only atomic within one filesystem,
/// and the point of the temporary file is that the rename either happens or
/// does not.
///
/// The process id and a sequence keep this process's writes apart; the random
/// part keeps it apart from every other run's. A run that crashed mid-write
/// leaves its neighbour behind, and the operating system hands its process id
/// out again: without the random part a later run under that id would reach
/// the same sequence, find the name taken, and fail its `create_new` every time
/// until somebody deleted the file by hand.
fn temporary_neighbour(path: &Path) -> PathBuf {
    let sequence = NEXT_NEIGHBOUR.fetch_add(1, Ordering::Relaxed);

    let mut random = [0_u8; 8];
    // Nothing rests on the name being unpredictable, so an entropy source that
    // refuses is no reason to refuse the write: the name falls back to the
    // process id and sequence alone.
    let _ = getrandom::fill(&mut random);
    let random = u64::from_ne_bytes(random);

    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();

    path.with_file_name(format!(
        ".{name}.{}-{sequence}-{random:016x}.tmp",
        std::process::id()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_written_file_holds_what_was_written() {
        let directory = tempfile::tempdir().expect("a temporary directory must be available");
        let path = directory.path().join("settings.json");

        write_file(&path, b"first").expect("the first write must land");
        write_file(&path, b"second").expect("a rewrite must replace it");

        assert_eq!(
            fs::read(&path).expect("the file must be readable"),
            b"second"
        );
    }

    // The mode is the protection the OAuth client secret and the plaintext
    // catalog rest on, so it is asserted rather than assumed.
    #[cfg(unix)]
    #[test]
    fn a_written_file_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;

        let directory = tempfile::tempdir().expect("a temporary directory must be available");
        let path = directory.path().join("master-key.cfmk");
        write_file(&path, b"bytes").expect("the write must land");

        let mode = fs::metadata(&path)
            .expect("the file must be there")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, OWNER_ONLY_FILE);
    }

    // A rename leaves no litter behind, including on the run that made it.
    #[test]
    fn nothing_is_left_beside_a_written_file() {
        let directory = tempfile::tempdir().expect("a temporary directory must be available");
        write_file(&directory.path().join("settings.json"), b"{}").expect("the write must land");

        let names: Vec<_> = fs::read_dir(directory.path())
            .expect("the directory must be readable")
            .map(|entry| entry.expect("an entry must be readable").file_name())
            .collect();
        assert_eq!(names, ["settings.json"]);
    }

    fn names_in(directory: &Path) -> Vec<std::ffi::OsString> {
        let mut names: Vec<_> = fs::read_dir(directory)
            .expect("the directory must be readable")
            .map(|entry| entry.expect("an entry must be readable").file_name())
            .collect();
        names.sort();
        names
    }

    // A crashed run's neighbour, under a process id the operating system has
    // since handed to this one, is no obstacle: every `.<name>.<pid>-<seq>.tmp`
    // name this process's next writes would reach is taken, and the write still
    // lands.
    #[test]
    fn a_neighbour_a_crashed_run_left_does_not_block_the_write() {
        let directory = tempfile::tempdir().expect("a temporary directory must be available");
        let path = directory.path().join("settings.json");

        let next = NEXT_NEIGHBOUR.load(Ordering::Relaxed);
        for sequence in next..next + 1024 {
            let left = directory.path().join(format!(
                ".settings.json.{}-{sequence}.tmp",
                std::process::id()
            ));
            fs::write(left, b"half").expect("the leftover must be placeable");
        }

        write_file(&path, b"whole").expect("the write must land over the leftovers");
        assert_eq!(
            fs::read(&path).expect("the file must be readable"),
            b"whole"
        );
    }

    // A write that fails after the neighbour exists takes the neighbour with
    // it, rather than leaving a half-written copy beside the file.
    #[test]
    fn a_failed_write_leaves_nothing_behind() {
        let directory = tempfile::tempdir().expect("a temporary directory must be available");
        let path = directory.path().join("settings.json");
        write_file(&path, b"before").expect("the first write must land");

        let failed = replace(&path, |file, temporary| {
            file.write_all(b"hal")
                .map_err(Error::local(LocalOperation::Writing, temporary))?;
            Err(Error::local(LocalOperation::Writing, temporary)(
                std::io::Error::other("the disk is full"),
            ))
        });

        assert!(failed.is_err(), "the failure is reported");
        assert_eq!(names_in(directory.path()), ["settings.json"]);
        assert_eq!(
            fs::read(&path).expect("the file must be readable"),
            b"before",
            "and what was there is untouched",
        );
    }
}
