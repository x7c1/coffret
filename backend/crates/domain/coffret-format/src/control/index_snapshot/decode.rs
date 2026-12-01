use coffret_model::{
    ControlObjectKind, Generation, IndexCheckpoint, KeyringCommitment, LibraryName, SnapshotContent,
};

use super::{
    IndexSnapshotPayload, KEYRING_GENERATION, KEYRING_REPLICA_COUNT, KEYRING_SET_DIGEST,
    LOWEST_READ_SCHEMA, SCHEMA,
};
use crate::control::cbor::{read_body, Fields, SCHEMA_FIELD};
use crate::control::snapshot_parts::{
    read_activation, read_catalog, refused_content, HEAD_GENERATION, JOURNAL_GENERATION,
    LIBRARY_NAME, NEXT_COMMIT_SLOT, REQUIRED_SCHEMA,
};
use crate::control::ControlPayload;
use crate::error::{Error, MalformedDetail, Result};
use crate::field_numbers;

/// Parses an Index Snapshot out of the payload a control object carried
/// (spec: FM-16).
///
/// `kind` is what the object's authenticated header declared, and it decides
/// which payload this may be: the activation fields belong to `0x04` alone, so
/// an ordinary Snapshot carrying them and an activation Snapshot without them
/// are both rejected. That is the whole of the cross-check between the header
/// and the payload, and it is why a misfiled Snapshot cannot be read as the
/// other kind.
///
/// `generation` is the one the object's own name declared, and this is the one
/// place the name is held against the payload — symmetrical with
/// [`decode_journal_record`](super::super::decode_journal_record), which is
/// told the same thing. A Snapshot checkpoints the head it is named for,
/// whichever kind it is: an ordinary Snapshot at `idx-<generation>` is that
/// head's checkpoint (spec: CK-10), and an activation Snapshot at
/// `head-<generation>` occupies that head position itself, because a Library
/// has one head chain across an epoch boundary (spec: FM-13). So both are
/// refused where the payload's `head_generation` says otherwise, and no caller
/// checks it again.
///
/// What an activation carries beyond that is a base head strictly earlier than
/// the one it takes (spec: FM-16). Comparing its `activation_slot` with that
/// head's `next_commit_slot` is not done here: FM-16 leaves that to the
/// caller, which is the only party holding the base head's record.
///
/// The array orders and every `container` index are verified rather than
/// repaired, for the reason FM-16 gives.
///
/// A Snapshot of a schema below the lowest a reader accepts is refused with
/// [`Error::UnsupportedIndexSnapshotSchema`]: its Entries carry no deposit time
/// (spec: FM-16).
pub fn decode(
    payload: &ControlPayload,
    kind: ControlObjectKind,
    generation: Generation,
) -> Result<IndexSnapshotPayload> {
    let value = read_body(
        &payload.body,
        malformed_detail,
        &field_numbers::INDEX_SNAPSHOT,
    )?;
    let fields = Fields::of(&value, malformed)?;
    let schema = fields.uint(SCHEMA_FIELD)?;
    decode_fields(&fields, schema, payload, kind, generation)
}

/// [`decode`] over a body already read, whose `schema` is `schema`.
///
/// For the reader that takes both forms of the kind
/// ([`decode_checkpoint`](crate::decode_checkpoint)), which reads the body once
/// to learn which form it holds and hands it here when it is this one.
///
/// A body naming a `required_schema` above the schema this form implements is a
/// manifest, or something newer still, and is refused with
/// [`Error::IndexSnapshotNeedsNewerBuild`] rather than read as a malformed whole
/// Snapshot (spec: FM-9, FM-16). No whole Snapshot names one.
pub(in crate::control) fn decode_fields(
    fields: &Fields<'_>,
    schema: u64,
    payload: &ControlPayload,
    kind: ControlObjectKind,
    generation: Generation,
) -> Result<IndexSnapshotPayload> {
    let activating = match kind {
        ControlObjectKind::IndexSnapshot => false,
        ControlObjectKind::ActivationSnapshot => true,
        other => return Err(Error::NotAnIndexSnapshotKind { kind: other }),
    };
    if schema < LOWEST_READ_SCHEMA {
        return Err(Error::UnsupportedIndexSnapshotSchema { schema });
    }
    if let Some(required) = fields.optional_uint(REQUIRED_SCHEMA)? {
        if required > SCHEMA {
            return Err(Error::IndexSnapshotNeedsNewerBuild {
                generation,
                required,
                implemented: SCHEMA,
            });
        }
    }

    let (containers, entries) = read_catalog(fields, malformed, malformed_detail)?;

    let head_generation = fields.generation(HEAD_GENERATION)?;
    if head_generation != generation {
        return Err(Error::SnapshotCheckpointsAnotherHead {
            generation,
            head_generation,
        });
    }
    let checkpoint = IndexCheckpoint::new(
        payload.master_key_epoch,
        head_generation,
        fields.generation(JOURNAL_GENERATION)?,
        fields.optional_text(NEXT_COMMIT_SLOT)?,
        KeyringCommitment::new(
            fields.generation(KEYRING_GENERATION)?,
            fields.u16(KEYRING_REPLICA_COUNT)?,
            &fields.text(KEYRING_SET_DIGEST)?,
        )?,
    )
    .map_err(refused_content)?;

    // A Snapshot carries no device state, so a decoded one says nothing about
    // which checkpoint an Index adopted (spec: CK-7).
    let adopted_from = None;
    // Absent on a Snapshot of schema 4, and on one whose records never named
    // the Library (spec: FM-16).
    let library_name = fields
        .optional_text(LIBRARY_NAME)?
        .map(LibraryName::parse)
        .transpose()?;

    Ok(IndexSnapshotPayload {
        content: SnapshotContent::new(checkpoint, adopted_from, containers, entries)
            .map_err(refused_content)?
            .with_library_name(library_name),
        activation: read_activation(fields, activating, head_generation)?,
    })
}

/// What a field of the wrong shape in this schema is reported as.
fn malformed(detail: String) -> Error {
    malformed_detail(MalformedDetail::Written(detail))
}

/// The same variant over either provenance of its detail, for the readers that
/// decode as well as inspect.
fn malformed_detail(detail: MalformedDetail) -> Error {
    Error::MalformedIndexSnapshot { detail }
}
