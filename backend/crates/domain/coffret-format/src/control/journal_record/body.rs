//! What both forms of a Journal record spell alike (spec: FM-15): everything
//! but the record's two schema numbers and what it says about the Keyring,
//! which the whole-Keyring form spells as one Keyring tuple ([`super::whole_keyring`])
//! and the segment form as the segments a commit added and removed
//! ([`super::segments`]).

use ciborium::Value;
use coffret_model::{
    ContainerAddition, ContainerId, DepositedAt, EntryMetadata, Generation, JournalRecord,
    LibraryName,
};

use super::rename;
use super::{
    ADDITIONS, ENTRIES, LIBRARY_NAME, LOWEST_READ_SCHEMA, NEXT_COMMIT_SLOT, PREV, REMOVALS,
    RENAMES, REQUIRED_SCHEMA, SNAPSHOT_SLOT,
};
use crate::control::cbor::{
    deserialization_failed, read_body, serialization_failed, Fields, MapBuilder, SCHEMA_FIELD,
};
use crate::control::wire_catalog_entry::WireCatalogEntry;
use crate::control::{wire_container, ControlPayload};
use crate::error::{Error, MalformedDetail, Result};
use crate::field_numbers;

/// Parses a Journal record out of the payload a control object carried
/// (spec: FM-15), reading what the record says about the Keyring with
/// `keyring` — the one part of the payload its two forms spell differently.
///
/// The generation is the one the object's own header declared: a record does
/// not repeat it, so the caller passes what the framing authenticated
/// (spec: FM-11). The epoch comes off the payload, where FM-13 puts it for
/// every kind.
///
/// `prev` is the record's own statement of the head it was built on, and it is
/// held against that authenticated generation here, so a replay follows the
/// chain out of the payload rather than out of the name the object was fetched
/// under (spec: FM-15).
///
/// The array orders are verified rather than restored, for the reason FM-15
/// gives. Of the rules FM-15 gives `renames`, this holds the ones the record
/// alone shows — the order, a path that is an Entry Path outside the reserved
/// derived namespace — and leaves the ones that need the catalog the record is
/// applied to to the Index that applies it.
///
/// `required_schema` is read before anything else the record holds, and a
/// record naming a schema above `implemented` is refused there with
/// [`Error::JournalRecordNeedsNewerBuild`]: never skipped, and never applied in
/// part with the fields this build does not know ignored (spec: FM-9, FM-15). A
/// record that names none there, or one below the lowest schema a reader
/// accepts, is malformed, since every writer of a record this build reads names
/// one at least that high. A record whose `schema` is below that lowest one is
/// refused as one this build does not read. `keyring` is told the record's
/// `schema` and `required_schema`, which decide which form the record is.
pub(super) fn read<K>(
    payload: &ControlPayload,
    generation: Generation,
    implemented: u64,
    keyring: impl FnOnce(&Fields<'_>, Schemas) -> Result<K>,
) -> Result<JournalRecord<K>> {
    let value = read_body(
        &payload.body,
        malformed_detail,
        &field_numbers::JOURNAL_RECORD,
    )?;
    let fields = Fields::of(&value, malformed)?;

    let schema = fields.uint(SCHEMA_FIELD)?;
    if schema < LOWEST_READ_SCHEMA {
        return Err(Error::UnsupportedJournalRecordSchema { schema });
    }
    let required = required_schema(&fields, generation, implemented)?;

    let additions = fields
        .array(ADDITIONS)?
        .iter()
        .enumerate()
        .map(|(index, value)| addition(index, &fields.map(value)?))
        .collect::<Result<Vec<_>>>()?;

    let removals = fields
        .array(REMOVALS)?
        .iter()
        .map(container_id)
        .collect::<Result<Vec<_>>>()?;

    // Absent on a record that renames nothing (spec: FM-15).
    let renames = match fields.get(RENAMES) {
        None => Vec::new(),
        Some(_) => fields
            .array(RENAMES)?
            .iter()
            .enumerate()
            .map(|(index, value)| rename::from_fields(index, &fields.map(value)?, malformed))
            .collect::<Result<Vec<_>>>()?,
    };

    // Absent on a record that gives the Library no name, which every record of
    // schema 4 is; held to a name's own rules where present (spec: FM-15).
    let library_name = fields
        .optional_text(LIBRARY_NAME)?
        .map(LibraryName::parse)
        .transpose()?;

    let prev = fields.optional_generation(PREV)?;
    let keyring = keyring(&fields, Schemas { schema, required })?;
    JournalRecord::new(
        generation,
        prev,
        payload.master_key_epoch,
        keyring,
        fields.optional_text(NEXT_COMMIT_SLOT)?,
        fields.optional_text(SNAPSHOT_SLOT)?,
        additions,
        removals,
    )
    .and_then(|record| record.with_renames(renames))
    .map(|record| record.with_library_name(library_name))
    .map_err(refused_record)
}

/// The two schema numbers a record states, which say which form it is.
#[derive(Debug, Clone, Copy)]
pub(super) struct Schemas {
    /// The record's `schema`.
    pub(super) schema: u64,
    /// The record's `required_schema`.
    pub(super) required: u64,
}

/// Serializes the fields both forms of a record spell alike — everything but
/// `schema`, `required_schema`, and what the record says about the Keyring —
/// into `map` (spec: FM-15).
///
/// `additions`, `removals`, and `renames` are written in the order the record
/// holds them, which is the order FM-15 fixes: putting them in it is
/// [`JournalRecord`]'s own business, and a writer whose collections arrive in
/// spool order sorts through its `canonical` rather than here. Sorting again
/// here would make this a second statement of that rule. `renames` is left out
/// where the record renames nothing, so a record without renames costs nothing
/// for them, and `library_name` where the record names nothing.
pub(super) fn write<K>(map: &mut MapBuilder, record: &JournalRecord<K>) -> Result<()> {
    map.optional_uint(PREV, record.prev().map(|generation| generation.get()))
        .optional_text(NEXT_COMMIT_SLOT, record.next_commit_slot())
        .optional_text(SNAPSHOT_SLOT, record.snapshot_slot())
        .value(
            ADDITIONS,
            Value::Array(
                record
                    .additions()
                    .iter()
                    .map(addition_value)
                    .collect::<Result<Vec<_>>>()?,
            ),
        )
        .value(
            REMOVALS,
            Value::Array(
                record
                    .removals()
                    .iter()
                    .map(|id| Value::Bytes(id.as_bytes().to_vec()))
                    .collect(),
            ),
        )
        .optional_text(
            LIBRARY_NAME,
            record.library_name().map(|name| name.as_str()),
        );
    if !record.renames().is_empty() {
        map.value(
            RENAMES,
            Value::Array(record.renames().iter().map(rename::to_value).collect()),
        );
    }
    Ok(())
}

/// One addition: the Container's five fields, then its entry table
/// (spec: CP-11).
///
/// The entry table keeps the order the Container's own meta section gives it,
/// which is the plaintext stream order FM-9 fixes — a copy of that table is
/// exactly what the record carries, so re-ordering it here would make the copy
/// disagree with the original. Each Entry carries its deposit time, which no
/// meta section holds (spec: FM-15).
fn addition_value(addition: &ContainerAddition) -> Result<Value> {
    let mut map = wire_container::to_map(addition.container());
    let entries = addition
        .entries()
        .iter()
        .zip(addition.deposit_times())
        .map(|(entry, deposited_at)| {
            Value::serialized(&WireCatalogEntry::new(entry, *deposited_at))
                .map_err(serialization_failed)
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(map.value(ENTRIES, Value::Array(entries)).build())
}

/// The schema the record says its reader must implement, held against the one
/// this reading implements (spec: FM-9, FM-15).
///
/// Above it, the record needs a newer build. Below the lowest schema a reader
/// accepts, or absent, the record is malformed: every record a reader accepts
/// names one at least that high, so a lower value is no state a writer
/// produces.
fn required_schema(fields: &Fields<'_>, generation: Generation, implemented: u64) -> Result<u64> {
    match fields.optional_uint(REQUIRED_SCHEMA)? {
        Some(required) if required > implemented => Err(Error::JournalRecordNeedsNewerBuild {
            generation,
            required,
            implemented,
        }),
        Some(required) if required >= LOWEST_READ_SCHEMA => Ok(required),
        found => Err(malformed(format!(
            "a record names {LOWEST_READ_SCHEMA} or above as its required_schema, found {}",
            found.map_or_else(|| "none".to_owned(), |required| required.to_string())
        ))),
    }
}

/// The record's own refusal, in this crate's vocabulary (spec: FM-15).
///
/// Two of the rules the constructor holds have had a name here since before it
/// did, and a reader that already tells `prev` apart from an array out of order
/// keeps telling them apart. The rest arrive as the model's refusal, which
/// names what it refused.
fn refused_record(error: coffret_model::Error) -> Error {
    match error {
        coffret_model::Error::JournalRecordPredecessorMismatch { generation, prev } => {
            Error::JournalRecordPrevMismatch { generation, prev }
        }
        coffret_model::Error::CollectionOutOfCanonicalOrder { collection, index } => {
            Error::ControlPayloadOutOfOrder {
                array: collection,
                index,
            }
        }
        other => Error::Model(other),
    }
}

/// One addition: the Container's five fields, plus the entry table beside them.
///
/// What makes the table an entry table — that it holds an Entry at all, and
/// that its Entries tile the Container's plaintext stream — is the aggregate's
/// own rule, so the values are handed to its constructor rather than checked
/// here (spec: FM-9, FM-10).
fn addition(index: usize, fields: &Fields<'_>) -> Result<ContainerAddition> {
    let container = wire_container::from_fields(fields, malformed)?;
    let (entries, deposit_times) = fields
        .array(ENTRIES)?
        .iter()
        .map(entry)
        .collect::<Result<(Vec<_>, Vec<_>)>>()?;

    ContainerAddition::new(container, entries, deposit_times)
        .map_err(|error| refused_addition(index, error))
}

/// One addition's own refusal, placed in the array it came out of.
///
/// The aggregate names the Entry; which addition that Entry was in is what this
/// layer knows, and a reader looking at a payload needs both.
fn refused_addition(addition: usize, error: coffret_model::Error) -> Error {
    match error {
        coffret_model::Error::AdditionWithoutEntries => Error::AdditionWithoutEntries { addition },
        coffret_model::Error::AdditionEntriesDoNotTile {
            entry,
            expected,
            found,
        } => Error::AdditionEntriesDoNotTile {
            addition,
            entry,
            expected,
            found,
        },
        coffret_model::Error::AdditionNamesOnePathTwice { entry } => {
            Error::AdditionNamesOnePathTwice { addition, entry }
        }
        other => Error::Model(other),
    }
}

/// One element of an entry table, read in the catalog's spelling, with the
/// deposit time it carries (spec: FM-15).
fn entry(value: &Value) -> Result<(EntryMetadata, DepositedAt)> {
    value
        .deserialized::<WireCatalogEntry>()
        .map_err(|error| deserialization_failed(error, malformed_detail))?
        .to_catalog(malformed)
}

fn container_id(value: &Value) -> Result<ContainerId> {
    match value {
        Value::Bytes(bytes) => Ok(ContainerId::from_slice(bytes)?),
        other => Err(malformed(format!(
            "a removal is a byte string, found {}",
            crate::control::cbor::describe(other)
        ))),
    }
}

/// What a field of the wrong shape in this schema is reported as.
pub(super) fn malformed(detail: String) -> Error {
    malformed_detail(MalformedDetail::Written(detail))
}

/// The same variant over either provenance of its detail, for the readers that
/// decode as well as inspect.
fn malformed_detail(detail: MalformedDetail) -> Error {
    Error::MalformedJournalRecord { detail }
}
