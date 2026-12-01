//! The encoder and decoder of a whole Journal record (spec: FM-15).
//!
//! The two schema numbers are written here; what the record says about the
//! Keyring is spelled by [`super::keyring`], and everything else it carries by
//! [`super::body`].

use super::body;
use super::{REQUIRED_SCHEMA_WRITTEN, SCHEMA};
use crate::control::cbor::{write_body, MapBuilder, SCHEMA_FIELD};
use crate::control::ControlPayload;
use crate::error::Result;
use crate::field_numbers;
use coffret_model::{Generation, JournalRecord};

/// Serializes a Journal record to the payload a control object carries
/// (spec: FM-15).
///
/// The epoch comes off the record itself, so the payload the framing seals and
/// the record it was made from cannot name two different Master Keys
/// (spec: FM-13). The record's generation is the header's and appears nowhere
/// in here.
///
/// Every record names schema 6 in `required_schema`: the segments and
/// `deposited_at` are must-understand (spec: FM-9, FM-15).
pub fn encode(record: &JournalRecord) -> Result<ControlPayload> {
    let mut map = MapBuilder::new();
    map.uint(SCHEMA_FIELD, SCHEMA);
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
/// [`UnsupportedJournalRecordSchema`] before anything else it holds is
/// read.
///
/// What the record's segments do to the live ones before it is
/// [`LiveKeyringSegments::after`]'s to say, since that depends on the state the
/// record is applied to.
///
/// [`LiveKeyringSegments::after`]: coffret_model::LiveKeyringSegments::after
/// [`UnsupportedJournalRecordSchema`]: crate::Error::UnsupportedJournalRecordSchema
pub fn decode(payload: &ControlPayload, generation: Generation) -> Result<JournalRecord> {
    body::read(payload, generation)
}
