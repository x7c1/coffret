//! The whole-Keyring form of a Journal record (schema 4 and 5): one Keyring tuple, the
//! whole Keyring the commit selected (spec: FM-15).
//!
//! The form devices wrote before the segment form ([`super::segments`]), and
//! the form a reader of the segment form still takes, as "the live segments are
//! this one", so that a Library written before segments is read without a
//! rewrite. Its encoder stays for the fixtures that build such a Library.
//! Everything that spells the single tuple is here and nowhere else, so that
//! once no Library needs migrating this module goes in one piece.

use coffret_model::{Generation, JournalRecord, KeyringCommitment};

use super::body;
use crate::control::cbor::{write_body, Fields, MapBuilder, SCHEMA_FIELD};
use crate::control::ControlPayload;
use crate::error::Result;
use crate::field_numbers;

/// The schema this crate writes for a Journal record of the whole-Keyring form, and the
/// one that form's reader implements (spec: FM-15): 5, the first whose records
/// may carry `library_name`.
///
/// Not what a reader refuses below: that is
/// [`LOWEST_READ_SCHEMA`](super::LOWEST_READ_SCHEMA), so that a later build
/// writing a new field under a higher schema goes on reading the records
/// written before it. Nor what every record names in `required_schema`: that is
/// [`REQUIRED_SCHEMA_WRITTEN`], since the field this schema adds is one a
/// reader may go without.
pub(super) const SCHEMA: u64 = 5;

/// What every record of the whole-Keyring form names in `required_schema`: 4
/// (spec: FM-9, FM-15).
///
/// A reader that ignored `deposited_at` would hold a catalog without deposit
/// times and could commit records no reader of schema 4 accepts, so that field
/// is must-understand and every record says so. `library_name`, which schema 5
/// adds, is not: a reader that ignores it loses the Library's name and nothing
/// else, so a reader of schema 4 still applies every record faithfully and the
/// value stays 4.
const REQUIRED_SCHEMA_WRITTEN: u64 = 4;

const KEYRING_GENERATION: &str = "keyring_generation";
const KEYRING_REPLICA_COUNT: &str = "keyring_replica_count";
const KEYRING_SET_DIGEST: &str = "keyring_set_digest";

/// Serializes a Journal record of the whole-Keyring form to the payload a control object
/// carries (spec: FM-15).
///
/// The epoch comes off the record itself, so the payload the framing seals and
/// the record it was made from cannot name two different Master Keys
/// (spec: FM-13). The record's generation is the header's and appears nowhere
/// in here.
///
/// Every record names schema 4 in `required_schema`: `deposited_at` is
/// must-understand, so a reader of an earlier schema stops at the record
/// rather than holding a catalog without deposit times — and committing records
/// without them (spec: FM-9, FM-15). The same field covers `renames`, which an
/// earlier schema already had to understand. `library_name` is written where
/// the record carries a name and left out otherwise; a reader of schema 4
/// ignores it and loses only the name, so it raises `schema` and not
/// `required_schema`.
pub fn encode(record: &JournalRecord<KeyringCommitment>) -> Result<ControlPayload> {
    let mut map = MapBuilder::new();
    map.uint(SCHEMA_FIELD, SCHEMA);
    write_tuple(&mut map, record.keyring());
    body::write(&mut map, record)?;
    map.uint(super::REQUIRED_SCHEMA, REQUIRED_SCHEMA_WRITTEN);
    Ok(ControlPayload::new(
        record.master_key_epoch(),
        write_body(map.build(), &field_numbers::JOURNAL_RECORD)?,
    ))
}

/// Parses a Journal record of the whole-Keyring form out of the payload a control object
/// carried (spec: FM-15).
///
/// The reader implements schema 5, so a record of the segment form — which
/// names schema 6 in `required_schema`, since the Keyring segments it carries
/// are must-understand — is refused as needing a newer build
/// ([`Error::JournalRecordNeedsNewerBuild`](crate::Error::JournalRecordNeedsNewerBuild))
/// rather than read without its Keyring. A caller that reads either form reads
/// through [`decode_segmented_journal_record`](crate::decode_segmented_journal_record).
///
/// The rest is read as both forms spell it.
pub fn decode(
    payload: &ControlPayload,
    generation: Generation,
) -> Result<JournalRecord<KeyringCommitment>> {
    body::read(payload, generation, SCHEMA, |fields, _| read_tuple(fields))
}

/// The one Keyring tuple a record of the whole-Keyring form selects
/// (spec: CP-10, KL-3).
///
/// The digest travels as the lowercase hex text a replica's name carries it in
/// (spec: FM-12).
fn write_tuple(map: &mut MapBuilder, keyring: &KeyringCommitment) {
    map.uint(KEYRING_GENERATION, keyring.generation().get())
        .uint(KEYRING_REPLICA_COUNT, u64::from(keyring.replica_count()))
        .text(KEYRING_SET_DIGEST, keyring.set_digest());
}

/// The one Keyring tuple a record of the whole-Keyring form selects, read back.
pub(super) fn read_tuple(fields: &Fields<'_>) -> Result<KeyringCommitment> {
    Ok(KeyringCommitment::new(
        fields.generation(KEYRING_GENERATION)?,
        fields.u16(KEYRING_REPLICA_COUNT)?,
        &fields.text(KEYRING_SET_DIGEST)?,
    )?)
}
