use std::error;
use std::path::PathBuf;
use std::sync::Arc;

use coffret_model::{ContainerId, EntryPath, Generation};

/// Result alias for [`Index`](crate::Index) operations.
pub type IndexResult<T> = std::result::Result<T, IndexError>;

/// Everything an [`Index`](crate::Index) operation can fail with.
///
/// It is a vocabulary of its own rather than the Storage port's
/// [`Error`](crate::Error), because the two ports fail at different things: the
/// Index holds a device-local Catalog cache and records no provider stores.
/// Rebuilding the cached Catalog from Storage (spec: RV-5) does not recover
/// mappings, materialization records, or pending provenance. Failures therefore
/// distinguish an unreadable layout, a conflicting state, backend failure, and
/// temporary ownership contention without advising that the whole file be lost.
#[derive(Debug, Clone)]
pub enum IndexError {
    /// Another sync, freeze or deletion owns this device's pending rows. Retry
    /// after it finishes; its in-flight ciphertext must not be reclaimed
    /// (spec: OC-2).
    PendingRowsBusy {
        /// The lock implementation's refusal, kept for inspection.
        cause: Arc<dyn error::Error + Send + Sync>,
    },
    /// The Index has never been given a committed state to stand on.
    ///
    /// A fresh Index catalogs nothing and checkpoints nothing until a
    /// [`restore`](crate::Index::restore) adopts a Snapshot or an
    /// [`apply`](crate::Index::apply) replays a record, so there is no content
    /// to hand back and no checkpoint to write into one (spec: CK-9).
    NoCheckpoint,
    /// Two Entries would occupy one Entry Path.
    ///
    /// At every committed Library state one Entry Path identifies at most one
    /// current Entry, so a replay or a restore that would place a second one
    /// there is describing a state no commit could have produced (spec: EP-5,
    /// EP-6).
    DuplicatePath {
        /// The path claimed twice.
        path: EntryPath,
    },
    /// One Container would be added to the current set twice.
    DuplicateContainer {
        /// The Container claimed twice.
        container_id: ContainerId,
    },
    /// An Entry names a Container the current set does not hold.
    ///
    /// A record carries the Entries of the Containers it adds, so an Entry
    /// without its Container is a record or a Snapshot that cannot be replayed
    /// as it stands (spec: CP-11).
    UnknownContainer {
        /// The Container the Entry names.
        container_id: ContainerId,
    },
    /// A Journal record at or below the head this Index already stands at,
    /// refused before any of it is applied.
    ///
    /// The checkpoint is a head generation and a replay only goes forwards, so
    /// a record at or below it is one this catalog has taken in already — from
    /// another process replaying the same Journal into this Index file, or
    /// through a Snapshot adopted at or after it (spec: CK-9, RV-5). Applying
    /// it again would not always collide: a record carrying only removals, or
    /// the two halves of a swap, would go through and carry the catalog back.
    /// So it is refused by its generation, and nothing of the catalog or of
    /// this device's rows changes. A replay steps over it; every other refusal
    /// says what it says however many replayers there are.
    AlreadyApplied {
        /// The generation of the refused record.
        generation: Generation,
        /// The head generation the Index stands at.
        checkpoint: Generation,
    },
    /// One of a Journal record's renames breaks a state rule against the
    /// catalog the record is applied to, and the record is refused whole.
    ///
    /// A record's removals, renames and additions are one change, so a rename
    /// the catalog cannot take refuses the rest of the record with it and the
    /// catalog stays exactly where it was (spec: CP-1, FM-15, RV-5). A record
    /// that reaches a catalog this way describes a state no commit could have
    /// produced from it.
    RenameRefused {
        /// The element's position in the record's `renames`.
        element: usize,
        /// Which rule it breaks.
        rule: RenameRule,
    },
    /// A Journal record's Keyring segment lists are not ones a commit on the
    /// live segments this catalog stands on could have written, and the record
    /// is refused whole (spec: FM-15, KL-20).
    ///
    /// A record removes only segments that are live and adds only segments
    /// newer than every live one, so a record that does neither describes a
    /// Keyring no commit left. The catalog stays exactly where it was.
    KeyringSegmentsRefused {
        /// The generation of the refused record.
        generation: Generation,
        /// What the live segments refused, and why.
        cause: coffret_model::Error,
    },
    /// A local path the catalog has no way to keep.
    ///
    /// A filesystem may hand out a name that is not valid UTF-8, and a catalog
    /// that keeps paths as text cannot store one without changing it. Keeping a
    /// lossy spelling would point a mapping or a spool at a file that is not the
    /// one meant, so the path is refused instead.
    ///
    /// The path travels in the value so a caller can say which file it is
    /// about; the message leaves it out, because a local path is the user's own
    /// and a message may end up wherever an error is reported.
    UnrepresentablePath {
        /// What the Index was doing.
        operation: &'static str,
        /// The path that cannot be kept.
        path: PathBuf,
    },
    /// A number the catalog has no column wide enough to hold.
    ///
    /// The counterpart of [`IndexError::UnrepresentablePath`] for the numbers a
    /// catalog keeps. Every number that comes out of the format is already
    /// below 2^63 — that is the bound FM-19 puts on them, and the types that
    /// carry them refuse a larger one at their constructors — so an offset, a
    /// size, an epoch, and a generation never reach this refusal at all.
    ///
    /// What is left is the one number the format does not bound: the length
    /// this device's own filesystem reported for a local file
    /// ([`LocalObservation`](crate::device_state::LocalObservation)'s `size`).
    /// A file the filesystem calls 2^63 bytes or more is not one this device
    /// can record having, and being told so is the honest answer — where
    /// storing the same bits under a sign they do not have would leave the
    /// catalog reading back a value nothing ever wrote.
    ///
    /// The number travels in the message: a file's length is arithmetic, and
    /// the column beside it says which number it was, where the local path it
    /// belongs to stays out.
    UnrepresentableValue {
        /// What the Index was doing.
        operation: &'static str,
        /// The column the value was headed for.
        column: &'static str,
        /// The value that has no spelling there.
        value: u64,
    },
    /// The Index file is laid out in a way this build cannot open, and cannot
    /// repair by discarding the catalog alone.
    ///
    /// The catalog being a cache is what lets an adapter throw one away and
    /// rebuild it from Storage (spec: RV-5), so an older layout is not
    /// ordinarily refused at all. This is the case where that is not enough:
    /// beside the catalog the file holds the state that is only ever this
    /// device's — where the Library is mapped onto its folders, what it has on
    /// disk, what it spooled and has not yet settled (spec: EP-9, EP-10, OC-2) —
    /// and no adapter can keep that across a layout it does not read, nor
    /// recover it from anywhere else. A file from a *newer* build is refused
    /// for the plainer reason that this one cannot read any of it.
    ///
    /// Preserve the file and spools until a compatible build or migration can
    /// read the device records. A mapping listing alone is not a backup of
    /// those records.
    UnsupportedSchema {
        /// The version found in the file.
        found: i64,
        /// The version this build writes and reads.
        supported: i64,
    },
    /// The catalog holds a value this build cannot read back.
    ///
    /// A Container kind spelled in a vocabulary this build has no reading for,
    /// a stored digest the domain does not admit, half a reference where a
    /// whole one belongs: the file was written by something else, or damaged.
    /// Preserve the file before investigating or rebuilding the affected
    /// cached Catalog. Device-local records are not recoverable from Storage
    /// (spec: RV-5). This differs from a backend failing to execute an operation,
    /// which is why the two are separate.
    UnreadableCatalog {
        /// What the Index was doing.
        operation: &'static str,
        /// What could not be read, as whatever refused it reported.
        cause: Arc<dyn error::Error + Send + Sync>,
    },
    /// The store the catalog is kept in failed.
    ///
    /// The store itself, not what it holds: a file that cannot be opened, a
    /// write that cannot be carried out, a thread that never finished.
    Backend {
        /// What the Index was doing.
        operation: &'static str,
        /// What the store reported.
        cause: Arc<dyn error::Error + Send + Sync>,
    },
}

mod display;
mod redacted;
mod rename_rule;
pub use rename_rule::RenameRule;
mod source;

#[cfg(test)]
mod tests;
