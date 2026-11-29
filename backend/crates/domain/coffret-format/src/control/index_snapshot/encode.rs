use super::{
    IndexSnapshotPayload, KEYRING_GENERATION, KEYRING_REPLICA_COUNT, KEYRING_SET_DIGEST, SCHEMA,
};
use crate::control::cbor::{write_body, MapBuilder, SCHEMA_FIELD};
use crate::control::snapshot_parts::{
    write_activation, write_catalog, HEAD_GENERATION, JOURNAL_GENERATION, LIBRARY_NAME,
    NEXT_COMMIT_SLOT,
};
use crate::control::ControlPayload;
use crate::error::Result;
use crate::field_numbers;

/// Serializes an Index Snapshot to the payload a control object carries
/// (spec: FM-16).
///
/// The epoch comes off the checkpoint, so the payload the framing seals and the
/// content it was made from cannot name two different Master Keys (spec: CK-3,
/// FM-13).
///
/// `containers` and `entries` are written in the order the content holds them,
/// which is the Container ID and Entry Path order FM-16 fixes: putting them in
/// it is [`SnapshotContent`](coffret_model::SnapshotContent)'s own business,
/// and an Index that reported them in some other order sorts through its
/// `canonical`. Sorting again here would make this a second statement of that
/// rule.
pub fn encode(payload: &IndexSnapshotPayload) -> Result<ControlPayload> {
    let content = &payload.content;
    let checkpoint = content.checkpoint();

    let mut map = MapBuilder::new();
    map.uint(SCHEMA_FIELD, SCHEMA)
        .uint(HEAD_GENERATION, checkpoint.head_generation().get())
        .uint(JOURNAL_GENERATION, checkpoint.journal_generation().get())
        .optional_text(NEXT_COMMIT_SLOT, checkpoint.next_commit_slot())
        .uint(KEYRING_GENERATION, checkpoint.keyring().generation().get())
        .uint(
            KEYRING_REPLICA_COUNT,
            u64::from(checkpoint.keyring().replica_count()),
        )
        .text(KEYRING_SET_DIGEST, checkpoint.keyring().set_digest());
    write_catalog(&mut map, content.containers(), content.entries())?;
    // Where the records it checkpoints named the Library, so that pruning
    // them does not lose the name (spec: FM-16).
    map.optional_text(
        LIBRARY_NAME,
        content.library_name().map(|name| name.as_str()),
    );
    write_activation(&mut map, payload.activation.as_ref());

    // `adopted_from` is not written and has no field to be written into: which
    // checkpoint this Index adopted is the Index's own provenance, and a
    // Snapshot carries no device state (spec: CK-7).
    Ok(ControlPayload::new(
        checkpoint.master_key_epoch(),
        write_body(map.build(), &field_numbers::INDEX_SNAPSHOT)?,
    ))
}
