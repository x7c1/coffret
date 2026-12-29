//! How a device that holds nothing reads the Library's catalog: several objects
//! asked for at once, the same catalog whichever arrives first, and a count of
//! them for whoever waits (spec: CK-9).

use std::ops::Range;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use coffret_model::{Generation, ObjectRef};

use crate::byte_stream::ByteStream;
use crate::commit::{catch_up_watched, write_first_head};
use crate::commit_conformance::fixtures::{control_keys, policy};
use crate::commit_conformance::pieces::{checkpointing_every_entry, commit_files};
use crate::commit_slot::CommitSlot;
use crate::error::Result;
use crate::generations::generation;
use crate::in_memory_index::InMemoryIndex;
use crate::in_memory_store::InMemoryStore;
use crate::index::Index;
use crate::object_page::ObjectPage;
use crate::object_store::ObjectStore;
use crate::page_token::PageToken;
use crate::progress::{Phase, Step};
use crate::recorded_progress::Recording;
use crate::uploaded_object::UploadedObject;

/// How many objects the rule has a device ask for at once (spec: CK-9).
const AT_ONCE: usize = 8;

/// A store whose every read takes a while, a later one less than an earlier one,
/// and which counts the reads it had in hand at once.
struct SlowReads<'a> {
    inner: &'a InMemoryStore,
    asked: AtomicUsize,
    in_hand: AtomicUsize,
    most: AtomicUsize,
}

impl<'a> SlowReads<'a> {
    fn over(inner: &'a InMemoryStore) -> Self {
        Self {
            inner,
            asked: AtomicUsize::new(0),
            in_hand: AtomicUsize::new(0),
            most: AtomicUsize::new(0),
        }
    }
}

#[async_trait]
impl ObjectStore for SlowReads<'_> {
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
        let asked = self.asked.fetch_add(1, Ordering::SeqCst);
        let in_hand = self.in_hand.fetch_add(1, Ordering::SeqCst) + 1;
        self.most.fetch_max(in_hand, Ordering::SeqCst);
        // Of the reads made together, the one asked for last is answered first.
        for _ in 0..(AT_ONCE - asked % AT_ONCE) * 3 {
            tokio::task::yield_now().await;
        }
        self.in_hand.fetch_sub(1, Ordering::SeqCst);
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

/// A Library whose first commit adds `files` files, checkpointed there a piece a
/// file, and which has one commit more for each of `after`.
async fn library(store: &InMemoryStore, files: u8, after: u8) -> InMemoryIndex {
    let index = InMemoryIndex::new();
    write_first_head(store, &control_keys(), &policy(), None)
        .await
        .expect("creating a Library in an empty store must succeed")
        .expect("an empty store holds no head to find instead");
    let paths: Vec<(u8, String)> = (1..=files + after)
        .map(|seed| (seed, format!("albums/{seed:03}.jpg")))
        .collect();
    let named: Vec<(u8, &str)> = paths
        .iter()
        .map(|(seed, path)| (*seed, path.as_str()))
        .collect();
    let (first, rest) = named.split_at(files.into());
    if !first.is_empty() {
        commit_files(store, &index, first, checkpointing_every_entry()).await;
    }
    for file in rest {
        commit_files(store, &index, &[*file], policy()).await;
    }
    index
}

/// Catches a device holding nothing up over slow reads, checks that it reached
/// what `writer` holds, and hands back the most reads there were at once and
/// what the catch-up reported.
async fn caught_up(store: &InMemoryStore, writer: &InMemoryIndex) -> (usize, Vec<Step>) {
    let slow = SlowReads::over(store);
    let fresh = InMemoryIndex::new();
    let recording = Recording::default();
    catch_up_watched(&slow, &fresh, &control_keys(), &policy().retry, &recording)
        .await
        .expect("catching up must succeed");
    let reached = fresh.snapshot().await.expect("the catalog stands");
    let written = writer.snapshot().await.expect("the writer's stands");
    assert_eq!(reached.checkpoint(), written.checkpoint());
    assert_eq!(reached.entries(), written.entries());
    (slow.most.into_inner(), recording.steps())
}

// CK-9: the pieces of the Snapshot are asked for eight at a time, no more, and
// make the same catalog in whatever order they arrive.
#[tokio::test]
async fn the_pieces_are_read_eight_at_a_time() {
    let store = InMemoryStore::new(100);
    let writer = library(&store, 20, 0).await;
    let (most, steps) = caught_up(&store, &writer).await;
    assert_eq!(most, AT_ONCE);

    assert_eq!(steps[0], Step::begun(Phase::CatchingUp));
    let counted: Vec<Step> = (0..=20)
        .map(|done| Step::new(Phase::CatchingUp, done, 20))
        .collect();
    assert_eq!(steps[1..], counted);
}

// CK-9, CK-12: so are the records past the newest Snapshot, which are replayed in
// their own order.
#[tokio::test]
async fn the_records_past_the_snapshot_are_read_eight_at_a_time() {
    let store = InMemoryStore::new(100);
    let writer = library(&store, 2, 12).await;
    let (most, steps) = caught_up(&store, &writer).await;
    assert_eq!(most, AT_ONCE);
    // The records are read before anybody can say how many pieces there are.
    assert_eq!(steps[1], Step::new(Phase::CatchingUp, 12, 14));
    assert_eq!(
        steps.last(),
        Some(&Step::new(Phase::CatchingUp, 14, 14)),
        "{steps:?}"
    );
}

// CK-9: a Library no Snapshot was written of is read, and counted, by its records.
#[tokio::test]
async fn a_library_with_no_snapshot_is_read_by_its_records() {
    let store = InMemoryStore::new(100);
    let writer = library(&store, 0, 10).await;
    let (most, steps) = caught_up(&store, &writer).await;
    assert_eq!(most, AT_ONCE);
    assert_eq!(
        writer
            .snapshot()
            .await
            .unwrap()
            .checkpoint()
            .head_generation(),
        generation(10)
    );
    assert_eq!(steps[1], Step::new(Phase::CatchingUp, 0, 11));
    assert_eq!(steps.last(), Some(&Step::new(Phase::CatchingUp, 11, 11)));
}

// CK-9: a device at the head reads nothing, and says no count.
#[tokio::test]
async fn a_device_at_the_head_counts_nothing() {
    let store = InMemoryStore::new(100);
    let writer = library(&store, 2, 1).await;
    let recording = Recording::default();
    catch_up_watched(
        &store,
        &writer,
        &control_keys(),
        &policy().retry,
        &recording,
    )
    .await
    .expect("catching up must succeed");
    assert_eq!(recording.steps(), [Step::begun(Phase::CatchingUp)]);
    assert!(
        writer
            .checkpoint()
            .await
            .unwrap()
            .unwrap()
            .head_generation()
            > Generation::FIRST
    );
}
