//! What a catch-up starts from, and what it holds afterwards, when the newest
//! checkpoint is a Snapshot (spec: FM-16) — and what it does when it meets a
//! control object in a form this build no longer reads (spec: FM-15, FM-16).
//!
//! A Snapshot carries each Entry's entry number and deposit time, so a device
//! catching up from nothing adopts it and holds what a replay of every record
//! would have left — paths, numbers and deposit times alike. A whole-Library
//! Snapshot and a record naming one Keyring tuple, the forms written before
//! manifests and segments, are refused, and the catalog is left where it
//! stood.

use ciborium::Value;
use coffret_format::{encode_journal_record, ControlPayload};
use coffret_model::{
    CiphertextLenClaim, ContainerAddition, ContainerId, ContainerKind, ContainerSummary,
    ContentHash, ControlObjectKind, ControlObjectName, DepositedAt, EntryExtent, EntryMetadata,
    EntryNumber, EntryPath, EntryRename, Generation, IndexCheckpoint, JournalRecord,
    KeyringSegmentChange, MasterKeyEpoch, Mtime, SnapshotContent,
};

use super::catch_up;
use super::control_fixtures::{
    checkpoint_at, commitment, control_keys, master_key, once, record_at, store_control, PAGE_SIZE,
};
use super::{CommitError, ControlKeys};
use crate::generations::generation;
use crate::in_memory_index::InMemoryIndex;
use crate::in_memory_store::InMemoryStore;
use crate::index::Index;
use crate::snapshot_fixtures::store_snapshot;

/// The registry's field numbers the old forms are spelled with
/// (`docs/spec/format/field-numbers.json`), the same in `index_snapshot` and
/// `journal_record`: `schema`, the three fields of the one Keyring tuple, and
/// in `index_snapshot` the head and Journal generations and the whole catalog.
const SCHEMA_FIELD: u64 = 1;
const KEYRING_GENERATION_FIELD: u64 = 5;
const KEYRING_REPLICA_COUNT_FIELD: u64 = 6;
const KEYRING_SET_DIGEST_FIELD: u64 = 7;
const SNAPSHOT_HEAD_GENERATION_FIELD: u64 = 2;
const SNAPSHOT_JOURNAL_GENERATION_FIELD: u64 = 4;
const SNAPSHOT_CONTAINERS_FIELD: u64 = 8;
const SNAPSHOT_ENTRIES_FIELD: u64 = 9;
/// `journal_record`'s `required_schema`, `keyring_added` and
/// `keyring_removed`.
const RECORD_REQUIRED_SCHEMA_FIELD: u64 = 11;
const RECORD_KEYRING_ADDED_FIELD: u64 = 13;
const RECORD_KEYRING_REMOVED_FIELD: u64 = 14;

/// The schema the old forms were written under: 5, the last before manifests
/// and segments.
const OLD_SCHEMA: u64 = 5;

/// When the Entry at `position` of [`pack`] was deposited: a second of its own
/// for each, and in the opposite order to the table, so neither position nor
/// path order could stand in for it.
fn deposited_at(position: usize) -> DepositedAt {
    DepositedAt::from_unix_seconds(1_760_000_000 - position as i64 * 60)
}

/// The Pack the Library's second head adds: three Entries whose table order is
/// not their path order, so a number guessed from where an Entry sorts would be
/// the wrong one.
fn pack() -> ContainerAddition {
    let id = ContainerId::from_bytes([0x40; ContainerId::BYTE_LEN]);
    let entries = ["albums/c.jpg", "albums/a.jpg", "albums/b.jpg"]
        .iter()
        .enumerate()
        .map(|(position, text)| {
            let path = EntryPath::parse(*text).expect("a fixture holds a literal Entry Path");
            EntryMetadata {
                path: path.clone(),
                captured_path: path,
                extent: EntryExtent::new(position as u64 * 10, 10)
                    .expect("a fixture lays its Entries inside the address space"),
                mtime: Mtime::from_unix_seconds(1_700_000_000),
                btime: None,
                hash: ContentHash::from_bytes([position as u8; ContentHash::BYTE_LEN]),
                derived_from: None,
                mime: None,
            }
        })
        .collect();
    ContainerAddition::new(
        ContainerSummary {
            id,
            kind: ContainerKind::Pack,
            ciphertext_hash: ContentHash::from_bytes([0x40; ContentHash::BYTE_LEN]),
            ciphertext_len: CiphertextLenClaim::new(4096)
                .expect("a fixture holds a literal length"),
            object_ref: None,
        },
        entries,
        (0..3).map(deposited_at).collect(),
    )
    .expect("a fixture holds a table that tiles")
}

/// The record at generation 1, adding [`pack`] and leaving the live Keyring
/// segment as it is.
fn adding_the_pack() -> JournalRecord {
    JournalRecord::new(
        generation(1),
        Some(Generation::FIRST),
        MasterKeyEpoch::FIRST,
        KeyringSegmentChange::default(),
        None,
        None,
        vec![pack()],
        Vec::new(),
    )
    .expect("a fixture holds a record succeeding the first head")
}

/// The entry numbers the catalog holds, by Entry Path.
async fn numbers(index: &InMemoryIndex) -> Vec<(String, u32)> {
    index
        .entries_under(None)
        .await
        .expect("listing the catalog must succeed")
        .into_iter()
        .map(|location| {
            (
                location.entry.path.as_str().to_owned(),
                location.entry_number.get(),
            )
        })
        .collect()
}

/// The deposit times the catalog holds, by Entry Path.
async fn deposit_times(index: &InMemoryIndex) -> Vec<(String, DepositedAt)> {
    index
        .entries_under(None)
        .await
        .expect("listing the catalog must succeed")
        .into_iter()
        .map(|location| {
            (
                location.entry.path.as_str().to_owned(),
                location.deposited_at,
            )
        })
        .collect()
}

/// What replaying [`adding_the_pack`] stamps its Entries with.
fn as_deposited() -> Vec<(String, DepositedAt)> {
    vec![
        ("albums/a.jpg".to_owned(), deposited_at(1)),
        ("albums/b.jpg".to_owned(), deposited_at(2)),
        ("albums/c.jpg".to_owned(), deposited_at(0)),
    ]
}

/// What replaying [`adding_the_pack`] numbers its Entries as.
fn by_table_position() -> Vec<(String, u32)> {
    vec![
        ("albums/a.jpg".to_owned(), 1),
        ("albums/b.jpg".to_owned(), 2),
        ("albums/c.jpg".to_owned(), 0),
    ]
}

/// The three heads of the Library: an empty one, the one adding [`pack`], and
/// an empty one after it.
fn records() -> [JournalRecord; 3] {
    [
        record_at(Generation::FIRST),
        adding_the_pack(),
        record_at(generation(2)),
    ]
}

/// Stores `records` as the Library's heads.
async fn store_records(store: &InMemoryStore, keys: &ControlKeys, records: &[JournalRecord]) {
    for record in records {
        store_control(
            store,
            keys,
            &ControlObjectName::head(record.generation()),
            ControlObjectKind::Journal,
            &encode_journal_record(record).expect("a fixture record encodes"),
        )
        .await;
    }
}

/// The Library of [`records`], checkpointed at the second head as this build
/// writes it: a manifest and its piece.
async fn library(store: &InMemoryStore, keys: &ControlKeys) {
    store_records(store, keys, &records()).await;
    store_snapshot(
        store,
        &master_key(),
        &ControlObjectName::index_snapshot(generation(1)),
        content_of_the_second_head(),
    )
    .await;
}

/// The Library-wide content at the second head.
fn content_of_the_second_head() -> SnapshotContent {
    let (container, entries) = pack().into_locations();
    SnapshotContent::canonical(checkpoint_at(generation(1)), None, vec![container], entries)
        .expect("the Library after the second head is one an Index could stand at")
}

/// A body map of integer keys, as a payload carries it.
fn body(fields: Vec<(u64, Value)>) -> Vec<u8> {
    let map = Value::Map(
        fields
            .into_iter()
            .map(|(key, value)| (Value::from(key), value))
            .collect(),
    );
    let mut bytes = Vec::new();
    ciborium::into_writer(&map, &mut bytes).expect("a map of values serializes");
    bytes
}

/// The three fields of the one Keyring tuple the old forms carried, naming
/// [`commitment`].
fn keyring_tuple() -> Vec<(u64, Value)> {
    let tuple = commitment();
    vec![
        (
            KEYRING_GENERATION_FIELD,
            Value::from(tuple.generation().get()),
        ),
        (
            KEYRING_REPLICA_COUNT_FIELD,
            Value::from(u64::from(tuple.replica_count())),
        ),
        (
            KEYRING_SET_DIGEST_FIELD,
            Value::Text(tuple.set_digest().to_owned()),
        ),
    ]
}

/// A whole-Library Snapshot standing at `checkpoint`, as a build before
/// manifests wrote one: schema 5, the one Keyring tuple, and the whole catalog
/// in the one object — here a Library of no Entries (spec: FM-16).
fn whole_library_snapshot(checkpoint: &IndexCheckpoint) -> ControlPayload {
    let mut fields = vec![
        (SCHEMA_FIELD, Value::from(OLD_SCHEMA)),
        (
            SNAPSHOT_HEAD_GENERATION_FIELD,
            Value::from(checkpoint.head_generation().get()),
        ),
        (
            SNAPSHOT_JOURNAL_GENERATION_FIELD,
            Value::from(checkpoint.journal_generation().get()),
        ),
        (SNAPSHOT_CONTAINERS_FIELD, Value::Array(Vec::new())),
        (SNAPSHOT_ENTRIES_FIELD, Value::Array(Vec::new())),
    ];
    fields.extend(keyring_tuple());
    ControlPayload::new(checkpoint.master_key_epoch(), body(fields))
}

/// `record` as a build before segments wrote it: schema 5, `required_schema`
/// 4, and the one Keyring tuple in place of the segments it added and removed
/// (spec: FM-15).
fn whole_keyring_record(record: &JournalRecord) -> ControlPayload {
    let payload = encode_journal_record(record).expect("a fixture record encodes");
    let current: Value =
        ciborium::from_reader(payload.body.as_slice()).expect("a payload body is CBOR");
    let Value::Map(current) = current else {
        panic!("a payload body is a map");
    };
    let mut fields: Vec<(u64, Value)> = current
        .into_iter()
        .map(|(key, value)| {
            let key = key
                .as_integer()
                .and_then(|key| u64::try_from(key).ok())
                .expect("a record's keys are field numbers");
            (key, value)
        })
        .filter(|(key, _)| {
            ![RECORD_KEYRING_ADDED_FIELD, RECORD_KEYRING_REMOVED_FIELD].contains(key)
        })
        .map(|(key, value)| match key {
            SCHEMA_FIELD => (key, Value::from(OLD_SCHEMA)),
            RECORD_REQUIRED_SCHEMA_FIELD => (key, Value::from(4u64)),
            _ => (key, value),
        })
        .collect();
    fields.extend(keyring_tuple());
    ControlPayload::new(payload.master_key_epoch, body(fields))
}

// FM-16, RV-1: a Snapshot carries each Entry's number and deposit time, so a
// device catching up from nothing starts from it, and the numbers and times it
// holds afterwards are the Snapshot's — the ones the record that deposited the
// Entries stamped.
#[tokio::test]
async fn a_snapshot_is_adopted_with_its_entry_numbers_and_deposit_times() {
    let store = InMemoryStore::new(PAGE_SIZE);
    let keys = control_keys();
    library(&store, &keys).await;

    let index = InMemoryIndex::new();
    catch_up(&store, &index, &keys, &once())
        .await
        .expect("a catch-up over a sound Library succeeds");

    let standing = index
        .snapshot()
        .await
        .expect("the catalog stands somewhere");
    assert_eq!(
        standing.adopted_from(),
        Some(&ControlObjectName::index_snapshot(generation(1))),
        "the checkpoint is what the catalog was started from",
    );
    assert_eq!(standing.checkpoint().head_generation(), generation(2));
    assert_eq!(numbers(&index).await, by_table_position());
    assert_eq!(deposit_times(&index).await, as_deposited());
}

// FM-16, CK-9, RV-1: a whole-Library Snapshot is a form this build no longer
// reads. A device restoring from nothing meets it as the newest checkpoint and
// stops there with the refusal the format layer gives it, as it does a record
// of an older schema, adopting nothing: the Library predates this format.
#[tokio::test]
async fn a_whole_library_snapshot_is_refused_and_nothing_is_restored() {
    let store = InMemoryStore::new(PAGE_SIZE);
    let keys = control_keys();
    store_records(&store, &keys, &records()).await;
    store_control(
        &store,
        &keys,
        &ControlObjectName::index_snapshot(generation(1)),
        ControlObjectKind::IndexSnapshot,
        &whole_library_snapshot(&checkpoint_at(generation(1))),
    )
    .await;

    let index = InMemoryIndex::new();
    let result = catch_up(&store, &index, &keys, &once()).await;
    assert!(
        matches!(
            &result,
            Err(CommitError::Format(
                coffret_format::Error::UnsupportedIndexSnapshotSchema { schema: OLD_SCHEMA }
            ))
        ),
        "expected the whole-Library Snapshot to be refused, got {:?}",
        result.as_ref().err(),
    );
    assert!(
        index
            .checkpoint()
            .await
            .expect("reading the checkpoint must succeed")
            .is_none(),
        "nothing was restored",
    );
}

// FM-16, CK-9: a device already standing somewhere meets a whole-Library
// Snapshot newer than its catalog the same way a device restoring from nothing
// does: as a Library that predates this format, with its catalog left where it
// stood.
#[tokio::test]
async fn a_whole_library_snapshot_met_by_a_catch_up_is_refused_as_an_older_format() {
    let store = InMemoryStore::new(PAGE_SIZE);
    let keys = control_keys();
    let [first, second, third] = records();
    store_records(&store, &keys, &[first]).await;
    let index = InMemoryIndex::new();
    catch_up(&store, &index, &keys, &once())
        .await
        .expect("a catch-up over the current forms succeeds");
    let before = index
        .snapshot()
        .await
        .expect("the catalog stands at the first head");

    store_records(&store, &keys, &[second, third]).await;
    store_control(
        &store,
        &keys,
        &ControlObjectName::index_snapshot(generation(1)),
        ControlObjectKind::IndexSnapshot,
        &whole_library_snapshot(&checkpoint_at(generation(1))),
    )
    .await;
    let result = catch_up(&store, &index, &keys, &once()).await;
    assert!(
        matches!(
            &result,
            Err(CommitError::Format(
                coffret_format::Error::UnsupportedIndexSnapshotSchema { schema: OLD_SCHEMA }
            ))
        ),
        "expected the whole-Library Snapshot to be refused, got {:?}",
        result.as_ref().err(),
    );
    assert_eq!(
        index
            .snapshot()
            .await
            .expect("the catalog still stands somewhere"),
        before,
        "nothing was applied",
    );
}

// FM-15, CK-9: a record naming one Keyring tuple in place of the segments is a
// form this build no longer reads. A device catching up meets it past the head
// it stands at and stops there with the refusal the format layer gives it,
// leaving its catalog where it stood.
#[tokio::test]
async fn a_whole_keyring_record_is_refused_and_nothing_is_applied() {
    let store = InMemoryStore::new(PAGE_SIZE);
    let keys = control_keys();
    let [first, second, third] = records();
    store_records(&store, &keys, &[first, second]).await;
    let index = InMemoryIndex::new();
    catch_up(&store, &index, &keys, &once())
        .await
        .expect("a catch-up over the current forms succeeds");
    let before = index
        .snapshot()
        .await
        .expect("the catalog stands at the second head");

    store_control(
        &store,
        &keys,
        &ControlObjectName::head(third.generation()),
        ControlObjectKind::Journal,
        &whole_keyring_record(&third),
    )
    .await;
    let result = catch_up(&store, &index, &keys, &once()).await;
    assert!(
        matches!(
            &result,
            Err(CommitError::Format(
                coffret_format::Error::UnsupportedJournalRecordSchema { schema: OLD_SCHEMA }
            ))
        ),
        "expected the whole-Keyring record to be refused, got {:?}",
        result.as_ref().err(),
    );
    assert_eq!(
        index
            .snapshot()
            .await
            .expect("the catalog still stands somewhere"),
        before,
        "nothing was applied",
    );
}

/// A record at `head` renaming `renames` of [`pack`]'s Entries, each given as
/// its entry number and the path it takes.
fn renaming_at(head: u64, renames: &[(u32, &str)]) -> JournalRecord {
    let id = pack().container().id;
    JournalRecord::new(
        generation(head),
        Some(generation(head - 1)),
        MasterKeyEpoch::FIRST,
        KeyringSegmentChange::default(),
        None,
        None,
        Vec::new(),
        Vec::new(),
    )
    .and_then(|record| {
        record.with_renames(
            renames
                .iter()
                .map(|(number, path)| {
                    EntryRename::new(
                        id,
                        EntryNumber::new(u64::from(*number))?,
                        EntryPath::parse(*path).expect("a fixture holds a literal Entry Path"),
                    )
                })
                .collect::<Result<_, _>>()?,
        )
    })
    .expect("a fixture holds a record renaming the pack's Entries")
}

/// Every Entry's current and captured path, in Entry Path order.
async fn names(index: &InMemoryIndex) -> Vec<(String, String)> {
    index
        .entries_under(None)
        .await
        .expect("listing the catalog must succeed")
        .into_iter()
        .map(|location| {
            (
                location.entry.path.as_str().to_owned(),
                location.entry.captured_path.as_str().to_owned(),
            )
        })
        .collect()
}

// RV-1, RV-5, FM-15, FM-16: renames replay. A device replaying the whole
// Journal and one adopting a Snapshot taken between two renaming records, then
// replaying the record after it, stand at one catalog — current paths,
// captured paths, entry numbers and deposit times alike — because the Snapshot
// carries the numbers the later renames name their Entries by, and a rename
// carries an Entry's deposit time with it.
#[tokio::test]
async fn a_snapshot_and_the_renames_after_it_reach_what_a_full_replay_does() {
    let records = [
        record_at(Generation::FIRST),
        adding_the_pack(),
        // A swap and a third Entry leaving its path in one record…
        renaming_at(
            2,
            &[
                (0, "albums/b.jpg"),
                (1, "albums/z.jpg"),
                (2, "albums/c.jpg"),
            ],
        ),
        // …and, after the checkpoint, one renamed again and one renamed back.
        renaming_at(3, &[(0, "2024/c.jpg"), (1, "albums/a.jpg")]),
    ];
    let keys = control_keys();

    let replayed_store = InMemoryStore::new(PAGE_SIZE);
    let adopted_store = InMemoryStore::new(PAGE_SIZE);
    for store in [&replayed_store, &adopted_store] {
        for record in &records {
            store_control(
                store,
                &keys,
                &ControlObjectName::head(record.generation()),
                ControlObjectKind::Journal,
                &encode_journal_record(record).expect("a fixture record encodes"),
            )
            .await;
        }
    }
    // The checkpoint of the third head, as a device standing there writes it.
    let standing = InMemoryIndex::new();
    for record in &records[..3] {
        standing
            .apply(record.clone())
            .await
            .expect("the records up to the checkpoint apply");
    }
    store_snapshot(
        &adopted_store,
        &master_key(),
        &ControlObjectName::index_snapshot(generation(2)),
        standing
            .snapshot()
            .await
            .expect("the catalog stands at the third head"),
    )
    .await;

    let replayed = InMemoryIndex::new();
    catch_up(&replayed_store, &replayed, &keys, &once())
        .await
        .expect("a catch-up replaying every record succeeds");
    let adopted = InMemoryIndex::new();
    catch_up(&adopted_store, &adopted, &keys, &once())
        .await
        .expect("a catch-up from the checkpoint succeeds");

    let replayed_state = replayed
        .snapshot()
        .await
        .expect("the replay stands somewhere");
    let adopted_state = adopted
        .snapshot()
        .await
        .expect("the adoption stands somewhere");
    assert_eq!(replayed_state.adopted_from(), None);
    assert_eq!(
        adopted_state.adopted_from(),
        Some(&ControlObjectName::index_snapshot(generation(2))),
        "the second device started from the checkpoint",
    );
    assert_eq!(replayed_state.checkpoint(), adopted_state.checkpoint());
    assert_eq!(replayed_state.containers(), adopted_state.containers());
    assert_eq!(replayed_state.entries(), adopted_state.entries());
    assert_eq!(
        names(&replayed).await,
        [
            ("2024/c.jpg".to_owned(), "albums/c.jpg".to_owned()),
            ("albums/a.jpg".to_owned(), "albums/a.jpg".to_owned()),
            ("albums/c.jpg".to_owned(), "albums/b.jpg".to_owned()),
        ]
    );
    // Each Entry keeps the time the record adding the Pack stamped it with,
    // under whichever path the renames left it at.
    assert_eq!(
        deposit_times(&adopted).await,
        [
            ("2024/c.jpg".to_owned(), deposited_at(0)),
            ("albums/a.jpg".to_owned(), deposited_at(1)),
            ("albums/c.jpg".to_owned(), deposited_at(2)),
        ]
    );
}
