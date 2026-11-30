use coffret_model::{
    Btime, CiphertextLenClaim, ContainerId, ContainerKind, ContainerSummary, ControlObjectName,
    DepositedAt, DerivedFrom, EntryExtent, EntryLocation, EntryMetadata, EntryNumber, EntryPath,
    Generation, IndexCheckpoint, KeyringCommitment, LibraryName, MasterKeyEpoch, Mtime, ObjectRef,
};
use coffret_usecase::folder_figures::{FolderFile, FolderSummary, LibrarySummary};
use coffret_usecase::IndexResult;
use rusqlite::Row;

use super::columns::{
    container_id, content_hash, entry_path, from_integer, integer, optional_blob, optional_integer,
    optional_text, text,
};
use crate::error::{unreadable, unreadable_model};

/// One row of `containers`.
pub(crate) fn container_summary(row: &Row<'_>) -> IndexResult<ContainerSummary> {
    const OPERATION: &str = "reading a Container";
    Ok(ContainerSummary {
        id: container_id(row, "id", OPERATION)?,
        kind: container_kind(&text(row, "kind", OPERATION)?, OPERATION)?,
        ciphertext_hash: content_hash(row, "ciphertext_hash", OPERATION)?,
        ciphertext_len: CiphertextLenClaim::new(from_integer(row, "ciphertext_len", OPERATION)?)
            .map_err(unreadable_model(OPERATION))?,
        object_ref: optional_text(row, "object_ref", OPERATION)?.map(ObjectRef::new),
    })
}

/// One row of `entries`.
pub(crate) fn entry_location(row: &Row<'_>) -> IndexResult<EntryLocation> {
    const OPERATION: &str = "reading an Entry";
    let derived_container = optional_blob(row, "derived_from_container", OPERATION)?;
    let derived_path = optional_text(row, "derived_from_path", OPERATION)?;
    let derived_from = match (derived_container, derived_path) {
        (Some(container), Some(path)) => Some(DerivedFrom {
            container_id: ContainerId::from_slice(&container)
                .map_err(unreadable_model(OPERATION))?,
            path: EntryPath::stored(path).map_err(unreadable_model(OPERATION))?,
        }),
        (None, None) => None,
        // Half a reference points at nothing, and guessing which half was meant
        // would attach derived data to the wrong parent. Which half is there
        // says whether it is the Container column or the path column that was
        // left unwritten; the path itself stays out of it.
        (Some(_), None) => {
            return Err(unreadable(
                OPERATION,
                "derived-from reference",
                "a Container with no Entry Path",
            ))
        }
        (None, Some(_)) => {
            return Err(unreadable(
                OPERATION,
                "derived-from reference",
                "an Entry Path with no Container",
            ))
        }
    };

    Ok(EntryLocation {
        container_id: container_id(row, "container_id", OPERATION)?,
        entry_number: EntryNumber::new(from_integer(row, "entry_number", OPERATION)?)
            .map_err(unreadable_model(OPERATION))?,
        entry: EntryMetadata {
            path: entry_path(row, "path", OPERATION)?,
            captured_path: entry_path(row, "captured_path", OPERATION)?,
            extent: entry_extent(row, OPERATION)?,
            mtime: Mtime::from_unix_seconds(integer(row, "mtime", OPERATION)?),
            btime: optional_integer(row, "btime", OPERATION)?.map(Btime::from_unix_seconds),
            hash: content_hash(row, "hash", OPERATION)?,
            derived_from,
            mime: optional_text(row, "mime", OPERATION)?,
        },
        deposited_at: DepositedAt::from_unix_seconds(integer(row, "deposited_at", OPERATION)?),
    })
}

/// The single row of `checkpoint`, with no Keyring yet, and the checkpoint
/// object it was adopted from.
///
/// The live Keyring segments are rows of a table of their own
/// ([`keyring_segment`]), which the caller reads beside it.
pub(crate) fn checkpoint(
    row: &Row<'_>,
) -> IndexResult<(IndexCheckpoint<()>, Option<ControlObjectName>)> {
    const OPERATION: &str = "reading the checkpoint";
    // Whether the two generations stand in an order a commit produces is CK-1's
    // rule and the checkpoint's own, so a row that says otherwise makes the
    // catalog unreadable rather than becoming a checkpoint no head ever had.
    let checkpoint = IndexCheckpoint::new(
        MasterKeyEpoch::new(from_integer(row, "master_key_epoch", OPERATION)?)
            .map_err(unreadable_model(OPERATION))?,
        Generation::new(from_integer(row, "head_generation", OPERATION)?)
            .map_err(unreadable_model(OPERATION))?,
        Generation::new(from_integer(row, "journal_generation", OPERATION)?)
            .map_err(unreadable_model(OPERATION))?,
        optional_text(row, "next_commit_slot", OPERATION)?,
        (),
    )
    .map_err(unreadable_model(OPERATION))?;
    let adopted_from = optional_text(row, "adopted_snapshot", OPERATION)?
        .map(|name| ControlObjectName::parse(&name))
        .transpose()
        .map_err(unreadable_model(OPERATION))?;

    Ok((checkpoint, adopted_from))
}

/// One row of `keyring_segments`: a live Keyring segment's adoption tuple
/// (spec: KL-20).
pub(crate) fn keyring_segment(row: &Row<'_>) -> IndexResult<KeyringCommitment> {
    const OPERATION: &str = "reading the live Keyring segments";
    let replica_count = integer(row, "replica_count", OPERATION)?;
    KeyringCommitment::new(
        Generation::new(from_integer(row, "generation", OPERATION)?)
            .map_err(unreadable_model(OPERATION))?,
        u16::try_from(replica_count).map_err(|_| {
            unreadable(
                OPERATION,
                "Keyring replica count",
                replica_count.to_string(),
            )
        })?,
        &text(row, "set_digest", OPERATION)?,
    )
    .map_err(unreadable_model(OPERATION))
}

/// The `library_name` column of the checkpoint row (spec: FM-15, FM-16).
///
/// A value that is no Library name is a row this build cannot read, refused
/// through the model's own refusal, which renders its length and never the
/// name (spec: EL-1).
pub(crate) fn library_name(row: &Row<'_>) -> IndexResult<Option<LibraryName>> {
    const OPERATION: &str = "reading the Library's name";
    optional_text(row, "library_name", OPERATION)?
        .map(LibraryName::parse)
        .transpose()
        .map_err(unreadable_model(OPERATION))
}

/// Where one row places its Entry in its Container's plaintext stream
/// (spec: FM-9).
///
/// A row whose `offset` and `size` end past what the stream can address places
/// no Entry, so it is a row this build cannot read — the verdict a malformed
/// path in the same row gets, and for the same reason: the file is a cache that
/// can be rebuilt from Storage (spec: RV-5), so saying so is cheaper than
/// handing a fetch a range nothing could ever be read from.
fn entry_extent(row: &Row<'_>, operation: &'static str) -> IndexResult<EntryExtent> {
    EntryExtent::new(
        from_integer(row, "offset", operation)?,
        from_integer(row, "size", operation)?,
    )
    .map_err(unreadable_model(operation))
}

/// One row of `folder_totals` below the Library root: a folder and what the
/// Entries at every depth below it come to (spec: EP-2, EP-10).
pub(crate) fn folder_summary(row: &Row<'_>) -> IndexResult<FolderSummary> {
    const OPERATION: &str = "reading a folder's totals";
    Ok(FolderSummary {
        path: entry_path(row, "path", OPERATION)?,
        files_total: from_integer(row, "files_total", OPERATION)?,
        files_present: from_integer(row, "files_present", OPERATION)?,
        size: from_integer(row, "size", OPERATION)?,
        mtime: Mtime::from_unix_seconds(integer(row, "mtime", OPERATION)?),
    })
}

/// The Library root's row of `folder_totals`, with the count of current
/// Containers beside it in the `containers` column.
pub(crate) fn library_summary(row: &Row<'_>) -> IndexResult<LibrarySummary> {
    const OPERATION: &str = "reading the Library's totals";
    Ok(LibrarySummary {
        files_total: from_integer(row, "files_total", OPERATION)?,
        files_present: from_integer(row, "files_present", OPERATION)?,
        size: from_integer(row, "size", OPERATION)?,
        size_present: from_integer(row, "size_present", OPERATION)?,
        mtime: optional_integer(row, "mtime", OPERATION)?.map(Mtime::from_unix_seconds),
        containers: from_integer(row, "containers", OPERATION)?,
    })
}

/// One row of `entries` with whether this device has its file in the
/// `present` column and its Container's kind in `kind` (spec: EP-10, PK-15).
pub(crate) fn folder_file(row: &Row<'_>) -> IndexResult<FolderFile> {
    const OPERATION: &str = "reading a folder's files";
    let container = optional_text(row, "kind", OPERATION)?
        .map(|kind| container_kind(&kind, OPERATION))
        .transpose()?;
    Ok(FolderFile {
        location: entry_location(row)?,
        present: integer(row, "present", OPERATION)? != 0,
        container,
    })
}

/// A Container's kind as `kind_text` spells it (spec: FM-9, PK-15).
fn container_kind(text: &str, operation: &'static str) -> IndexResult<ContainerKind> {
    match text {
        "one-file" => Ok(ContainerKind::OneFile),
        "pack" => Ok(ContainerKind::Pack),
        found => Err(unreadable(operation, "Container kind", found)),
    }
}
