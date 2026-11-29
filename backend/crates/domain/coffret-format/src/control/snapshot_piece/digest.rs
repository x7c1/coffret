use ciborium::Value;
use coffret_model::lowercase_hex;

use crate::control::ControlPayload;
use crate::error::{CborEncodeFailure, Error, MalformedDetail, Result};
use crate::malformed_cbor::malformed_cbor;
use crate::purpose::Purpose;
use crate::purpose_key::PurposeKey;

/// The digest a piece's name carries and its manifest names it by
/// (spec: FM-12, FM-16).
///
/// It is the BLAKE3-256 keyed hash, under the piece-name key `name_key`
/// (spec: KD-4), of the piece's payload map as the deterministic CBOR encoding
/// RFC 8949 §4.2.1 defines — definite lengths, shortest-form arguments, and
/// every map's keys ordered by their encoded bytes — without `master_key_epoch`,
/// which the framing carries and the key already binds: a key is derived from
/// one epoch's Master Key. It is spelled as 64 lowercase hex characters.
///
/// Keyed, so that the Storage provider, which sees every name, cannot confirm a
/// guess at what a piece holds by digesting the guess: without the Master Key
/// there is no key to digest it under. A rotation draws a new Master Key
/// (spec: KD-1), so every piece the new epoch writes has a new digest and a new
/// name, and no name says that two epochs' pieces hold the same content.
///
/// The map is taken as the payload carries it, fields this build does not know
/// included, and re-encoded deterministically, so a reader digests what a
/// writer of a later schema wrote and lands on that writer's digest — and two
/// writers spelling one map differently (a reader takes any valid CBOR spelling,
/// spec: FM-9) land on one digest. One content therefore has one digest.
pub fn digest(name_key: &PurposeKey, payload: &ControlPayload) -> Result<String> {
    let key = name_key.require(Purpose::IndexSnapshotPieceName)?;
    let mut remaining = payload.body.as_slice();
    let value: Value = ciborium::from_reader(&mut remaining)
        .map_err(|error| malformed_cbor(error, malformed_detail))?;
    let mut bytes = Vec::new();
    ciborium::into_writer(&deterministic(value), &mut bytes).map_err(|error| {
        Error::ControlPayloadEncodeFailed {
            cause: CborEncodeFailure::writing(error),
        }
    })?;
    Ok(lowercase_hex::encode(
        blake3::keyed_hash(key, &bytes).as_bytes(),
    ))
}

/// `value` with every map's entries ordered by the encoded bytes of their keys
/// (RFC 8949 §4.2.1), at every level.
///
/// ciborium already writes definite lengths and shortest-form arguments, so the
/// key order is the one choice left to a serializer, and this makes it.
fn deterministic(value: Value) -> Value {
    match value {
        Value::Map(entries) => {
            let mut entries: Vec<(Vec<u8>, Value, Value)> = entries
                .into_iter()
                .map(|(key, value)| {
                    let key = deterministic(key);
                    let mut encoded = Vec::new();
                    // A value ciborium just read is one it can write.
                    ciborium::into_writer(&key, &mut encoded)
                        .expect("a decoded CBOR key encodes again");
                    (encoded, key, deterministic(value))
                })
                .collect();
            entries.sort_by(|left, right| left.0.cmp(&right.0));
            Value::Map(
                entries
                    .into_iter()
                    .map(|(_, key, value)| (key, value))
                    .collect(),
            )
        }
        Value::Array(items) => Value::Array(items.into_iter().map(deterministic).collect()),
        Value::Tag(tag, inner) => Value::Tag(tag, Box::new(deterministic(*inner))),
        other => other,
    }
}

fn malformed_detail(detail: MalformedDetail) -> Error {
    Error::MalformedSnapshotPiece { detail }
}
