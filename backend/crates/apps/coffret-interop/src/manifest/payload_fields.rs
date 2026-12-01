//! What a manifest states about a control object's payload
//! (spec: FM-15, FM-16, FM-17).
//!
//! A fixture's control payload is produced by `coffret-format`'s encoder, and
//! the expectation it is checked against cannot come from the same place — an
//! expectation read back out of the object under test would agree with any bug
//! that object carries. So the field names, the nesting, and the orders are
//! written out again here, from the domain values the fixture was built from,
//! and nothing in this module consults the encoder.
//!
//! The values themselves are the fixture's own content rather than anything the
//! format derives, which is why the manifest may state them at all: a Container
//! ID, an `mtime`, a slot token are what the fixture put in, not what encoding
//! it computed.
//!
//! The orders are read off the domain values rather than re-imposed here: the
//! aggregates hold their collections in the order FM-15, FM-16, and FM-17 give
//! them, and a manifest that sorted them again would be stating its own answer
//! rather than the fixture's.

use coffret_format::{IndexSnapshotManifest, IndexSnapshotPayload, SnapshotPiece};
use coffret_model::{
    ContainerKeyStatus, ContainerKind, ContainerSummary, DepositedAt, EntryLocation, EntryMetadata,
    JournalRecord, KeyTable, KeyringCommitment, KeyringSegmentChange,
};

use super::{BodyField, BodyValue};

/// The fields FM-15 gives the payload of `record`, a record of the
/// whole-Keyring form, naming one Keyring tuple.
pub fn journal_record_fields(record: &JournalRecord<KeyringCommitment>) -> Vec<BodyField> {
    let mut fields = vec![BodyField::uint("schema", 5)];
    fields.push(BodyField::uint(
        "keyring_generation",
        record.keyring().generation().get(),
    ));
    fields.push(BodyField::uint(
        "keyring_replica_count",
        u64::from(record.keyring().replica_count()),
    ));
    fields.push(BodyField::text(
        "keyring_set_digest",
        record.keyring().set_digest(),
    ));
    record_body_fields(&mut fields, record);
    // And the schema a reader needs to apply the record, which every record
    // names: its deposit times are must-understand (spec: FM-9, FM-15). The
    // Library's name is not, so it leaves the value at 4.
    fields.push(BodyField::uint("required_schema", 4));
    fields
}

/// The fields FM-15 gives the payload of `record`, a record of the segment
/// form naming the Keyring segments its commit added and removed.
///
/// The removed segments travel by generation alone, and both lists are written
/// whether or not they are empty.
pub fn segmented_journal_record_fields(
    record: &JournalRecord<KeyringSegmentChange>,
) -> Vec<BodyField> {
    let change = record.keyring();
    let mut fields = vec![
        BodyField::uint("schema", 6),
        BodyField::array(
            "keyring_added",
            change.added().iter().map(segment_value).collect(),
        ),
        BodyField::array(
            "keyring_removed",
            change
                .removed()
                .iter()
                .map(|generation| BodyValue::Uint {
                    value: generation.get(),
                })
                .collect(),
        ),
    ];
    record_body_fields(&mut fields, record);
    // The segments are must-understand, so the record names their schema.
    fields.push(BodyField::uint("required_schema", 6));
    fields
}

/// One Keyring segment's adoption tuple (spec: FM-15, FM-16).
fn segment_value(segment: &KeyringCommitment) -> BodyValue {
    BodyValue::Map {
        value: vec![
            BodyField::uint("generation", segment.generation().get()),
            BodyField::uint("replica_count", u64::from(segment.replica_count())),
            BodyField::text("set_digest", segment.set_digest()),
        ],
    }
}

/// The fields both forms of a record spell alike (spec: FM-15).
fn record_body_fields<K>(fields: &mut Vec<BodyField>, record: &JournalRecord<K>) {
    if let Some(prev) = record.prev() {
        fields.push(BodyField::uint("prev", prev.get()));
    }
    if let Some(slot) = record.next_commit_slot() {
        fields.push(BodyField::text("next_commit_slot", slot));
    }
    if let Some(slot) = record.snapshot_slot() {
        fields.push(BodyField::text("snapshot_slot", slot));
    }
    fields.push(BodyField::array(
        "additions",
        record
            .additions()
            .iter()
            .map(|addition| {
                let mut map = container_fields(addition.container());
                map.push(BodyField::array(
                    "entries",
                    addition
                        .entries()
                        .iter()
                        .zip(addition.deposit_times())
                        .map(|(entry, deposited_at)| BodyValue::Map {
                            value: entry_fields(entry, *deposited_at),
                        })
                        .collect(),
                ));
                BodyValue::Map { value: map }
            })
            .collect(),
    ));
    fields.push(BodyField::array(
        "removals",
        record
            .removals()
            .iter()
            .map(|id| BodyValue::Bytes {
                value: crate::hex::encode(id.as_bytes()),
            })
            .collect(),
    ));
    // Left out where the record renames nothing, as the encoder leaves it.
    if !record.renames().is_empty() {
        fields.push(BodyField::array(
            "renames",
            record
                .renames()
                .iter()
                .map(|rename| BodyValue::Map {
                    value: vec![
                        BodyField::bytes("container", rename.container_id().as_bytes()),
                        BodyField::uint("entry", u64::from(rename.entry_number().get())),
                        BodyField::text("path", rename.path().as_str()),
                    ],
                })
                .collect(),
        ));
    }
    // Left out where the record names nothing, as the encoder leaves it.
    if let Some(name) = record.library_name() {
        fields.push(BodyField::text("library_name", name.as_str()));
    }
}

/// The fields FM-16 gives the payload of `snapshot`.
pub fn index_snapshot_fields(snapshot: &IndexSnapshotPayload) -> Vec<BodyField> {
    let checkpoint = snapshot.content.checkpoint();
    let containers = snapshot.content.containers();

    let mut fields = vec![
        BodyField::uint("schema", 5),
        BodyField::uint("head_generation", checkpoint.head_generation().get()),
        BodyField::uint("journal_generation", checkpoint.journal_generation().get()),
    ];
    if let Some(slot) = checkpoint.next_commit_slot() {
        fields.push(BodyField::text("next_commit_slot", slot));
    }
    fields.push(BodyField::uint(
        "keyring_generation",
        checkpoint.keyring().generation().get(),
    ));
    fields.push(BodyField::uint(
        "keyring_replica_count",
        u64::from(checkpoint.keyring().replica_count()),
    ));
    fields.push(BodyField::text(
        "keyring_set_digest",
        checkpoint.keyring().set_digest(),
    ));
    catalog_fields(&mut fields, containers, snapshot.content.entries());
    // Left out where the records it checkpoints never named the Library.
    if let Some(name) = snapshot.content.library_name() {
        fields.push(BodyField::text("library_name", name.as_str()));
    }

    // The two fields an activation Snapshot carries and an ordinary one may not
    // (spec: MR-2). `adopted_from` has no field here at all, whichever kind
    // this is: a Snapshot carries no device state (spec: CK-7).
    if let Some(activation) = &snapshot.activation {
        fields.push(BodyField::uint(
            "base_head_generation",
            activation.base_head_generation.get(),
        ));
        if let Some(slot) = &activation.activation_slot {
            fields.push(BodyField::text("activation_slot", slot));
        }
    }
    fields
}

/// The fields FM-16 gives the payload of a piece of an Index Snapshot: its
/// Containers and its Entries, each Entry's `container` indexing the piece's
/// own `containers`.
pub fn snapshot_piece_fields(piece: &SnapshotPiece) -> Vec<BodyField> {
    let mut fields = vec![BodyField::uint("schema", 1)];
    catalog_fields(&mut fields, piece.containers(), piece.entries());
    fields
}

/// The fields FM-16 gives the payload of an Index Snapshot manifest: the
/// checkpoint with its live Keyring segments, the pieces, and the Library name.
pub fn snapshot_manifest_fields(manifest: &IndexSnapshotManifest) -> Vec<BodyField> {
    let checkpoint = manifest.checkpoint();
    let mut fields = vec![
        BodyField::uint("schema", 6),
        BodyField::uint("head_generation", checkpoint.head_generation().get()),
        BodyField::uint("journal_generation", checkpoint.journal_generation().get()),
    ];
    if let Some(slot) = checkpoint.next_commit_slot() {
        fields.push(BodyField::text("next_commit_slot", slot));
    }
    fields.push(BodyField::array(
        "keyring_segments",
        checkpoint
            .keyring()
            .segments()
            .iter()
            .map(segment_value)
            .collect(),
    ));
    fields.push(BodyField::array(
        "pieces",
        manifest
            .pieces()
            .iter()
            .map(|piece| BodyValue::Map {
                value: vec![
                    BodyField::text("first_path", piece.first_path().as_str()),
                    BodyField::uint("generation", piece.generation().get()),
                    BodyField::text("digest", piece.digest()),
                    BodyField::uint("entry_count", piece.entry_count()),
                ],
            })
            .collect(),
    ));
    if let Some(name) = manifest.library_name() {
        fields.push(BodyField::text("library_name", name.as_str()));
    }
    // The pieces and the segments are must-understand (spec: FM-9, FM-16).
    fields.push(BodyField::uint("required_schema", 6));
    if let Some(activation) = manifest.activation() {
        fields.push(BodyField::uint(
            "base_head_generation",
            activation.base_head_generation.get(),
        ));
        if let Some(slot) = &activation.activation_slot {
            fields.push(BodyField::text("activation_slot", slot));
        }
    }
    fields
}

/// `containers` and `entries` as a whole Snapshot and a piece both carry them
/// (spec: FM-16).
fn catalog_fields(
    fields: &mut Vec<BodyField>,
    containers: &[ContainerSummary],
    entries: &[EntryLocation],
) {
    fields.push(BodyField::array(
        "containers",
        containers
            .iter()
            .map(|container| BodyValue::Map {
                value: container_fields(container),
            })
            .collect(),
    ));
    fields.push(BodyField::array(
        "entries",
        entries
            .iter()
            .map(|location| {
                let mut map = entry_fields(&location.entry, location.deposited_at);
                let position = containers
                    .iter()
                    .position(|container| container.id == location.container_id)
                    .expect("a fixture Entry is held by a Container the fixture lists");
                map.push(BodyField::uint("container", position as u64));
                map.push(BodyField::uint(
                    "entry",
                    u64::from(location.entry_number.get()),
                ));
                BodyValue::Map { value: map }
            })
            .collect(),
    ));
}

/// The fields FM-17 gives a Keyring replica's payload, with the key table as
/// the field `mapping`.
///
/// The `set_digest` is not among them, and could not be: it is taken over this
/// array, so a manifest stating it as a field would state something no payload
/// carries. Where it *is* stated is the replica's object name, which the
/// exchange compares against the digest each side computes from the key table
/// it decoded.
pub fn keyring_fields(key_table: &KeyTable) -> Vec<BodyField> {
    vec![
        BodyField::uint("schema", 1),
        BodyField::array(
            "mapping",
            key_table
                .elements()
                .iter()
                .map(|element| BodyValue::Map {
                    value: vec![
                        BodyField::bytes("id", element.container_id.as_bytes()),
                        match element.key {
                            ContainerKeyStatus::Envelope(envelope) => {
                                BodyField::bytes("envelope", envelope.as_bytes())
                            }
                            ContainerKeyStatus::KeyLost => BodyField::bool("key_lost", true),
                        },
                    ],
                })
                .collect(),
        ),
    ]
}

/// The five fields a Container is recorded with, shared by both schemas.
fn container_fields(container: &ContainerSummary) -> Vec<BodyField> {
    let mut fields = vec![
        BodyField::bytes("id", container.id.as_bytes()),
        BodyField::text(
            "kind",
            match container.kind {
                ContainerKind::OneFile => "one-file",
                ContainerKind::Pack => "pack",
            },
        ),
        BodyField::bytes("ciphertext_hash", container.ciphertext_hash.as_bytes()),
        BodyField::uint("ciphertext_len", container.ciphertext_len.get()),
    ];
    if let Some(object_ref) = &container.object_ref {
        fields.push(BodyField::text("object_ref", object_ref.as_str()));
    }
    fields
}

/// The entry map in the catalog's spelling, which both payload schemas carry
/// (spec: FM-15, FM-16).
///
/// The same values a Container's own meta section records, under the keys a
/// record and a Snapshot give them: `path`, `mtime`, and an optional `btime`
/// rather than FM-9's `captured_` names. The prefix survives in two places,
/// both naming what an object already written records: `captured_path`
/// beside `path`, the owning Container's own name for the Entry, written only
/// where it differs from `path`, and the one inside `derived_from`, the
/// parent's. Beside them rides `deposited_at`, which no meta section carries
/// at all.
fn entry_fields(entry: &EntryMetadata, deposited_at: DepositedAt) -> Vec<BodyField> {
    let mut fields = vec![
        BodyField::text("path", entry.path.as_str()),
        BodyField::uint("offset", entry.extent.offset()),
        BodyField::uint("size", entry.extent.size()),
        BodyField::int("mtime", entry.mtime.as_unix_seconds()),
    ];
    if entry.captured_path != entry.path {
        fields.push(BodyField::text(
            "captured_path",
            entry.captured_path.as_str(),
        ));
    }
    if let Some(btime) = entry.btime {
        fields.push(BodyField::int("btime", btime.as_unix_seconds()));
    }
    fields.push(BodyField::bytes("hash", entry.hash.as_bytes()));
    if let Some(derived_from) = &entry.derived_from {
        fields.push(BodyField::map(
            "derived_from",
            vec![
                BodyField::bytes("container_id", derived_from.container_id.as_bytes()),
                BodyField::text("captured_path", derived_from.path.as_str()),
            ],
        ));
    }
    if let Some(mime) = &entry.mime {
        fields.push(BodyField::text("mime", mime));
    }
    fields.push(BodyField::int(
        "deposited_at",
        deposited_at.as_unix_seconds(),
    ));
    fields
}
