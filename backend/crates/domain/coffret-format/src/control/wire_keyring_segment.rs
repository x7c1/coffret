//! The map one Keyring segment's adoption tuple is recorded with, which a
//! Journal record's `keyring_added` and an Index Snapshot manifest's
//! `keyring_segments` spell identically (spec: FM-15, FM-16).
//!
//! The tuple is a whole Keyring generation's, field for field — generation,
//! replica count, and set digest, the digest as the lowercase hex text a
//! replica's name carries it in (spec: FM-12) — because a segment is a Keyring
//! generation like any other (spec: FM-17). Only the field names lose the
//! `keyring_` prefix a record's single tuple carries, since inside an element of
//! a list of segments there is nothing else they could be about.

use ciborium::Value;
use coffret_model::KeyringCommitment;

use super::cbor::{Fields, MapBuilder};
use crate::error::Result;

const GENERATION: &str = "generation";
const REPLICA_COUNT: &str = "replica_count";
const SET_DIGEST: &str = "set_digest";

/// One segment's adoption tuple as the map both payloads carry.
pub(super) fn to_value(segment: &KeyringCommitment) -> Value {
    MapBuilder::new()
        .uint(GENERATION, segment.generation().get())
        .uint(REPLICA_COUNT, u64::from(segment.replica_count()))
        .text(SET_DIGEST, segment.set_digest())
        .build()
}

/// One segment's adoption tuple read back.
///
/// A field of the wrong shape is the malformed payload of whichever schema
/// `fields` reads; a count of zero or a digest that is not lowercase hex is the
/// model's refusal, as it is for a record's single tuple.
pub(super) fn from_fields(fields: &Fields<'_>) -> Result<KeyringCommitment> {
    Ok(KeyringCommitment::new(
        fields.generation(GENERATION)?,
        fields.u16(REPLICA_COUNT)?,
        &fields.text(SET_DIGEST)?,
    )?)
}
