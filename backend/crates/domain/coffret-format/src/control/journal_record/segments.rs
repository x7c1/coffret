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
//! The record's encoder and decoder are here, and spell everything but the
//! Keyring through [`super::body`].

use ciborium::Value;
use coffret_model::{Generation, JournalRecord, KeyringSegmentChange};

use super::body::{self, malformed};
use super::{KEYRING_ADDED, KEYRING_REMOVED, REQUIRED_SCHEMA_WRITTEN, SCHEMA};
use crate::control::cbor::{write_body, MapBuilder, SCHEMA_FIELD};
use crate::control::{wire_keyring_segment, ControlPayload};
use crate::error::{Error, Result};
use crate::field_numbers;

/// Serializes a Journal record to the payload a control object carries
/// (spec: FM-15).
///
/// The epoch comes off the record itself, so the payload the framing seals and
/// the record it was made from cannot name two different Master Keys
/// (spec: FM-13). The record's generation is the header's and appears nowhere
/// in here.
///
/// `keyring_added` and `keyring_removed` are both written, empty where the
/// commit added or removed no segment, so one record has one encoding. Every
/// record names schema 6 in `required_schema`: the segments and `deposited_at`
/// are must-understand (spec: FM-9, FM-15). `library_name` is written where the
/// record carries a name and left out otherwise.
pub fn encode(record: &JournalRecord<KeyringSegmentChange>) -> Result<ControlPayload> {
    let change = record.keyring();
    let mut map = MapBuilder::new();
    map.uint(SCHEMA_FIELD, SCHEMA)
        .value(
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
    body::write(&mut map, record)?;
    map.uint(super::REQUIRED_SCHEMA, REQUIRED_SCHEMA_WRITTEN);
    Ok(ControlPayload::new(
        record.master_key_epoch(),
        write_body(map.build(), &field_numbers::JOURNAL_RECORD)?,
    ))
}

/// Parses a Journal record out of the payload a control object carried
/// (spec: FM-15).
///
/// The record carries `keyring_added` and `keyring_removed`, each in generation
/// order, and names 6 or above in `required_schema`. A record of a schema
/// below 6 — one naming a single Keyring tuple in place of the segments — is a
/// form this build no longer reads, and is refused as
/// [`Error::UnsupportedJournalRecordSchema`] before anything else it holds is
/// read.
///
/// What the record's segments do to the live ones before it is
/// [`LiveKeyringSegments::after`]'s to say, since that depends on the state the
/// record is applied to.
///
/// [`LiveKeyringSegments::after`]: coffret_model::LiveKeyringSegments::after
pub fn decode(
    payload: &ControlPayload,
    generation: Generation,
) -> Result<JournalRecord<KeyringSegmentChange>> {
    body::read(payload, generation, |fields| {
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
    })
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
