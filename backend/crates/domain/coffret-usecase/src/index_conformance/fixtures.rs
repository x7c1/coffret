use crate::ciphertext_len_claims::ciphertext_len;
use crate::entry_extents::entry_extent;
use crate::entry_paths::entry_path;
use std::path::PathBuf;

use coffret_model::{
    Btime, ContainerAddition, ContainerId, ContainerKind, ContainerSummary, ContentHash,
    ControlObjectName, DepositedAt, EntryMetadata, EntryNumber, EntryPath, IndexCheckpoint,
    JournalRecord, KeyringCommitment, KeyringSegmentChange, LiveKeyringSegments, MasterKeyEpoch,
    Mtime, ObjectRef, SnapshotContent,
};

use crate::device_state::{
    BatchId, DeviceTime, LocalObservation, Mapping, PendingRow, RootIdentity, SpoolState,
};
use crate::entry_ref::EntryRef;
use crate::generations::generation;

// The values the cases are built out of.
//
// They are deliberately dull — a Container ID is one byte repeated, a hash is
// another — because none of the contract turns on what is in them. What each
// case asserts is where a value ends up, so the values only have to be
// distinguishable from one another at a glance in a failure message.

/// The birth time the Entries that have one were created at.
///
/// Before 1970, so an Index that dropped the sign or stored the field as an
/// unsigned column shows it here rather than in the field's presence alone.
pub(super) const BORN: i64 = -86_400;

/// When entry `position` of the Container `seed` names was deposited.
///
/// A second of its own for every Entry a case builds, so an Index that stored
/// one Entry's time against another's, or its `mtime` in its place, shows it
/// (spec: FM-15, FM-16).
pub(super) fn deposited_at(seed: u8, position: usize) -> DepositedAt {
    DepositedAt::from_unix_seconds(1_760_000_000 + i64::from(seed) * 1_000 + position as i64)
}

/// A Container ID whose sixteen bytes are all `seed`.
pub(super) fn container_id(seed: u8) -> ContainerId {
    ContainerId::from_bytes([seed; ContainerId::BYTE_LEN])
}

/// A content hash whose thirty-two bytes are all `seed`.
pub(super) fn content_hash(seed: u8) -> ContentHash {
    ContentHash::from_bytes([seed; ContentHash::BYTE_LEN])
}

/// An Entry Path out of a case's own literal, which every case writes in NFC
/// and so reaches the catalog as it stands (spec: EP-1).
pub(super) fn path(text: &str) -> EntryPath {
    entry_path(text)
}

/// The Keyring commitment a commit at `number` selects (spec: KL-3).
pub(super) fn keyring(number: u64) -> KeyringCommitment {
    KeyringCommitment::new(generation(number), 3, "beef")
        .expect("a lowercase hex digest and a non-zero count are a valid commitment")
}

/// The live Keyring segments the head at `number` stands on: the one segment
/// [`keyring`] gives at that generation.
pub(super) fn live(number: u64) -> LiveKeyringSegments {
    LiveKeyringSegments::new(vec![keyring(number)]).expect("one segment is in generation order")
}

/// What the record at `number` does to the live Keyring segments: it adds the
/// segment [`keyring`] gives at its generation and removes the one the head
/// before it stood on, so that the live segments after it are [`live`] at
/// `number` (spec: FM-15).
pub(super) fn keyring_change(number: u64) -> KeyringSegmentChange {
    KeyringSegmentChange::new(
        vec![keyring(number)],
        number.checked_sub(1).map(generation).into_iter().collect(),
    )
    .expect("one segment added and one removed are in generation order")
}

/// The checkpoint an Index stands at once the head at `number` is applied.
pub(super) fn checkpoint(number: u64) -> IndexCheckpoint {
    IndexCheckpoint::at_head(
        MasterKeyEpoch::FIRST,
        generation(number),
        None,
        live(number),
    )
}

/// One Container a record adds, holding an Entry at each of `paths`.
///
/// The Entries are laid end to end in the order given, which is what a
/// Container's plaintext stream does (spec: FM-4), so each one gets a distinct
/// offset without a case having to spell one out.
///
/// The first Entry of every addition carries a birth time and the rest carry
/// none, because both are what a walk produces — a platform that reports one
/// and a file that has none — and an Index that stored either as the other
/// would pass a suite where every Entry looked the same (spec: FM-9, FM-15).
pub(super) fn addition(seed: u8, kind: ContainerKind, paths: &[&str]) -> ContainerAddition {
    let mut entries = Vec::with_capacity(paths.len());
    let mut offset = 0;
    for (position, text) in paths.iter().enumerate() {
        let size = 100 + position as u64;
        entries.push(EntryMetadata {
            path: path(text),
            captured_path: path(text),
            extent: entry_extent(offset, size),
            mtime: Mtime::from_unix_seconds(1_700_000_000 + position as i64),
            btime: (position == 0).then(|| Btime::from_unix_seconds(BORN)),
            hash: content_hash(seed.wrapping_add(position as u8)),
            derived_from: None,
            mime: None,
        });
        offset += size;
    }
    ContainerAddition::new(
        ContainerSummary {
            id: container_id(seed),
            kind,
            ciphertext_hash: content_hash(seed),
            ciphertext_len: ciphertext_len(offset + 64),
            object_ref: None,
        },
        entries,
        (0..paths.len())
            .map(|position| deposited_at(seed, position))
            .collect(),
    )
    .expect("a fixture holds a table that tiles its Container's stream")
}

/// `addition` with the Entry at each `(path, captured)` pair carrying
/// `captured` as the Entry Path its Container's meta section records.
pub(super) fn written_as(
    addition: ContainerAddition,
    captured: &[(&str, &str)],
) -> ContainerAddition {
    let (container, mut entries, deposit_times) = addition.into_parts();
    for (current, captured_at) in captured {
        let entry = entries
            .iter_mut()
            .find(|entry| entry.path.as_str() == *current)
            .expect("a fixture renames only an Entry its addition holds");
        entry.captured_path = path(captured_at);
    }
    ContainerAddition::new(container, entries, deposit_times)
        .expect("naming an Entry's captured path leaves its table one that tiles")
}

/// The Journal record that commits `additions` and `removals` as the head at
/// `number`.
pub(super) fn record(
    number: u64,
    additions: Vec<ContainerAddition>,
    removals: Vec<ContainerId>,
) -> JournalRecord {
    JournalRecord::canonical(
        generation(number),
        // The first head succeeds nothing; every later one succeeds the head
        // one generation back (spec: FM-13).
        number.checked_sub(1).map(generation),
        MasterKeyEpoch::FIRST,
        keyring_change(number),
        None,
        None,
        additions,
        removals,
    )
    .expect("a fixture holds a record a commit could have written")
}

/// The Snapshot content of a Library whose head at `generation` holds exactly
/// `containers`, in canonical order.
pub(super) fn snapshot(
    generation: u64,
    containers: Vec<ContainerAddition>,
    adopted_from: Option<ControlObjectName>,
) -> SnapshotContent {
    let mut summaries = Vec::with_capacity(containers.len());
    let mut entries = Vec::new();
    for addition in containers {
        let (container, located) = addition.into_locations();
        summaries.push(container);
        entries.extend(located);
    }
    SnapshotContent::canonical(checkpoint(generation), adopted_from, summaries, entries)
        .expect("a fixture holds a Library an Index could stand at")
}

/// The name of the ordinary Snapshot checkpointing the head at `number`
/// (spec: CK-10, FM-12).
pub(super) fn snapshot_name(number: u64) -> ControlObjectName {
    ControlObjectName::index_snapshot(generation(number))
}

/// What the two devices at one committed Library state must agree on bit for
/// bit.
///
/// Which checkpoint object a device adopted is its own provenance and differs
/// between a device that replayed records and one that took a later Snapshot,
/// so a comparison of Library-wide content leaves it out (spec: CK-7).
pub(super) fn library_state(content: SnapshotContent) -> SnapshotContent {
    let name = content.library_name().cloned();
    let (checkpoint, _, containers, entries) = content.into_parts();
    SnapshotContent::new(checkpoint, None, containers, entries)
        .expect("content that held together still holds without its provenance")
        .with_library_name(name)
}

/// The Entry at `position` in the table of the Container `addition` lays down
/// for `seed` (spec: FM-9).
pub(super) fn entry(seed: u8, position: usize) -> EntryRef {
    EntryRef::new(
        container_id(seed),
        EntryNumber::at_position(position).expect("a fixture's table is short"),
    )
}

/// The seed of a Container no case's catalog holds.
const UNCATALOGED: u8 = 0xfe;

/// What this device saw of a local file it put in place, as a copy of an
/// Entry no case's catalog holds: the record of a case that is about the row
/// rather than about the Entry.
pub(super) fn observation(text: &str, size: u64) -> LocalObservation {
    observation_of(text, size, entry(UNCATALOGED, 0))
}

/// What this device saw of a local file it put in place as a copy of `entry`.
pub(super) fn observation_of(text: &str, size: u64, entry: EntryRef) -> LocalObservation {
    LocalObservation {
        path: path(text),
        size,
        mtime: Mtime::from_unix_seconds(1_700_000_000),
        at: DeviceTime::from_unix_seconds(1_700_000_500),
        entry,
        // What every writer records beside a materialization: the content the
        // file was made to match (spec: EP-15).
        hash: Some(ContentHash::from_bytes([0x3c; ContentHash::BYTE_LEN])),
    }
}

/// A local root mapped to `prefix`, or to the Library root for `None`
/// (spec: EP-9).
///
/// No scan has seen the root, so nothing is recorded about the filesystem under
/// it (spec: EP-12).
pub(super) fn mapping(prefix: Option<&str>, local_root: &str) -> Mapping {
    Mapping::new(prefix.map(path), PathBuf::from(local_root))
}

/// The same mapping as a scan leaves it, stamped with the filesystem its root
/// stood on (spec: EP-12).
pub(super) fn stamped(prefix: Option<&str>, local_root: &str, identity: &str) -> Mapping {
    mapping(prefix, local_root).stamped(RootIdentity::new(identity))
}

/// A Container spooled by batch `batch` and not yet committed (spec: OC-2).
///
/// Its spool file is complete, which is what every row a batch can reach the
/// upload or the commit with looks like. An even seed has been uploaded already
/// and an odd one has not, so a suite run covers both the spool that exists only
/// on this disk and the one whose ciphertext is already on Storage waiting for a
/// commit that may never come.
pub(super) fn pending(seed: u8, batch: &str) -> PendingRow {
    PendingRow {
        commit_attempted: false,
        // Every third seed is a rebuilt Container's row, so the suite holds a
        // catalog to keeping either answer (spec: OC-7).
        materializes: !seed.is_multiple_of(3),
        container_id: container_id(seed),
        spool_path: PathBuf::from(format!("/spool/{seed}.cfrt")),
        batch: BatchId::new(batch),
        created_at: DeviceTime::from_unix_seconds(1_700_000_400),
        state: SpoolState::Spooled(
            seed.is_multiple_of(2)
                .then(|| ObjectRef::new(format!("stored-{seed}"))),
        ),
    }
}

/// The same row as a spool step announces it, before its file exists
/// (spec: OC-2).
///
/// No object handle, whatever the seed: a Container is uploaded only out of a
/// finished spool, so a Spooling row has nowhere to carry one.
pub(super) fn spooling(seed: u8, batch: &str) -> PendingRow {
    PendingRow {
        commit_attempted: false,
        state: SpoolState::Spooling,
        ..pending(seed, batch)
    }
}
