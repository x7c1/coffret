//! The values the payload schemas are built out of (spec: FM-15, FM-16, FM-17),
//! and the helpers a case reads one of their maps back with.
//!
//! The values are deliberately dull: a Container ID is one byte repeated and a
//! hash is another, because none of what the payload cases assert turns on what
//! is in them. What matters is that two of them are distinguishable at a glance
//! in a failure message, and that their IDs are *not* in the order a test hands
//! them over in, so an encoder that left the order alone would be caught.

use ciborium::Value;
use coffret_model::{
    ContainerId, ContainerKind, ContainerSummary, ContentHash, DepositedAt, EntryMetadata,
    IndexCheckpoint, KeyringCommitment, MasterKeyEpoch, Mtime, ObjectRef,
};

use super::epoch;
use crate::ciphertext_len_claims::ciphertext_len;
use crate::control::ControlPayload;
use crate::entry_extents::entry_extent;
use crate::entry_paths::entry_path;
use crate::field_numbers::{self, MapFields};
use crate::generations::generation;

/// A Container ID whose sixteen bytes are all `seed`.
pub(in crate::control) fn container_id(seed: u8) -> ContainerId {
    ContainerId::from_bytes([seed; ContainerId::BYTE_LEN])
}

/// A content hash whose thirty-two bytes are all `seed`.
pub(in crate::control) fn content_hash(seed: u8) -> ContentHash {
    ContentHash::from_bytes([seed; ContentHash::BYTE_LEN])
}

/// What a payload records about one Container.
///
/// An even seed caches the provider's handle for the object and an odd one does
/// not, so a set of two covers both spellings of the optional field
/// (spec: CP-11).
pub(in crate::control) fn summary(seed: u8, kind: ContainerKind) -> ContainerSummary {
    ContainerSummary {
        id: container_id(seed),
        kind,
        ciphertext_hash: content_hash(seed),
        ciphertext_len: ciphertext_len(4096 + u64::from(seed)),
        object_ref: seed
            .is_multiple_of(2)
            .then(|| ObjectRef::new(format!("stored-{seed}"))),
    }
}

/// One entry-table element, laid at `offset` and `size` bytes long
/// (spec: FM-9).
pub(in crate::control) fn entry(path: &str, offset: u64, size: u64) -> EntryMetadata {
    EntryMetadata {
        path: entry_path(path),
        captured_path: entry_path(path),
        extent: entry_extent(offset, size),
        mtime: Mtime::from_unix_seconds(1_700_000_000),
        btime: None,
        hash: content_hash(0x5b),
        derived_from: None,
        mime: None,
    }
}

/// When the content of entry `number` of the Container `seed` names was
/// deposited (spec: FM-15, FM-16).
///
/// A different second for every Entry of a fixture, and none of them the
/// fixture's `mtime`, so a codec that wrote one Entry's time against another's,
/// or the modification time in its place, is caught.
pub(in crate::control) fn deposited_at(seed: u8, number: u32) -> DepositedAt {
    DepositedAt::from_unix_seconds(1_760_000_000 + i64::from(seed) * 1_000 + i64::from(number))
}

/// The Keyring commitment a commit at `generation` selects (spec: KL-3).
pub(in crate::control) fn keyring(number: u64) -> KeyringCommitment {
    KeyringCommitment::new(generation(number), 3, "beef")
        .expect("a lowercase hex digest and a non-zero count are a valid commitment")
}

/// The checkpoint an Index stands at once the head at `generation` is applied.
pub(in crate::control) fn checkpoint(number: u64) -> IndexCheckpoint<KeyringCommitment> {
    IndexCheckpoint::at_head(
        epoch(2),
        generation(number),
        Some(format!("minted-{number}")),
        keyring(number),
    )
}

/// The fields of a payload body, keyed by name, for a case that has to change
/// one of them.
///
/// The body travels under field numbers; this is the reader's translation of
/// them for the map kind `kind`, so a case speaks of fields the way the rule does
/// (spec: FM-9).
pub(in crate::control) fn body_map(
    payload: &ControlPayload,
    kind: &MapFields,
) -> Vec<(Value, Value)> {
    let value: Value =
        ciborium::from_reader(payload.body.as_slice()).expect("a payload body is CBOR");
    match field_numbers::from_wire(value, kind) {
        Value::Map(entries) => entries,
        other => panic!("a payload body is a map, found {other:?}"),
    }
}

/// A payload carrying the fields a case built by hand, each name `kind`
/// declares under its field number and any other map key — an unknown field
/// number, a text key — as the case wrote it.
pub(in crate::control) fn with_body_map(
    epoch: MasterKeyEpoch,
    fields: Vec<(Value, Value)>,
    kind: &MapFields,
) -> ControlPayload {
    with_raw_body(
        epoch,
        field_numbers::to_wire_lenient(Value::Map(fields), kind),
    )
}

/// A payload carrying exactly the map handed in, keys and all.
pub(in crate::control) fn with_raw_body(epoch: MasterKeyEpoch, body: Value) -> ControlPayload {
    let mut bytes = Vec::new();
    ciborium::into_writer(&body, &mut bytes).expect("a map of values serializes");
    ControlPayload::new(epoch, bytes)
}

/// The same payload with every field, at every level, carried under its name
/// as a text key rather than under its field number — the spelling a map keyed
/// by field names would have, which is no field's spelling (spec: FM-9).
pub(in crate::control) fn spelled_by_name(
    payload: &ControlPayload,
    kind: &MapFields,
) -> ControlPayload {
    let value: Value =
        ciborium::from_reader(payload.body.as_slice()).expect("a payload body is CBOR");
    with_raw_body(
        payload.master_key_epoch,
        field_numbers::from_wire(value, kind),
    )
}

/// The body exactly as it travels, field numbers and all.
pub(in crate::control) fn raw_body(payload: &ControlPayload) -> Vec<(Value, Value)> {
    let value: Value =
        ciborium::from_reader(payload.body.as_slice()).expect("a payload body is CBOR");
    match value {
        Value::Map(entries) => entries,
        other => panic!("a payload body is a map, found {other:?}"),
    }
}

/// The field names a payload body carries, in the order the encoder wrote them.
pub(in crate::control) fn body_keys(payload: &ControlPayload, kind: &MapFields) -> Vec<String> {
    body_map(payload, kind)
        .iter()
        .map(|(key, _)| key.as_text().expect("keys are names").to_owned())
        .collect()
}

/// The keys of one CBOR map, in the order they were written.
///
/// What a case reaches for once it has an element of an array field in hand —
/// an entry map, a Container map — and has to say which keys it carries.
pub(in crate::control) fn map_keys(map: &Value) -> Vec<&str> {
    map.as_map()
        .expect("this value is a CBOR map")
        .iter()
        .map(|(key, _)| key.as_text().expect("keys are text"))
        .collect()
}

/// The value one field of a map carries, for a case that has to change it.
pub(in crate::control) fn field<'a>(fields: &'a mut [(Value, Value)], key: &str) -> &'a mut Value {
    fields
        .iter_mut()
        .find(|(name, _)| name.as_text() == Some(key))
        .map(|(_, value)| value)
        .unwrap_or_else(|| panic!("the map carries no field {key:?}"))
}

/// The elements one array field of a map carries.
pub(in crate::control) fn array<'a>(
    fields: &'a mut [(Value, Value)],
    key: &str,
) -> &'a mut Vec<Value> {
    match field(fields, key) {
        Value::Array(items) => items,
        other => panic!("{key} is an array, found {other:?}"),
    }
}
