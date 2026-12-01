//! What a Journal record says about the Keyring (spec: FM-15): the Keyring
//! segments the commit added and the ones it removed.
//!
//! A segment is a Keyring generation holding the elements of the Containers one
//! commit added (spec: FM-17), so a commit writes and reads back what it added
//! rather than the whole key table. `keyring_added` carries each added
//! segment's adoption tuple, in generation order; `keyring_removed` carries the
//! generations of the segments it removed, in order. A generation names one
//! live segment (spec: KL-10), so a removal needs nothing more, and the tuple it
//! would otherwise repeat is already in the live list it is taken out of.
//!
//! A record may add and remove in one commit: that is how a segment is replaced
//! — the one holding a Container whose envelope becomes a key-lost marker, or
//! one that lost every replica — by a segment with the current elements.
//!
//! The record's encoder and decoder are [`super::codec`]'s, and reach this
//! module through [`super::body`].

use ciborium::Value;
use coffret_model::{Generation, KeyringSegmentChange};

use super::body::malformed;
use super::{KEYRING_ADDED, KEYRING_REMOVED};
use crate::control::cbor::{Fields, MapBuilder};
use crate::control::wire_keyring_segment;
use crate::error::{Error, Result};

/// Writes `keyring_added` and `keyring_removed` into `map`, both of them, empty
/// where the commit added or removed no segment, so one record has one
/// encoding (spec: FM-15).
pub(super) fn write(map: &mut MapBuilder, change: &KeyringSegmentChange) {
    map.value(
        KEYRING_ADDED,
        Value::Array(
            change
                .added()
                .iter()
                .map(wire_keyring_segment::to_value)
                .collect(),
        ),
    )
    .value(
        KEYRING_REMOVED,
        Value::Array(
            change
                .removed()
                .iter()
                .map(|generation| Value::from(generation.get()))
                .collect(),
        ),
    );
}

/// Reads `keyring_added` and `keyring_removed`, each held to generation order
/// (spec: FM-15).
pub(super) fn read(fields: &Fields<'_>) -> Result<KeyringSegmentChange> {
    let added = fields
        .array(KEYRING_ADDED)?
        .iter()
        .map(|value| wire_keyring_segment::from_fields(&fields.map(value)?))
        .collect::<Result<Vec<_>>>()?;
    let removed = fields
        .array(KEYRING_REMOVED)?
        .iter()
        .map(removed_generation)
        .collect::<Result<Vec<_>>>()?;
    KeyringSegmentChange::new(added, removed).map_err(refused_order)
}

/// One element of `keyring_removed`: a generation the format admits.
fn removed_generation(value: &Value) -> Result<Generation> {
    crate::control::cbor::as_bounded_uint(value)
        .and_then(|number| Generation::new(number).ok())
        .ok_or_else(|| {
            malformed(format!(
                "a removed Keyring segment is a generation, found {}",
                crate::control::cbor::describe(value)
            ))
        })
}

/// An out-of-order segment list, in this crate's vocabulary for an array out of
/// its canonical order (spec: FM-15).
fn refused_order(error: coffret_model::Error) -> Error {
    match error {
        coffret_model::Error::CollectionOutOfCanonicalOrder { collection, index } => {
            Error::ControlPayloadOutOfOrder {
                array: collection,
                index,
            }
        }
        other => Error::Model(other),
    }
}
