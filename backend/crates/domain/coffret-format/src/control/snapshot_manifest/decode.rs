use coffret_model::{
    ControlObjectKind, EntryPath, Generation, IndexCheckpoint, LibraryName, LiveKeyringSegments,
};

use super::{
    DecodedCheckpoint, IndexSnapshotManifest, PieceReference, DIGEST, ENTRY_COUNT, FIRST_PATH,
    GENERATION, KEYRING_SEGMENTS, PIECES, REQUIRED_SCHEMA_WRITTEN, SCHEMA,
};
use crate::control::cbor::{read_body, Fields, SCHEMA_FIELD};
use crate::control::snapshot_parts::{
    read_activation, refused_content, HEAD_GENERATION, JOURNAL_GENERATION, LIBRARY_NAME,
    NEXT_COMMIT_SLOT, REQUIRED_SCHEMA,
};
use crate::control::{index_snapshot, wire_keyring_segment, ControlPayload};
use crate::error::{Error, MalformedDetail, Result};
use crate::field_numbers;

/// Parses an Index Snapshot of either form out of the payload a control object
/// of kind `kind` carried, at the generation its name declared (spec: FM-16).
///
/// A payload of schema 6 or above is a manifest; one of schema 4 or 5 is the
/// whole form, read as [`decode_index_snapshot`](crate::decode_index_snapshot)
/// reads it and its Keyring tuple taken as the one live segment
/// ([`LiveKeyringSegments::single`]).
///
/// A manifest is held to what FM-16 gives it:
///
/// - `required_schema` is read first, and a manifest naming one above the
///   schema this build implements is refused with
///   [`Error::IndexSnapshotNeedsNewerBuild`]; one naming none, or one below 6,
///   is malformed, since its pieces and segments are must-understand;
/// - it checkpoints the head its name is for, as the whole form does
///   ([`Error::SnapshotCheckpointsAnotherHead`]), and its activation fields
///   agree with `kind`;
/// - `keyring_segments` is in generation order, and `pieces` in the order of
///   the path each starts at, strictly, so the ranges do not overlap
///   ([`Error::ControlPayloadOutOfOrder`]); every piece holds at least one
///   Entry and was written at this checkpoint's head or before it.
///
/// What the pieces hold is each piece's to show when it is read
/// ([`decode_snapshot_piece`](crate::decode_snapshot_piece)).
pub fn decode_checkpoint(
    payload: &ControlPayload,
    kind: ControlObjectKind,
    generation: Generation,
) -> Result<DecodedCheckpoint> {
    let activating = match kind {
        ControlObjectKind::IndexSnapshot => false,
        ControlObjectKind::ActivationSnapshot => true,
        other => return Err(Error::NotAnIndexSnapshotKind { kind: other }),
    };
    let value = read_body(
        &payload.body,
        malformed_detail,
        &field_numbers::INDEX_SNAPSHOT,
    )?;
    let fields = Fields::of(&value, malformed)?;
    let schema = fields.uint(SCHEMA_FIELD)?;
    if schema < SCHEMA {
        // The whole form, read where it is read and nowhere else, so that its
        // module goes in one piece (spec: FM-16).
        let whole = index_snapshot::decode_fields(&fields, schema, payload, kind, generation)?;
        return Ok(DecodedCheckpoint::Whole(
            whole.map_keyring(LiveKeyringSegments::single),
        ));
    }

    match fields.optional_uint(REQUIRED_SCHEMA)? {
        Some(required) if required > SCHEMA => {
            return Err(Error::IndexSnapshotNeedsNewerBuild {
                generation,
                required,
                implemented: SCHEMA,
            })
        }
        Some(required) if required >= REQUIRED_SCHEMA_WRITTEN => {}
        found => {
            return Err(malformed(format!(
            "a manifest names {REQUIRED_SCHEMA_WRITTEN} or above as its required_schema, found {}",
            found.map_or_else(|| "none".to_owned(), |required| required.to_string())
        )))
        }
    }

    let head_generation = fields.generation(HEAD_GENERATION)?;
    if head_generation != generation {
        return Err(Error::SnapshotCheckpointsAnotherHead {
            generation,
            head_generation,
        });
    }
    let segments = fields
        .array(KEYRING_SEGMENTS)?
        .iter()
        .map(|value| wire_keyring_segment::from_fields(&fields.map(value)?))
        .collect::<Result<Vec<_>>>()?;
    let checkpoint = IndexCheckpoint::new(
        payload.master_key_epoch,
        head_generation,
        fields.generation(JOURNAL_GENERATION)?,
        fields.optional_text(NEXT_COMMIT_SLOT)?,
        LiveKeyringSegments::new(segments).map_err(refused_content)?,
    )
    .map_err(refused_content)?;

    let pieces = fields
        .array(PIECES)?
        .iter()
        .map(|value| piece(&fields.map(value)?))
        .collect::<Result<Vec<_>>>()?;
    let library_name = fields
        .optional_text(LIBRARY_NAME)?
        .map(LibraryName::parse)
        .transpose()?;
    let activation = read_activation(&fields, activating, head_generation)?;

    Ok(DecodedCheckpoint::Manifest(
        IndexSnapshotManifest::new(checkpoint, pieces, activation)?.with_library_name(library_name),
    ))
}

/// One element of `pieces` (spec: FM-16).
fn piece(fields: &Fields<'_>) -> Result<PieceReference> {
    PieceReference::new(
        EntryPath::parse(fields.text(FIRST_PATH)?)?,
        fields.generation(GENERATION)?,
        &fields.text(DIGEST)?,
        fields.uint(ENTRY_COUNT)?,
    )
}

/// What a field of the wrong shape in this schema is reported as: the same
/// refusal the whole form's fields get, since both are an Index Snapshot.
fn malformed(detail: String) -> Error {
    malformed_detail(MalformedDetail::Written(detail))
}

fn malformed_detail(detail: MalformedDetail) -> Error {
    Error::MalformedIndexSnapshot { detail }
}
