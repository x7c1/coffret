//! Which manifests a catch-up takes, what a device keeps of the checkpoint it
//! adopts, and what a checkpoint does with a piece it cannot write again or an
//! upload that fails (spec: CK-8, CK-9, CK-11, FM-16).
//!
//! The suite's own cases about pieces run against every backend; these damage
//! the pieces in ways only a name-keyed in-memory store makes simple — an
//! object replaced in place, a manifest re-sealed over the one a commit wrote —
//! so they are this crate's own tests.

use std::num::NonZeroU64;
use std::ops::Range;

use async_trait::async_trait;
use coffret_format::{
    decode_control_object, decode_snapshot_piece, encode_control_object, encode_index_snapshot,
    encode_index_snapshot_manifest, encode_snapshot_piece, keyring_set_digest,
    max_control_object_len_at, snapshot_piece_digest, ControlEncodeRequest, IndexSnapshotManifest,
    IndexSnapshotPayload, PieceReference, Purpose, SnapshotPiece,
};
use coffret_model::{
    ContainerKind, ControlObjectKind, ControlObjectName, Generation, IndexCheckpoint, KeyTable,
    KeyringCommitment, LiveKeyringSegments, MasterKeyEpoch, ObjectRef,
};

use crate::byte_stream::ByteStream;
use crate::commit::{
    catch_up, commit_batch, write_first_head, CheckpointFailure, CheckpointOutcome,
    ControlObjectFault, PreparedBatch,
};
use crate::commit_conformance::fixtures::{
    container_id, control_keys, policy, prepared, purpose_key, request_under,
};
use crate::commit_conformance::library::Library;
use crate::commit_conformance::pieces::{checkpointing_every_entry, commit_files, listed_pieces};
use crate::commit_conformance::refused_checkpoint::RefusedCheckpoint;
use crate::commit_slot::CommitSlot;
use crate::device_state::{KeptPiece, KeptPieceList};
use crate::error::{Error, Result};
use crate::generations::generation;
use crate::in_memory_index::InMemoryIndex;
use crate::in_memory_minting_store::InMemoryMintingStore;
use crate::in_memory_store::InMemoryStore;
use crate::index::Index;
use crate::object_page::ObjectPage;
use crate::object_store::ObjectStore;
use crate::page_token::PageToken;
use crate::uploaded_object::UploadedObject;

/// Small enough that a walk reaches a second page.
const PAGE_SIZE: usize = 3;

/// A created Library checkpointed at its first commit as a manifest of a, m
/// and t, and at its second as one that adds a piece for each of `second`.
async fn two_manifests(second: &[(u8, &str)]) -> (InMemoryStore, InMemoryIndex) {
    let store = InMemoryStore::new(PAGE_SIZE);
    let index = InMemoryIndex::new();
    write_first_head(&store, &control_keys(), &policy(), None)
        .await
        .expect("creating a Library in an empty store must succeed")
        .expect("an empty store holds no head to find instead");
    commit_files(
        &store,
        &index,
        &[
            (1, "albums/a.jpg"),
            (2, "albums/m.jpg"),
            (3, "albums/t.jpg"),
        ],
        checkpointing_every_entry(),
    )
    .await;
    commit_files(&store, &index, second, checkpointing_every_entry()).await;
    (store, index)
}

/// The pieces the manifest at 2 lists that the one at 1 does not.
async fn new_at_the_second(store: &InMemoryStore) -> Vec<ControlObjectName> {
    let first = listed_pieces(store, generation(1)).await;
    listed_pieces(store, generation(2))
        .await
        .into_iter()
        .filter(|piece| !first.contains(piece))
        .collect()
}

/// Catches a device holding nothing up, and checks that it started from the
/// first manifest rather than the second and still reached the head
/// (spec: CK-9).
async fn starts_from_the_first(store: &dyn ObjectStore, writer: &InMemoryIndex) {
    let fresh = InMemoryIndex::new();
    catch_up(store, &fresh, &control_keys(), &policy().retry)
        .await
        .expect("an older checkpoint is still one to start from");
    let caught_up = fresh
        .snapshot()
        .await
        .expect("the catalog stands somewhere");
    assert_eq!(
        caught_up.adopted_from(),
        Some(&ControlObjectName::index_snapshot(generation(1))),
        "the second manifest is stepped over and the first adopted",
    );
    let written = writer
        .snapshot()
        .await
        .expect("the writer stands somewhere");
    assert_eq!(caught_up.checkpoint(), written.checkpoint());
    assert_eq!(
        caught_up.entries(),
        written.entries(),
        "and the replay brought it to the head"
    );
}

/// Stores `bytes` under `name`, in place of whatever is there.
async fn replace(store: &InMemoryStore, name: &str, bytes: Vec<u8>) {
    store
        .put(name, ByteStream::from(bytes))
        .await
        .expect("storing must succeed");
}

// CK-9, FM-16: a manifest a piece of which is gone is no Snapshot, and the
// walk takes the next older checkpoint.
#[tokio::test]
async fn a_manifest_missing_a_piece_is_stepped_over() {
    let (store, index) = two_manifests(&[(4, "albums/n.jpg")]).await;
    let Ok([lost]) = <[ControlObjectName; 1]>::try_from(new_at_the_second(&store).await) else {
        panic!("the second commit cut one new piece");
    };
    store
        .trash(&Library::read(&store).await.handle(&lost))
        .await
        .expect("trashing must succeed");

    starts_from_the_first(&store, &index).await;
}

// CK-9, FM-12, FM-16: a piece whose content does not digest to the digest
// its manifest names it by is not the piece, however well it opens.
#[tokio::test]
async fn a_piece_whose_digest_does_not_match_is_stepped_over() {
    let (store, index) = two_manifests(&[(4, "albums/b.jpg"), (5, "albums/z.jpg")]).await;
    let Ok([one, other]) = <[ControlObjectName; 2]>::try_from(new_at_the_second(&store).await)
    else {
        panic!("the second commit cut two new pieces");
    };
    // Both were first written at the second head, so the one sealed under
    // the other's name opens there, and only its digest tells it apart.
    let bytes = Library::read(&store)
        .await
        .bytes(&store, &other.to_string())
        .await;
    replace(&store, &one.to_string(), bytes).await;

    starts_from_the_first(&store, &index).await;
}

// CK-9, FM-16: a piece that does not hold the range its manifest gives it —
// here, as many Entries as the manifest says — is refused, and the walk takes
// the next older checkpoint.
#[tokio::test]
async fn pieces_outside_the_ranges_their_manifest_gives_are_stepped_over() {
    let (store, index) = two_manifests(&[(4, "albums/n.jpg")]).await;
    let (_, manifest) = Library::read(&store)
        .await
        .checkpoint(&store, generation(2))
        .await;
    let manifest = manifest.expect("the second checkpoint is a manifest");
    let miscounted = manifest
        .pieces()
        .iter()
        .enumerate()
        .map(|(position, piece)| {
            PieceReference::new(
                piece.first_path().clone(),
                piece.generation(),
                piece.digest(),
                piece.entry_count() + u64::from(position == 0),
            )
            .expect("a count of one or more is a piece")
        })
        .collect();
    let resealed = IndexSnapshotManifest::new(manifest.checkpoint().clone(), miscounted, None)
        .expect("the pieces are still in path order")
        .with_library_name(manifest.library_name().cloned());
    let name = ControlObjectName::index_snapshot(generation(2));
    let object = encode_control_object(&ControlEncodeRequest::new(
        &name,
        ControlObjectKind::IndexSnapshot,
        &purpose_key(Purpose::ControlIndexSnapshot),
        &encode_index_snapshot_manifest(&resealed).expect("a manifest encodes"),
    ))
    .expect("sealing under a real key must succeed");
    replace(&store, &name.to_string(), object.bytes().to_vec()).await;

    starts_from_the_first(&store, &index).await;
}

// CK-9, FM-16: a device that adopts a manifest keeps the pieces it lists and
// no range changed, so its next checkpoint lists them again; one that adopts
// a whole Snapshot keeps no pieces at all, whatever it kept before, so its
// next checkpoint writes every piece.
#[tokio::test]
async fn adopting_a_manifest_keeps_its_pieces_and_a_whole_snapshot_none() {
    let store = InMemoryStore::new(PAGE_SIZE);
    let writer = InMemoryIndex::new();
    let keys = control_keys();
    write_first_head(&store, &keys, &policy(), None)
        .await
        .expect("creating a Library in an empty store must succeed")
        .expect("an empty store holds no head to find instead");
    commit_files(
        &store,
        &writer,
        &[(1, "albums/a.jpg"), (2, "albums/m.jpg")],
        checkpointing_every_entry(),
    )
    .await;

    let reader = InMemoryIndex::new();
    catch_up(&store, &reader, &keys, &policy().retry)
        .await
        .expect("catching up from a manifest must succeed");
    let kept = reader
        .kept_pieces()
        .await
        .expect("reading the kept pieces must succeed")
        .expect("a device that adopted a manifest keeps its pieces");
    assert_eq!(
        kept.list
            .pieces()
            .iter()
            .map(|piece| piece.object_name().clone())
            .collect::<Vec<_>>(),
        listed_pieces(&store, generation(1)).await,
    );
    assert!(kept.changed.is_empty(), "no range has changed since");

    // A whole Snapshot of the next head, as a build before manifests wrote it.
    let (record, _) = commit_files(&store, &writer, &[(3, "albums/t.jpg")], policy()).await;
    let content = writer
        .snapshot()
        .await
        .expect("the writer stands somewhere");
    let name = ControlObjectName::index_snapshot(record.generation());
    let object = encode_control_object(&ControlEncodeRequest::new(
        &name,
        ControlObjectKind::IndexSnapshot,
        &purpose_key(Purpose::ControlIndexSnapshot),
        &encode_index_snapshot(&IndexSnapshotPayload::ordinary(content.map_keyring(
            |live| {
                live.segments()
                    .last()
                    .expect("a committed Library has a live segment")
                    .clone()
            },
        )))
        .expect("a Snapshot of a real catalog encodes"),
    ))
    .expect("sealing under a real key must succeed");
    replace(&store, &name.to_string(), object.bytes().to_vec()).await;
    // The reader is behind the whole Snapshot, which is newer than what it
    // stands at, so it adopts that rather than replaying.
    catch_up(&store, &reader, &keys, &policy().retry)
        .await
        .expect("catching up from a whole Snapshot must succeed");
    assert_eq!(
        reader
            .snapshot()
            .await
            .expect("the reader stands somewhere")
            .adopted_from(),
        Some(&name),
    );
    assert_eq!(
        reader
            .kept_pieces()
            .await
            .expect("reading the kept pieces must succeed"),
        None,
        "a whole Snapshot leaves every range changed",
    );
}

/// A store that puts `planted` in a Snapshot's slot just before the create
/// reaches it, as another writer would, and lets the create lose.
struct PlantingStore<'a> {
    inner: &'a dyn ObjectStore,
    planted: Vec<u8>,
}

#[async_trait]
impl ObjectStore for PlantingStore<'_> {
    async fn put(&self, name: &str, body: ByteStream) -> Result<UploadedObject> {
        self.inner.put(name, body).await
    }
    async fn reserve_create(&self, name: &str) -> Result<CommitSlot> {
        self.inner.reserve_create(name).await
    }
    async fn put_if_absent(&self, slot: &CommitSlot, body: ByteStream) -> Result<ObjectRef> {
        if matches!(
            ControlObjectName::parse(slot.name()),
            Ok(ControlObjectName::IndexSnapshot { .. })
        ) {
            // Whoever gets there first; this writer then loses the slot.
            let _ = self
                .inner
                .put_if_absent(slot, ByteStream::from(self.planted.clone()))
                .await;
        }
        self.inner.put_if_absent(slot, body).await
    }
    fn object_at(&self, slot: &CommitSlot) -> Result<ObjectRef> {
        self.inner.object_at(slot)
    }
    async fn get(&self, object: &ObjectRef, range: Option<Range<u64>>) -> Result<ByteStream> {
        self.inner.get(object, range).await
    }
    async fn list(&self, page: Option<&PageToken>) -> Result<ObjectPage> {
        self.inner.list(page).await
    }
    async fn trash(&self, object: &ObjectRef) -> Result<()> {
        self.inner.trash(object).await
    }
    async fn purge(&self, object: &ObjectRef) -> Result<()> {
        self.inner.purge(object).await
    }
}

// CK-11, CK-10: losing the manifest's create to a manifest of another head is
// not done: what stands at the slot is reported, and neither overwritten nor
// written anywhere else.
#[tokio::test]
async fn a_manifest_of_another_head_at_the_slot_is_reported() {
    let store = InMemoryStore::new(PAGE_SIZE);
    write_first_head(&store, &control_keys(), &policy(), None)
        .await
        .expect("creating a Library in an empty store must succeed")
        .expect("an empty store holds no head to find instead");
    let digest = keyring_set_digest(&KeyTable::default()).expect("a key table always digests");
    let keyring = KeyringCommitment::new(Generation::FIRST, 1, &digest)
        .expect("one replica of a real digest is a commitment");
    let another_head = IndexSnapshotManifest::new(
        IndexCheckpoint::at_head(
            MasterKeyEpoch::FIRST,
            generation(2),
            None,
            LiveKeyringSegments::single(keyring),
        ),
        Vec::new(),
        None,
    )
    .expect("a manifest of no pieces is a manifest");
    let name = ControlObjectName::index_snapshot(generation(1));
    let planted = encode_control_object(&ControlEncodeRequest::new(
        &name,
        ControlObjectKind::IndexSnapshot,
        &purpose_key(Purpose::ControlIndexSnapshot),
        &encode_index_snapshot_manifest(&another_head).expect("a manifest encodes"),
    ))
    .expect("sealing under a real key must succeed");
    let planting = PlantingStore {
        inner: &store,
        planted: planted.bytes().to_vec(),
    };

    let (_, outcome) = commit_files(
        &planting,
        &InMemoryIndex::new(),
        &[(1, "albums/a.jpg")],
        checkpointing_every_entry(),
    )
    .await;

    match outcome {
        CheckpointOutcome::Failed {
            cause:
                CheckpointFailure::SlotTaken {
                    object,
                    fault: ControlObjectFault::Unopenable(cause),
                },
        } => {
            assert_eq!(object, name);
            assert!(
                matches!(
                    cause,
                    coffret_format::Error::SnapshotCheckpointsAnotherHead { .. }
                ),
                "{cause:?}"
            );
        }
        other => panic!("expected the slot to be reported as taken, got {other:?}"),
    }
    assert_eq!(
        Library::read(&store)
            .await
            .bytes(&store, "idx-1.cfrt")
            .await,
        planted.bytes(),
        "what stood at the slot is left as it was",
    );
}

// FM-16, CK-8: a kept piece gone from Storage that the catalog no longer holds
// as it did is never written under its name; its range is cut afresh into a
// piece of this head, and the manifest is one a device holding nothing
// catches up from.
#[tokio::test]
async fn a_lost_piece_the_catalog_cannot_reproduce_is_cut_again() {
    let store = InMemoryStore::new(PAGE_SIZE);
    let index = InMemoryIndex::new();
    write_first_head(&store, &control_keys(), &policy(), None)
        .await
        .expect("creating a Library in an empty store must succeed")
        .expect("an empty store holds no head to find instead");
    commit_files(
        &store,
        &index,
        &[
            (1, "albums/a.jpg"),
            (2, "albums/m.jpg"),
            (3, "albums/t.jpg"),
        ],
        checkpointing_every_entry(),
    )
    .await;
    // What this device keeps says its last piece holds what it does not: a
    // piece of another digest, which no object on Storage is.
    let kept = index
        .kept_pieces()
        .await
        .expect("reading must succeed")
        .expect("the checkpoint's pieces are kept")
        .list;
    let mut pieces = kept.pieces().to_vec();
    let last = pieces.pop().expect("three pieces are kept");
    let unreproducible = KeptPiece::new(
        last.first_path().clone(),
        last.generation(),
        &"0".repeat(64),
        NonZeroU64::MIN,
    )
    .expect("64 hex digits are a digest");
    pieces.push(unreproducible.clone());
    assert!(index
        .keep_pieces(KeptPieceList::new(kept.generation(), pieces).expect("still in order"))
        .await
        .expect("keeping must succeed"));

    let (_, outcome) = commit_files(
        &store,
        &index,
        &[(4, "albums/b.jpg")],
        checkpointing_every_entry(),
    )
    .await;

    assert!(
        matches!(outcome, CheckpointOutcome::Written { .. }),
        "{outcome:?}"
    );
    let library = Library::read(&store).await;
    assert!(
        !library.holds(unreproducible.object_name()),
        "nothing is written under the name of a piece the catalog cannot reproduce",
    );
    let listed = listed_pieces(&store, generation(2)).await;
    assert!(!listed.contains(unreproducible.object_name()));
    let recut = ControlObjectName::index_snapshot_piece(generation(2), last.digest())
        .expect("a kept digest is a digest");
    assert!(
        listed.contains(&recut),
        "the range is cut afresh into a piece of this head: {listed:?}",
    );
    let fresh = InMemoryIndex::new();
    catch_up(&store, &fresh, &control_keys(), &policy().retry)
        .await
        .expect("the manifest is one to catch up from");
    assert_eq!(
        fresh
            .snapshot()
            .await
            .expect("the catalog stands somewhere")
            .adopted_from(),
        Some(&ControlObjectName::index_snapshot(generation(2))),
    );
}

// CK-11, FM-16: a commit's checkpoint that loses the slot to the same head's
// manifest is done, and the device keeps that manifest's pieces.
#[tokio::test]
async fn losing_the_slot_to_the_same_heads_manifest_keeps_its_pieces() {
    let store = InMemoryStore::new(PAGE_SIZE);
    let writer = InMemoryIndex::new();
    write_first_head(&store, &control_keys(), &policy(), None)
        .await
        .expect("creating a Library in an empty store must succeed")
        .expect("an empty store holds no head to find instead");
    let sibling =
        crate::commit_conformance::faulty_store::FaultyStore::losing_the_snapshot_slot(&store);

    let (_, outcome) = commit_files(
        &sibling,
        &writer,
        &[(1, "albums/a.jpg"), (2, "albums/m.jpg")],
        checkpointing_every_entry(),
    )
    .await;

    assert!(
        matches!(outcome, CheckpointOutcome::Existing { .. }),
        "{outcome:?}"
    );
    let kept = writer
        .kept_pieces()
        .await
        .expect("reading must succeed")
        .expect("the manifest's pieces are kept");
    assert_eq!(
        kept.list
            .pieces()
            .iter()
            .map(|piece| piece.object_name().clone())
            .collect::<Vec<_>>(),
        listed_pieces(&store, generation(1)).await,
    );
    assert!(kept.changed.is_empty());
}

// FM-12, FM-16: on a Storage whose names are not unique a piece can be listed
// twice, and its name fixes its content, so either copy that reads back valid
// is the piece: a damaged copy beside it does not make the manifest invalid.
#[tokio::test]
async fn a_piece_listed_twice_reads_as_its_valid_copy() {
    let store = InMemoryMintingStore::new(PAGE_SIZE);
    let writer = InMemoryIndex::new();
    write_first_head(&store, &control_keys(), &policy(), None)
        .await
        .expect("creating a Library in an empty store must succeed")
        .expect("an empty store holds no head to find instead");
    commit_files(
        &store,
        &writer,
        &[(1, "albums/a.jpg"), (2, "albums/m.jpg")],
        checkpointing_every_entry(),
    )
    .await;
    for piece in listed_pieces(&store, generation(1)).await {
        store
            .put(
                &piece.to_string(),
                ByteStream::from(b"not a piece".to_vec()),
            )
            .await
            .expect("storing a second object under a name must succeed");
        assert_eq!(Library::read(&store).await.count(&piece), 2);
    }

    let fresh = InMemoryIndex::new();
    catch_up(&store, &fresh, &control_keys(), &policy().retry)
        .await
        .expect("a manifest whose pieces each have a valid copy is one to start from");
    assert_eq!(
        fresh
            .snapshot()
            .await
            .expect("the catalog stands somewhere")
            .adopted_from(),
        Some(&ControlObjectName::index_snapshot(generation(1))),
        "the manifest is adopted, each piece read from its valid copy",
    );
}

/// A store that refuses every piece it is asked to write and passes the rest
/// through, as a provider refusing one upload would.
struct RefusingPieces<'a> {
    inner: &'a dyn ObjectStore,
}

#[async_trait]
impl ObjectStore for RefusingPieces<'_> {
    async fn put(&self, name: &str, body: ByteStream) -> Result<UploadedObject> {
        if name.starts_with(ControlObjectName::INDEX_SNAPSHOT_PIECE_NAME_PREFIX) {
            return Err(Error::PermissionDenied {
                detail: "piece writes refused".to_owned(),
                source: None,
            });
        }
        self.inner.put(name, body).await
    }
    async fn reserve_create(&self, name: &str) -> Result<CommitSlot> {
        self.inner.reserve_create(name).await
    }
    async fn put_if_absent(&self, slot: &CommitSlot, body: ByteStream) -> Result<ObjectRef> {
        self.inner.put_if_absent(slot, body).await
    }
    fn object_at(&self, slot: &CommitSlot) -> Result<ObjectRef> {
        self.inner.object_at(slot)
    }
    async fn get(&self, object: &ObjectRef, range: Option<Range<u64>>) -> Result<ByteStream> {
        self.inner.get(object, range).await
    }
    async fn list(&self, page: Option<&PageToken>) -> Result<ObjectPage> {
        self.inner.list(page).await
    }
    async fn trash(&self, object: &ObjectRef) -> Result<()> {
        self.inner.trash(object).await
    }
    async fn purge(&self, object: &ObjectRef) -> Result<()> {
        self.inner.purge(object).await
    }
}

/// Checks that `index` still keeps the pieces of the manifest at 1 and marks
/// the ranges changed since, after a checkpoint that did not land.
async fn marks_stay(store: &InMemoryStore, index: &InMemoryIndex, outcome: &CheckpointOutcome) {
    assert!(
        matches!(outcome, CheckpointOutcome::Failed { .. }),
        "{outcome:?}"
    );
    let kept = index
        .kept_pieces()
        .await
        .expect("reading the kept pieces must succeed")
        .expect("the pieces of the first manifest are still kept");
    assert_eq!(kept.list.generation(), generation(1));
    assert_eq!(
        kept.list
            .pieces()
            .iter()
            .map(|piece| piece.object_name().clone())
            .collect::<Vec<_>>(),
        listed_pieces(store, generation(1)).await,
    );
    assert!(
        !kept.changed.is_empty(),
        "the range the commit changed is still marked"
    );
}

// CK-8: a failed piece upload, and a failed manifest upload, leave the marks
// in place, so the next qualifying moment writes those ranges.
#[tokio::test]
async fn a_failed_piece_or_manifest_upload_leaves_the_marks_in_place() {
    let store = InMemoryStore::new(PAGE_SIZE);
    let index = InMemoryIndex::new();
    write_first_head(&store, &control_keys(), &policy(), None)
        .await
        .expect("creating a Library in an empty store must succeed")
        .expect("an empty store holds no head to find instead");
    commit_files(
        &store,
        &index,
        &[
            (1, "albums/a.jpg"),
            (2, "albums/m.jpg"),
            (3, "albums/t.jpg"),
        ],
        checkpointing_every_entry(),
    )
    .await;

    let refusing_pieces = RefusingPieces { inner: &store };
    let (_, outcome) = commit_files(
        &refusing_pieces,
        &index,
        &[(4, "albums/b.jpg")],
        checkpointing_every_entry(),
    )
    .await;
    marks_stay(&store, &index, &outcome).await;
    assert!(
        !Library::read(&store)
            .await
            .holds(&ControlObjectName::index_snapshot(generation(2))),
        "no manifest is created over pieces that were not written",
    );

    let refusing_manifests = RefusedCheckpoint { inner: &store };
    let (_, outcome) = commit_files(
        &refusing_manifests,
        &index,
        &[(5, "albums/z.jpg")],
        checkpointing_every_entry(),
    )
    .await;
    marks_stay(&store, &index, &outcome).await;

    // The next checkpoint that lands writes both ranges: a device holding
    // nothing catches up from its manifest alone and stands where the writer
    // does.
    let (record, outcome) = commit_files(
        &store,
        &index,
        &[(6, "albums/c.jpg")],
        checkpointing_every_entry(),
    )
    .await;
    assert!(
        matches!(outcome, CheckpointOutcome::Written { .. }),
        "{outcome:?}"
    );
    let fresh = InMemoryIndex::new();
    catch_up(&store, &fresh, &control_keys(), &policy().retry)
        .await
        .expect("the manifest is one to catch up from");
    let caught_up = fresh
        .snapshot()
        .await
        .expect("the catalog stands somewhere");
    assert_eq!(
        caught_up.adopted_from(),
        Some(&ControlObjectName::index_snapshot(record.generation())),
    );
    assert_eq!(
        caught_up.entries(),
        index
            .snapshot()
            .await
            .expect("the writer stands somewhere")
            .entries(),
    );
}

/// A store that declares `declared` bytes for one object, over a body that
/// holds none, and answers honestly for the rest.
struct Overstating<'a> {
    inner: &'a dyn ObjectStore,
    object: ObjectRef,
    declared: u64,
}

#[async_trait]
impl ObjectStore for Overstating<'_> {
    async fn put(&self, name: &str, body: ByteStream) -> Result<UploadedObject> {
        self.inner.put(name, body).await
    }
    async fn reserve_create(&self, name: &str) -> Result<CommitSlot> {
        self.inner.reserve_create(name).await
    }
    async fn put_if_absent(&self, slot: &CommitSlot, body: ByteStream) -> Result<ObjectRef> {
        self.inner.put_if_absent(slot, body).await
    }
    fn object_at(&self, slot: &CommitSlot) -> Result<ObjectRef> {
        self.inner.object_at(slot)
    }
    async fn get(&self, object: &ObjectRef, range: Option<Range<u64>>) -> Result<ByteStream> {
        if *object == self.object {
            return Ok(ByteStream::new(
                self.declared,
                std::io::Cursor::new(Vec::new()),
            ));
        }
        self.inner.get(object, range).await
    }
    async fn list(&self, page: Option<&PageToken>) -> Result<ObjectPage> {
        self.inner.list(page).await
    }
    async fn trash(&self, object: &ObjectRef) -> Result<()> {
        self.inner.trash(object).await
    }
    async fn purge(&self, object: &ObjectRef) -> Result<()> {
        self.inner.purge(object).await
    }
}

// CK-9, FM-11: a manifest one of whose pieces declares a length past a
// piece's ceiling is stepped over as a candidate that does not open is, and
// the walk takes the next older checkpoint.
#[tokio::test]
async fn a_piece_past_its_ceiling_steps_its_manifest_over() {
    let (store, index) = two_manifests(&[(4, "albums/n.jpg")]).await;
    let Ok([oversized]) = <[ControlObjectName; 1]>::try_from(new_at_the_second(&store).await)
    else {
        panic!("the second commit cut one new piece");
    };
    let overstating = Overstating {
        inner: &store,
        object: Library::read(&store).await.handle(&oversized),
        declared: max_control_object_len_at(&oversized) + 1,
    };

    starts_from_the_first(&overstating, &index).await;
}

// CK-9, FM-16: pieces that each open and hold their range, and together are
// no one Snapshot — here, two of them recording one Container differently —
// step their manifest over, and the walk takes the next older checkpoint.
#[tokio::test]
async fn pieces_that_together_make_no_snapshot_are_stepped_over() {
    let store = InMemoryStore::new(PAGE_SIZE);
    let index = InMemoryIndex::new();
    let keys = control_keys();
    write_first_head(&store, &keys, &policy(), None)
        .await
        .expect("creating a Library in an empty store must succeed")
        .expect("an empty store holds no head to find instead");
    commit_files(
        &store,
        &index,
        &[(1, "albums/a.jpg")],
        checkpointing_every_entry(),
    )
    .await;
    // One Pack whose two Entries fall in two pieces, each of which lists it.
    Library::upload_container(&store, container_id(2)).await;
    commit_batch(request_under(
        &store,
        &index,
        &keys,
        PreparedBatch::adding(vec![prepared(
            2,
            ContainerKind::Pack,
            &["albums/m.jpg", "albums/t.jpg"],
        )]),
        checkpointing_every_entry(),
    ))
    .await
    .expect("an uncontested commit must succeed");

    let (_, manifest) = Library::read(&store)
        .await
        .checkpoint(&store, generation(2))
        .await;
    let manifest = manifest.expect("the second checkpoint is a manifest");
    let position = manifest.pieces().len() - 1;
    let last = &manifest.pieces()[position];
    let spelling = last.object_name().to_string();
    let decoded = decode_control_object(
        &Library::read(&store).await.bytes(&store, &spelling).await,
        &spelling,
        &purpose_key(Purpose::ControlIndexSnapshotPiece),
    )
    .expect("the piece opens");
    let name_key = purpose_key(Purpose::IndexSnapshotPieceName);
    let (mut containers, entries) = decode_snapshot_piece(&decoded.payload, &name_key, last, None)
        .expect("the piece holds its range")
        .into_parts();
    let [pack] = containers.as_mut_slice() else {
        panic!("the last piece lists the Pack alone");
    };
    assert_eq!(pack.id, container_id(2));
    // The same Container, recorded with a handle the other piece does not
    // give it.
    pack.object_ref = Some(ObjectRef::new("elsewhere".to_owned()));
    let payload = encode_snapshot_piece(
        &SnapshotPiece::new(containers, entries).expect("still a piece"),
        MasterKeyEpoch::FIRST,
    )
    .expect("a piece encodes");
    let digest = snapshot_piece_digest(&name_key, &payload).expect("a piece digests");
    let reference = PieceReference::new(
        last.first_path().clone(),
        generation(2),
        &digest,
        last.entry_count(),
    )
    .expect("a digest of 64 hex digits names a piece");
    let piece = encode_control_object(&ControlEncodeRequest::new(
        reference.object_name(),
        ControlObjectKind::IndexSnapshotPiece,
        &purpose_key(Purpose::ControlIndexSnapshotPiece),
        &payload,
    ))
    .expect("sealing under a real key must succeed");
    replace(
        &store,
        &reference.object_name().to_string(),
        piece.bytes().to_vec(),
    )
    .await;
    let mut pieces = manifest.pieces().to_vec();
    pieces[position] = reference;
    let resealed = IndexSnapshotManifest::new(manifest.checkpoint().clone(), pieces, None)
        .expect("the pieces are still in path order")
        .with_library_name(manifest.library_name().cloned());
    let name = ControlObjectName::index_snapshot(generation(2));
    let object = encode_control_object(&ControlEncodeRequest::new(
        &name,
        ControlObjectKind::IndexSnapshot,
        &purpose_key(Purpose::ControlIndexSnapshot),
        &encode_index_snapshot_manifest(&resealed).expect("a manifest encodes"),
    ))
    .expect("sealing under a real key must succeed");
    replace(&store, &name.to_string(), object.bytes().to_vec()).await;

    starts_from_the_first(&store, &index).await;
}
