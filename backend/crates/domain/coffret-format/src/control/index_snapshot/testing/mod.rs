//! Helpers shared by the Index Snapshot payload's tests.

use coffret_model::{
    Btime, ContainerKind, ContainerSummary, ControlObjectName, EntryLocation, EntryNumber,
    KeyringCommitment, SnapshotContent,
};

use crate::control::testing::{checkpoint, container_id, deposited_at, entry, summary};
use crate::control::{IndexSnapshotPayload, SnapshotActivation};
use crate::entry_paths::entry_path;
use crate::generations::generation;

/// The head this Snapshot's checkpoint stands at.
pub(super) const GENERATION: u64 = 7;

/// The birth time the one Entry that has one was created at.
pub(super) const BORN: Btime = Btime::from_unix_seconds(1_600_000_000);

/// Where that Entry sits once the encoder has put `entries` in Entry Path order
/// (spec: EP-3): `albums/spring/a.jpg` sorts before every other path in the
/// sample.
pub(super) const BORN_AT: usize = 0;

/// The Entry Path the Entry at [`BORN_AT`] was written at, before whatever
/// moved it to the path it holds now.
pub(super) const CAPTURED_PATH: &str = "imports/a.jpg";

/// A Library of three Containers, whose Entries interleave across them.
///
/// Interleaving is the point: `entries` is in Entry Path order across the whole
/// Library (spec: EP-3), not grouped by Container, so a case comparing the
/// encoded order to the order the content was handed over in has something to
/// catch. The Containers and the Entries are both handed over out of order for
/// the same reason. One Entry's file had a birth time when its Container was
/// written and the rest had none, so both spellings of the optional field
/// travel (spec: FM-16). The same Entry carries a captured path apart from its
/// current one, as a renamed Entry would, and the rest carry their current one.
pub(super) fn content() -> SnapshotContent<KeyringCommitment> {
    // Which checkpoint this Index adopted is device state, and no Snapshot
    // carries it (spec: CK-7). It is set here so that the encoder has
    // something to leave out.
    content_of(Some(ControlObjectName::index_snapshot(generation(4))))
}

/// The same Library as a decoded Snapshot reports it: no provenance, because
/// none of it was encoded (spec: CK-7).
pub(super) fn decoded_content() -> SnapshotContent<KeyringCommitment> {
    content_of(None)
}

/// That Library's content, recorded as adopted from what the caller names.
fn content_of(adopted_from: Option<ControlObjectName>) -> SnapshotContent<KeyringCommitment> {
    let mut born = located(0x40, 0, "albums/spring/a.jpg", 0, 100);
    born.entry.btime = Some(BORN);
    born.entry.captured_path = entry_path(CAPTURED_PATH);
    SnapshotContent::canonical(
        checkpoint(GENERATION),
        adopted_from,
        vec![
            summary(0x40, ContainerKind::Pack),
            summary(0x21, ContainerKind::OneFile),
            summary(0x33, ContainerKind::Pack),
        ],
        vec![
            located(0x33, 0, "photos/2019/b.jpg", 0, 90),
            born,
            located(0x21, 0, "books/atlas/page-001.png", 0, 200),
            located(0x40, 1, "photos/2019/a.jpg", 100, 80),
        ],
    )
    .expect("a fixture holds a Library an Index could stand at")
}

/// The ordinary checkpoint of that head (spec: CK-10).
pub(super) fn ordinary() -> IndexSnapshotPayload {
    IndexSnapshotPayload::ordinary(content())
}

/// The Snapshot that activated this epoch, at the head it took (spec: MR-2).
pub(super) fn activating() -> IndexSnapshotPayload {
    IndexSnapshotPayload::activating(
        content(),
        SnapshotActivation {
            base_head_generation: generation(GENERATION - 1),
            activation_slot: Some("minted-head-7".to_owned()),
        },
    )
}

/// One Entry of the Library: entry `number` of the Container with the given
/// seed.
pub(super) fn located(seed: u8, number: u32, path: &str, offset: u64, size: u64) -> EntryLocation {
    EntryLocation {
        container_id: container_id(seed),
        entry_number: EntryNumber::new(u64::from(number)).expect("every u32 is an entry number"),
        entry: entry(path, offset, size),
        deposited_at: deposited_at(seed, number),
    }
}

/// A Library of exactly the Containers and Entries handed in, at the same head.
pub(super) fn content_holding(
    containers: Vec<ContainerSummary>,
    entries: Vec<EntryLocation>,
) -> SnapshotContent<KeyringCommitment> {
    SnapshotContent::canonical(checkpoint(GENERATION), None, containers, entries)
        .expect("a fixture holds a Library an Index could stand at")
}

/// The Containers of the sample content, in the order they are written.
pub(super) fn ordered_containers() -> Vec<ContainerSummary> {
    content().containers().to_vec()
}
