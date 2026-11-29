//! The segment form of a Journal record (schema 6): the Keyring segments the
//! commit added and the ones it removed, in place of one Keyring tuple
//! (spec: FM-15).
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
//! The reader here takes both forms. A record of the whole-Keyring form reads as the one
//! Keyring tuple it names, which [`LiveKeyringSegments::after`] reads as "the
//! live segments are this one", so the caller holds one value whichever form a
//! record was written in.
//!
//! [`LiveKeyringSegments::after`]: coffret_model::LiveKeyringSegments::after

use ciborium::Value;
use coffret_model::{Generation, JournalRecord, KeyringSegmentChange, KeyringSelection};

use super::body::{self, malformed, Schemas};
use super::whole_keyring;
use super::{KEYRING_ADDED, KEYRING_REMOVED};
use crate::control::cbor::{write_body, MapBuilder, SCHEMA_FIELD};
use crate::control::{wire_keyring_segment, ControlPayload};
use crate::error::{Error, Result};
use crate::field_numbers;

/// The schema this crate writes for a Journal record of the segment form, and
/// the one this reader implements (spec: FM-15): 6, the first whose records
/// carry `keyring_added` and `keyring_removed` in place of one Keyring tuple.
pub(super) const SCHEMA: u64 = 6;

/// What every record of the segment form names in `required_schema`: 6
/// (spec: FM-9, FM-15).
///
/// The segments are must-understand: a reader that ignored them would hold no
/// Keyring for the commit at all, and one of an earlier schema reads a single
/// tuple the record does not carry. Naming 6 makes such a reader stop at the
/// record as needing a newer build rather than refuse it as malformed.
const REQUIRED_SCHEMA_WRITTEN: u64 = 6;

/// Serializes a Journal record of the segment form to the payload a control
/// object carries (spec: FM-15).
///
/// Everything but the Keyring is spelled as the whole-Keyring form spells it, and
/// `keyring_added` and `keyring_removed` are both written, empty where the
/// commit added or removed no segment, so one record has one encoding.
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

/// Parses a Journal record of either form out of the payload a control object
/// carried (spec: FM-15).
///
/// A record of schema 6 or above is the segment form: it carries
/// `keyring_added` and `keyring_removed`, each in generation order, and names 6
/// or above in `required_schema` — a lower one is malformed, since the segments
/// are must-understand. A record of schema 4 or 5 is the whole-Keyring form, read as the
/// one tuple it names, as
/// [`decode_journal_record`](crate::decode_journal_record) reads it. Which form
/// a record is follows from its `schema` alone, so a record carrying both
/// spellings is read as its schema says and the other is ignored as any
/// unknown field is (spec: FM-9).
///
/// The rest is read as both forms spell it; what the record's segments do to the
/// live ones before it is [`LiveKeyringSegments::after`]'s to say, since that
/// depends on the state the record is applied to.
///
/// [`LiveKeyringSegments::after`]: coffret_model::LiveKeyringSegments::after
pub fn decode(
    payload: &ControlPayload,
    generation: Generation,
) -> Result<JournalRecord<KeyringSelection>> {
    body::read(payload, generation, SCHEMA, |fields, schemas| {
        let Schemas { schema, required } = schemas;
        if schema < SCHEMA {
            return Ok(KeyringSelection::Whole(whole_keyring::read_tuple(fields)?));
        }
        if required < REQUIRED_SCHEMA_WRITTEN {
            return Err(malformed(format!(
                "a record of schema {schema} names {REQUIRED_SCHEMA_WRITTEN} or above as its required_schema, found {required}"
            )));
        }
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
        Ok(KeyringSelection::Segments(
            KeyringSegmentChange::new(added, removed).map_err(refused_order)?,
        ))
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
