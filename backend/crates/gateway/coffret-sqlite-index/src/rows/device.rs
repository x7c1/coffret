use std::path::PathBuf;
use std::sync::Arc;

use coffret_model::{
    ContainerId, ContainerKeyStatus, EntryNumber, EntryPath, Generation, KeyEnvelope,
    MasterKeyEpoch, Mtime, ObjectRef,
};
use coffret_usecase::device_state::{
    AttemptedSlot, BatchId, DeviceTime, HeldParcel, KeptEnvelope, KeptPiece, LocalEntry,
    LocalEntryState, LocalObservation, Mapping, PendingRow, ReservationId, RootIdentity,
    RootMarkerId, SpoolState, VerifiedReplica,
};
use coffret_usecase::{EntryRef, IndexError, IndexResult, ProviderHash};
use rusqlite::Row;

use super::columns::{
    container_id, entry_path, from_integer, integer, optional_blob, optional_content_hash,
    optional_entry_path, optional_text, text,
};
use crate::error::{classify, object_on_spooling_row, unreadable, unreadable_model};

/// One row of `mappings`.
pub(crate) fn mapping(row: &Row<'_>) -> IndexResult<Mapping> {
    const OPERATION: &str = "reading a mapping";
    let mut mapping = Mapping::new(
        optional_entry_path(row, "prefix", OPERATION)?,
        PathBuf::from(text(row, "local_root", OPERATION)?),
    );
    if let Some(identity) = optional_text(row, "root_identity", OPERATION)? {
        mapping = mapping.stamped(RootIdentity::new(identity));
    }
    // A column holding anything but the sixteen characters an identity is
    // spelled in gets the verdict a prefix that is not NFC gets: a catalog this
    // build cannot read. Reading it as no identity at all would turn a mapping
    // whose marker is checked into one nothing may be placed through, and
    // silently (spec: EP-13).
    if let Some(spelling) = optional_text(row, "expected_root_id", OPERATION)? {
        // The domain's own refusal is what travels, the way it does for every
        // other stored value a model type reads back (see `unreadable_model`):
        // it names whether the spelling was the wrong length or held a
        // character no identity is spelled with, which the row reader would
        // only be guessing at. `unreadable` is for a column no type refuses —
        // a state word, a count — and flattening a typed refusal into one of
        // those would throw that away.
        let expected =
            RootMarkerId::parse(&spelling).map_err(|cause| IndexError::UnreadableCatalog {
                operation: OPERATION,
                cause: Arc::new(cause),
            })?;
        mapping = mapping.expecting(expected);
    }
    Ok(mapping)
}

/// The two columns of `mappings` a refused file still keeps readable by name
/// (the two columns every layout keeps, next to `DEVICE_SCHEMA_VERSION`).
///
/// `root_identity` and `expected_root_id` both come back `None`: a mapping read
/// out of a refused file is about to be recorded afresh, so the next scan is
/// what stamps the one and the recording itself is what decides the other —
/// the same as `set_mapping` treats a mapping recorded for the first time
/// (spec: EP-12, EP-13).
pub(crate) fn refused_mapping(row: &Row<'_>) -> IndexResult<Mapping> {
    const OPERATION: &str = "reading a mapping from a refused Index file";
    Ok(Mapping::new(
        optional_entry_path(row, "prefix", OPERATION)?,
        PathBuf::from(text(row, "local_root", OPERATION)?),
    ))
}

/// One row of `local_entries`.
pub(crate) fn local_entry(row: &Row<'_>) -> IndexResult<LocalEntry> {
    const OPERATION: &str = "reading a local file's row";
    Ok(LocalEntry {
        observation: LocalObservation {
            path: entry_path(row, "path", OPERATION)?,
            size: from_integer(row, "observed_size", OPERATION)?,
            mtime: Mtime::from_unix_seconds(integer(row, "observed_mtime", OPERATION)?),
            at: DeviceTime::from_unix_seconds(integer(row, "observed_at", OPERATION)?),
            entry: EntryRef::new(
                container_id(row, "entry_container", OPERATION)?,
                EntryNumber::new(from_integer(row, "entry_number", OPERATION)?)
                    .map_err(unreadable_model(OPERATION))?,
            ),
            hash: optional_content_hash(row, "hash", OPERATION)?,
        },
        state: match text(row, "state", OPERATION)?.as_str() {
            "present" => LocalEntryState::Present,
            "absent" => LocalEntryState::Absent,
            found => return Err(unreadable(OPERATION, "local file state", found)),
        },
        relocate_to: optional_entry_path(row, "relocate_to", OPERATION)?,
    })
}

/// One row of `held_parcels` (spec: PK-21).
pub(crate) fn held_parcel(row: &Row<'_>) -> IndexResult<HeldParcel> {
    const OPERATION: &str = "reading a held parcel";
    Ok(HeldParcel {
        container_id: container_id(row, "container_id", OPERATION)?,
        index: from_integer(row, "parcel", OPERATION)?,
        plaintext: from_integer(row, "plaintext_start", OPERATION)?
            ..from_integer(row, "plaintext_end", OPERATION)?,
        path: PathBuf::from(text(row, "file_path", OPERATION)?),
    })
}

/// One row of `container_envelopes` (spec: KL-19): the Container it is about,
/// and what this device keeps of its key.
///
/// No envelope is the key-lost marker (spec: KL-7, KL-17).
pub(crate) fn kept_envelope(row: &Row<'_>) -> IndexResult<(ContainerId, KeptEnvelope)> {
    const OPERATION: &str = "reading a kept Key Envelope";
    let key = match optional_blob(row, "envelope", OPERATION)? {
        Some(bytes) => ContainerKeyStatus::Envelope(
            KeyEnvelope::from_slice(&bytes).map_err(unreadable_model(OPERATION))?,
        ),
        None => ContainerKeyStatus::KeyLost,
    };
    Ok((
        container_id(row, "container_id", OPERATION)?,
        KeptEnvelope {
            key,
            generation: Generation::new(from_integer(row, "keyring_generation", OPERATION)?)
                .map_err(unreadable_model(OPERATION))?,
            master_key_epoch: MasterKeyEpoch::new(from_integer(
                row,
                "master_key_epoch",
                OPERATION,
            )?)
            .map_err(unreadable_model(OPERATION))?,
        },
    ))
}

/// One row of `verified_replicas`: a Keyring replica's name and what this
/// device recorded of it when it read it back valid (spec: KL-11).
pub(crate) fn verified_replica(row: &Row<'_>) -> IndexResult<(String, VerifiedReplica)> {
    const OPERATION: &str = "reading a verified Keyring replica";
    Ok((
        text(row, "name", OPERATION)?,
        VerifiedReplica {
            provider_hash: ProviderHash::new(text(row, "provider_hash", OPERATION)?),
            elements: from_integer(row, "elements", OPERATION)?,
        },
    ))
}

/// One row of `snapshot_pieces` (spec: FM-12, FM-16): the piece, and the
/// generation of the checkpoint whose manifest lists it.
pub(crate) fn kept_piece(row: &Row<'_>) -> IndexResult<(KeptPiece, Generation)> {
    const OPERATION: &str = "reading a kept Index Snapshot piece";
    let generation = |column| -> IndexResult<Generation> {
        Generation::new(from_integer(row, column, OPERATION)?).map_err(unreadable_model(OPERATION))
    };
    let count: u64 = from_integer(row, "entry_count", OPERATION)?;
    let entry_count = std::num::NonZeroU64::new(count)
        .ok_or_else(|| unreadable(OPERATION, "a piece of at least one Entry", "0"))?;
    let piece = KeptPiece::new(
        entry_path(row, "first_path", OPERATION)?,
        generation("generation")?,
        &text(row, "digest", OPERATION)?,
        entry_count,
    )
    .map_err(unreadable_model(OPERATION))?;
    Ok((piece, generation("list_generation")?))
}

/// One row of `pending_rows`.
pub(crate) fn pending_row(row: &Row<'_>) -> IndexResult<PendingRow> {
    const OPERATION: &str = "reading a spool";
    Ok(PendingRow {
        commit_attempted: row.get("commit_attempted").map_err(classify(OPERATION))?,
        materializes: row.get("materializes").map_err(classify(OPERATION))?,
        container_id: container_id(row, "container_id", OPERATION)?,
        spool_path: PathBuf::from(text(row, "spool_path", OPERATION)?),
        batch: BatchId::new(text(row, "batch", OPERATION)?),
        created_at: DeviceTime::from_unix_seconds(integer(row, "created_at", OPERATION)?),
        state: spool_state(row, OPERATION)?,
    })
}

/// One row of `attempted_slots` (spec: OC-2).
pub(crate) fn attempted_slot(row: &Row<'_>) -> IndexResult<AttemptedSlot> {
    const OPERATION: &str = "reading an attempted commit slot";
    Ok(AttemptedSlot::new(
        Generation::new(from_integer(row, "generation", OPERATION)?)
            .map_err(unreadable_model(OPERATION))?,
        optional_text(row, "provider_id", OPERATION)?,
    ))
}

/// The state column and the object handle beside it, read as the one value
/// they are.
///
/// The stored form keeps them apart, so a file can hold a `spooling` row that
/// names an object; no writer of this catalog produces one, and it is refused
/// the way a state this build does not know is.
fn spool_state(row: &Row<'_>, operation: &'static str) -> IndexResult<SpoolState> {
    let object_ref = optional_text(row, "object_ref", operation)?.map(ObjectRef::new);
    match (text(row, "state", operation)?.as_str(), object_ref) {
        ("spooling", None) => Ok(SpoolState::Spooling),
        ("spooling", Some(_)) => Err(object_on_spooling_row(operation)),
        ("spooled", object_ref) => Ok(SpoolState::Spooled(object_ref)),
        (found, _) => Err(unreadable(operation, "spool state", found)),
    }
}

/// One row of `reservations`: which reservation it is, the folder its drop
/// was made onto, and whether the drop finished receiving (spec: PK-17).
pub(crate) fn reservation(row: &Row<'_>) -> IndexResult<(ReservationId, Option<EntryPath>, bool)> {
    const OPERATION: &str = "reading a reservation";
    Ok((
        ReservationId::new(from_integer(row, "id", OPERATION)?),
        optional_entry_path(row, "folder", OPERATION)?,
        row.get("received").map_err(classify(OPERATION))?,
    ))
}

/// One row of `reserved_paths`: a path one reservation names (spec: PK-17).
pub(crate) fn reserved_path(row: &Row<'_>) -> IndexResult<(ReservationId, EntryPath)> {
    const OPERATION: &str = "reading a reserved path";
    Ok((
        ReservationId::new(from_integer(row, "reservation", OPERATION)?),
        entry_path(row, "path", OPERATION)?,
    ))
}
