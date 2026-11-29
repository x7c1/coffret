use ciborium::Value;

use super::{
    IndexSnapshotManifest, DIGEST, ENTRY_COUNT, FIRST_PATH, GENERATION, KEYRING_SEGMENTS, PIECES,
    REQUIRED_SCHEMA_WRITTEN, SCHEMA,
};
use crate::aead::TAG_LEN;
use crate::control::cbor::{write_body, MapBuilder, SCHEMA_FIELD};
use crate::control::ceiling::MAX_INDEX_SNAPSHOT_MANIFEST_LEN;
use crate::control::snapshot_parts::{
    write_activation, HEAD_GENERATION, JOURNAL_GENERATION, LIBRARY_NAME, NEXT_COMMIT_SLOT,
    REQUIRED_SCHEMA,
};
use crate::control::{payload, wire_keyring_segment, ControlHeader, ControlPayload};
use crate::error::{Error, Result};
use crate::field_numbers;

/// Serializes an Index Snapshot manifest to the payload a control object of
/// kind `0x03` or `0x04` carries (spec: FM-16).
///
/// The epoch comes off the checkpoint, as for the whole form (spec: CK-3,
/// FM-13). `keyring_segments` and `pieces` are written in the order the
/// manifest holds them, which is the order FM-16 fixes.
///
/// The manifest is held to its own ceiling here
/// ([`Error::ControlObjectTooLong`]): the kind's ceiling is the whole form's
/// while a reader still takes that form (spec: FM-11), and a writer holds a
/// manifest to the lower one so that every manifest it writes is one the kind
/// will still take once the whole form is no longer read.
pub fn encode(manifest: &IndexSnapshotManifest) -> Result<ControlPayload> {
    let checkpoint = manifest.checkpoint();
    let mut map = MapBuilder::new();
    map.uint(SCHEMA_FIELD, SCHEMA)
        .uint(HEAD_GENERATION, checkpoint.head_generation().get())
        .uint(JOURNAL_GENERATION, checkpoint.journal_generation().get())
        .optional_text(NEXT_COMMIT_SLOT, checkpoint.next_commit_slot())
        .value(
            KEYRING_SEGMENTS,
            Value::Array(
                checkpoint
                    .keyring()
                    .segments()
                    .iter()
                    .map(wire_keyring_segment::to_value)
                    .collect(),
            ),
        )
        .value(
            PIECES,
            Value::Array(
                manifest
                    .pieces()
                    .iter()
                    .map(|piece| {
                        MapBuilder::new()
                            .text(FIRST_PATH, piece.first_path().as_str())
                            .uint(GENERATION, piece.generation().get())
                            .text(DIGEST, piece.digest())
                            .uint(ENTRY_COUNT, piece.entry_count())
                            .build()
                    })
                    .collect(),
            ),
        )
        .optional_text(
            LIBRARY_NAME,
            manifest.library_name().map(|name| name.as_str()),
        )
        .uint(REQUIRED_SCHEMA, REQUIRED_SCHEMA_WRITTEN);
    write_activation(&mut map, manifest.activation());

    let payload = ControlPayload::new(
        checkpoint.master_key_epoch(),
        write_body(map.build(), &field_numbers::INDEX_SNAPSHOT)?,
    );
    let object_len = ControlHeader::LEN + payload::encode(&payload)?.len() + TAG_LEN;
    let kind = manifest.control_object_kind();
    if object_len as u64 > MAX_INDEX_SNAPSHOT_MANIFEST_LEN {
        return Err(Error::ControlObjectTooLong {
            kind,
            len: object_len as u64,
            ceiling: MAX_INDEX_SNAPSHOT_MANIFEST_LEN,
        });
    }
    Ok(payload)
}
