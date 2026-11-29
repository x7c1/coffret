//! What every form of Index Snapshot spells alike (spec: FM-16): the fields of
//! the checkpoint beside the Keyring, the activation fields, and the
//! `containers` and `entries` arrays — which a whole Snapshot carries for the
//! whole Library and a piece carries for its range, an Entry's `container`
//! indexing the `containers` of the object it is in.
//!
//! The whole form ([`super::index_snapshot`]), the manifest
//! ([`super::snapshot_manifest`]), and the piece ([`super::snapshot_piece`])
//! each read and write their own map through these, so the rules they share
//! are stated once and the whole form can go without taking any of them along.

use std::collections::BTreeMap;

use ciborium::Value;
use coffret_model::{ContainerId, ContainerSummary, EntryLocation, Generation};

use super::cbor::{deserialization_failed, entry_number, serialization_failed, Fields, MapBuilder};
use super::wire_catalog_entry::WireCatalogEntry;
use super::{wire_container, SnapshotActivation};
use crate::error::{Error, MalformedDetail, Result};

pub(super) const HEAD_GENERATION: &str = "head_generation";
pub(super) const JOURNAL_GENERATION: &str = "journal_generation";
pub(super) const NEXT_COMMIT_SLOT: &str = "next_commit_slot";
pub(super) const CONTAINERS: &str = "containers";
pub(super) const ENTRIES: &str = "entries";
pub(super) const LIBRARY_NAME: &str = "library_name";
pub(super) const REQUIRED_SCHEMA: &str = "required_schema";
const CONTAINER: &str = "container";
const ENTRY: &str = "entry";
const BASE_HEAD_GENERATION: &str = "base_head_generation";
const ACTIVATION_SLOT: &str = "activation_slot";

/// A Snapshot's own refusal, in this crate's vocabulary (spec: CK-1, FM-16).
///
/// The order and the dangling Container already have names here, and a reader
/// that told them apart before keeps telling them apart.
pub(super) fn refused_content(error: coffret_model::Error) -> Error {
    match error {
        coffret_model::Error::CollectionOutOfCanonicalOrder { collection, index } => {
            Error::ControlPayloadOutOfOrder {
                array: collection,
                index,
            }
        }
        coffret_model::Error::SnapshotEntryWithoutContainer {
            entry,
            container_id,
        } => Error::SnapshotEntryWithoutContainer {
            entry,
            container_id,
        },
        coffret_model::Error::SnapshotNamesOneEntryTwice {
            entry,
            container_id,
            entry_number,
        } => Error::SnapshotNamesOneEntryTwice {
            entry,
            container_id,
            entry_number,
        },
        coffret_model::Error::CheckpointJournalAheadOfHead {
            head_generation,
            journal_generation,
        } => Error::CheckpointJournalAheadOfHead {
            head_generation,
            journal_generation,
        },
        other => Error::Model(other),
    }
}

/// Writes the activation fields, where `activation` is set (spec: FM-16,
/// MR-2).
pub(super) fn write_activation(map: &mut MapBuilder, activation: Option<&SnapshotActivation>) {
    if let Some(activation) = activation {
        map.uint(BASE_HEAD_GENERATION, activation.base_head_generation.get())
            .optional_text(ACTIVATION_SLOT, activation.activation_slot.as_deref());
    }
}

/// The activation fields, checked against the kind the header declared and the
/// head this Snapshot takes (spec: FM-16, MR-2).
pub(super) fn read_activation(
    fields: &Fields<'_>,
    activating: bool,
    head_generation: Generation,
) -> Result<Option<SnapshotActivation>> {
    if !activating {
        for field in [BASE_HEAD_GENERATION, ACTIVATION_SLOT] {
            if fields.get(field).is_some() {
                return Err(Error::ActivationFieldOnOrdinarySnapshot { field });
            }
        }
        return Ok(None);
    }
    let base_head_generation = fields.optional_generation(BASE_HEAD_GENERATION)?.ok_or(
        Error::ActivationSnapshotFieldMissing {
            field: BASE_HEAD_GENERATION,
        },
    )?;
    if base_head_generation >= head_generation {
        return Err(Error::ActivationBaseHeadNotEarlier {
            head_generation,
            base_head_generation,
        });
    }
    Ok(Some(SnapshotActivation {
        base_head_generation,
        activation_slot: fields.optional_text(ACTIVATION_SLOT)?,
    }))
}

/// `containers` and `entries` as the map they ride in carries them, in the
/// order the caller holds them (spec: FM-16).
///
/// The caller holds the Container ID and Entry Path orders FM-16 fixes already,
/// through the value it built them into, so nothing is sorted here.
pub(super) fn write_catalog(
    map: &mut MapBuilder,
    containers: &[ContainerSummary],
    entries: &[EntryLocation],
) -> Result<()> {
    let positions: BTreeMap<ContainerId, u64> = containers
        .iter()
        .enumerate()
        .map(|(position, container)| (container.id, position as u64))
        .collect();
    map.value(
        CONTAINERS,
        Value::Array(
            containers
                .iter()
                .map(|container| wire_container::to_map(container).build())
                .collect(),
        ),
    )
    .value(
        ENTRIES,
        Value::Array(
            entries
                .iter()
                .enumerate()
                .map(|(index, location)| entry_value(index, location, &positions))
                .collect::<Result<Vec<_>>>()?,
        ),
    );
    Ok(())
}

/// `containers` and `entries` read back out of the map they ride in
/// (spec: FM-16), each `container` index resolved against the `containers` of
/// that same map.
///
/// `malformed` and `malformed_detail` are the refusals of whichever schema is
/// reading.
pub(super) fn read_catalog(
    fields: &Fields<'_>,
    malformed: fn(String) -> Error,
    malformed_detail: fn(MalformedDetail) -> Error,
) -> Result<(Vec<ContainerSummary>, Vec<EntryLocation>)> {
    let containers = fields
        .array(CONTAINERS)?
        .iter()
        .map(|value| wire_container::from_fields(&fields.map(value)?, malformed))
        .collect::<Result<Vec<ContainerSummary>>>()?;

    let entries = fields
        .array(ENTRIES)?
        .iter()
        .enumerate()
        .map(|(index, value)| {
            read_entry(
                index,
                value,
                fields,
                &containers,
                malformed,
                malformed_detail,
            )
        })
        .collect::<Result<Vec<_>>>()?;
    Ok((containers, entries))
}

/// One Entry: the catalog's entry map, plus the index of its Container and its
/// entry number there (spec: FM-16).
fn entry_value(
    index: usize,
    location: &EntryLocation,
    positions: &BTreeMap<ContainerId, u64>,
) -> Result<Value> {
    // Every Entry names a Container the content lists, which the value the
    // caller built held when it was built (spec: FM-16), so nothing here
    // states that rule a second time. What is left is a lookup that has to
    // answer something, and the rule it leans on belongs to another crate: an
    // encoder a server calls reports a value it cannot write rather than
    // taking the process down over it.
    let Some(container) = positions.get(&location.container_id).copied() else {
        return Err(Error::SnapshotEntryWithoutContainer {
            entry: index,
            container_id: location.container_id,
        });
    };
    let mut fields = match Value::serialized(&WireCatalogEntry::new(
        &location.entry,
        location.deposited_at,
    ))
    .map_err(serialization_failed)?
    {
        Value::Map(fields) => fields,
        // `WireCatalogEntry` is a struct, so serde has only one shape to write it in.
        other => unreachable!("an entry map serialized to {other:?}"),
    };
    fields.push((Value::Text(CONTAINER.to_owned()), Value::from(container)));
    fields.push((
        Value::Text(ENTRY.to_owned()),
        Value::from(location.entry_number.get()),
    ));
    Ok(Value::Map(fields))
}

/// One Entry: the catalog's entry map, plus the Container it names by index and
/// its entry number in that Container (spec: FM-16).
fn read_entry(
    index: usize,
    value: &Value,
    outer: &Fields<'_>,
    containers: &[ContainerSummary],
    malformed: fn(String) -> Error,
    malformed_detail: fn(MalformedDetail) -> Error,
) -> Result<EntryLocation> {
    let fields = outer.map(value)?;
    let container = fields.uint(CONTAINER)?;
    let position = usize::try_from(container)
        .ok()
        .filter(|position| *position < containers.len());
    let Some(position) = position else {
        return Err(Error::DanglingContainerIndex {
            entry: index,
            container,
            containers: containers.len(),
        });
    };
    let entry_number = entry_number(&fields, ENTRY, malformed)?;
    // `container` and `entry` are the Snapshot's own fields and no part of the
    // entry map, and `WireCatalogEntry` ignores what it does not know, so the
    // whole map is handed over as it stands.
    let (entry, deposited_at) = value
        .deserialized::<WireCatalogEntry>()
        .map_err(|error| deserialization_failed(error, malformed_detail))?
        .to_catalog(malformed)?;
    Ok(EntryLocation {
        container_id: containers[position].id,
        entry_number,
        entry,
        deposited_at,
    })
}
