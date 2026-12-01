//! What a prune does with a Keyring of several live segments: the segments a
//! record removed go, wherever they sit among the live ones, and nothing past
//! the newest live one does (spec: CK-5, KL-18, KL-20).
//!
//! The Library here is built so that the live segments do not run from the
//! oldest up: a commit of two Containers leaves a segment too large to be
//! merged, later commits leave small ones above it, and a merge removes those
//! and adds one segment past them. The live segments are then the large one
//! and the merged one, and the removed ones sit between them. A last commit
//! removes a Container and adds no segment, so the head's generation is past
//! the newest live segment's: the two counters say nothing of each other
//! (spec: FM-13).

use std::collections::BTreeSet;

use coffret_format::{unwrap_container_key, Purpose, PurposeKey};
use coffret_model::{
    ContainerKeyStatus, ContainerKind, ControlObjectName, Generation, ObjectRef, ReplicaPosition,
};

use super::tests::{
    checkpoint, entries, keys, names, policy, pruned, put, refused, replicas_where, trashed,
};
use super::PruneRefusal;
use crate::commit::{
    catch_up, commit_batch, read_committed, write_first_head, CommitPolicy, CommitRequest,
    PreparedBatch, SegmentPolicy,
};
use crate::commit_conformance::faulty_store::FaultyStore;
use crate::commit_conformance::fixtures::{container_id, master_key, prepared};
use crate::in_memory_index::InMemoryIndex;
use crate::in_memory_store::InMemoryStore;
use crate::index::Index;
use crate::library_keys::LibraryKeys;
use crate::object_store::ObjectStore;

/// Segments of at most four elements, so that a segment of two Containers is
/// not small and one of a single Container is; merged as `small_segment_limit`
/// says (spec: FM-17).
fn segmenting(small_segment_limit: usize) -> CommitPolicy {
    policy().with_segment_policy(SegmentPolicy {
        element_cap: 4,
        small_segment_limit,
        ..SegmentPolicy::default()
    })
}

/// Commits `batch` under `policy`, its Containers uploaded first.
async fn commit(
    store: &dyn ObjectStore,
    index: &dyn Index,
    keys: &LibraryKeys,
    seeds: &[u8],
    batch: PreparedBatch,
    policy: &CommitPolicy,
) {
    for seed in seeds {
        put(store, &container_id(*seed).object_name(), b"ciphertext").await;
    }
    commit_batch(
        CommitRequest::new(store, index, keys.control(), batch).with_policy(policy.clone()),
    )
    .await
    .unwrap_or_else(|error| panic!("the commit must succeed: {error}"));
}

/// The batch adding the Containers `seeds` name, one file each.
fn adding(seeds: &[u8]) -> PreparedBatch {
    PreparedBatch::adding(
        seeds
            .iter()
            .map(|seed| {
                let path = format!("albums/{seed}.jpg");
                prepared(*seed, ContainerKind::OneFile, &[&path])
            })
            .collect(),
    )
}

/// The Containers current once [`library`] is built.
const CURRENT: [u8; 4] = [1, 2, 3, 4];

/// A Library whose live segments are a large one below and a merged one
/// above, with the segments the merge removed between them, and whose head
/// is past the newest live segment's generation.
async fn library(store: &InMemoryStore, index: &dyn Index, keys: &LibraryKeys) {
    write_first_head(store, keys.control(), &policy(), None)
        .await
        .expect("creating a Library in an empty store must succeed")
        .expect("an empty store holds no head to find instead");
    let unmerged = segmenting(usize::MAX);
    commit(store, index, keys, &[1, 2], adding(&[1, 2]), &unmerged).await;
    for seed in [3, 4] {
        commit(store, index, keys, &[seed], adding(&[seed]), &unmerged).await;
    }
    commit(store, index, keys, &[5], adding(&[5]), &segmenting(0)).await;
    commit(
        store,
        index,
        keys,
        &[],
        PreparedBatch::default().removing(vec![container_id(5)]),
        &unmerged,
    )
    .await;
}

/// The generations of the live segments the catalog stands on, oldest first.
async fn live(index: &dyn Index) -> Vec<Generation> {
    checkpoint(index)
        .await
        .keyring()
        .segments()
        .iter()
        .map(|segment| segment.generation())
        .collect()
}

/// The names in `names` of the replicas of the superseded generations: those
/// up to the newest of `live`, other than `live` themselves (spec: KL-18).
fn superseded(names: &BTreeSet<String>, live: &[Generation]) -> BTreeSet<String> {
    let newest = *live.last().expect("a head stands on a live segment");
    replicas_where(names, |found| found <= newest && !live.contains(&found))
}

/// The names of the replicas of a set at `at` that no commit selected.
fn candidate(at: Generation) -> BTreeSet<String> {
    (0..2)
        .map(|position| {
            ControlObjectName::keyring_replica(
                at,
                "ab12",
                ReplicaPosition::new(position, 2).expect("a position of two"),
            )
            .expect("a hex digest names a replica")
            .to_string()
        })
        .collect()
}

// KL-18, KL-20: a segment a merge removed sits above the oldest live one, and
// goes with the generations below it; every replica of each live segment
// stays, and what goes is trashed, not purged.
#[tokio::test]
async fn a_segment_a_record_removed_above_the_oldest_live_one_goes() {
    let keys = keys();
    let store = InMemoryStore::new(8);
    let index = InMemoryIndex::new();
    library(&store, &index, &keys).await;
    let live = live(&index).await;
    let [oldest, newest] = live[..] else {
        panic!("the Library stands on two live segments, got {live:?}");
    };
    let before = names(&store).await;
    let between = replicas_where(&before, |found| {
        oldest < found && found < newest && !live.contains(&found)
    });
    assert!(
        !between.is_empty(),
        "the merge removed segments above the oldest live one"
    );
    let superseded = superseded(&before, &live);

    let outcome = pruned(&store, &index, &keys).await;

    assert!(outcome.unremoved.is_empty(), "{outcome:?}");
    assert_eq!(trashed(&outcome), superseded);
    assert!(outcome.unremoved_replicas.is_empty(), "{outcome:?}");
    let after = names(&store).await;
    assert!(after.is_disjoint(&superseded), "{after:?}");
    assert_eq!(
        replicas_where(&after, |_| true),
        replicas_where(&before, |found| live.contains(&found)),
        "every replica of each live segment, and nothing else of the Keyring, is left",
    );
    for removed in &between {
        store
            .get(&ObjectRef::new(removed), None)
            .await
            .unwrap_or_else(|error| panic!("{removed} is in the trash, not purged: {error}"));
    }
}

// KL-18, FM-13, FM-15: the bound is the newest live segment and not the head.
// A Keyring generation is a counter of its own, so a set at a number past the
// newest live segment — here the head's own number — may be the candidate a
// commit is writing, and stays.
#[tokio::test]
async fn a_set_past_the_newest_live_segment_stays_though_the_head_is_past_it() {
    let keys = keys();
    let store = InMemoryStore::new(8);
    let index = InMemoryIndex::new();
    library(&store, &index, &keys).await;
    let live = live(&index).await;
    let newest = *live.last().expect("a head stands on a live segment");
    let head = checkpoint(&index).await.head_generation();
    let ahead = newest.next().expect("a small generation has a successor");
    assert!(
        ahead <= head,
        "the head ({head:?}) is past the newest live segment ({newest:?})"
    );
    let pending = candidate(ahead);
    for name in &pending {
        put(&store, name, b"a candidate a commit is writing").await;
    }

    let outcome = pruned(&store, &index, &keys).await;

    assert!(!trashed(&outcome).is_empty(), "{outcome:?}");
    assert!(trashed(&outcome).is_disjoint(&pending), "{outcome:?}");
    assert!(names(&store).await.is_superset(&pending));
}

// KL-18, CK-9, RV-1: after the removed segments are gone, a device holding
// nothing catches up from the Snapshot rested on, reads the live segments,
// opens every current Container with what they hold, and holds the Catalog
// the device that pruned holds.
#[tokio::test]
async fn a_device_joining_after_the_removed_segments_went_opens_every_container() {
    let keys = keys();
    let store = InMemoryStore::new(8);
    let index = InMemoryIndex::new();
    library(&store, &index, &keys).await;
    let outcome = pruned(&store, &index, &keys).await;
    assert!(!trashed(&outcome).is_empty(), "{outcome:?}");

    let joined = InMemoryIndex::new();
    let caught = catch_up(&store, &joined, keys.control(), &policy().retry)
        .await
        .expect("a device holding nothing catches up");
    let standing = joined.snapshot().await.expect("the catalog snapshots");
    assert_eq!(
        standing.adopted_from(),
        Some(&outcome.snapshot),
        "the catalog came from the Snapshot rested on",
    );
    let at = checkpoint(&joined).await;
    assert_eq!(at, checkpoint(&index).await);
    assert_eq!(entries(&joined).await, CURRENT.len());
    assert_eq!(
        joined.entries_under(None).await.expect("the catalog reads"),
        index.entries_under(None).await.expect("the catalog reads"),
    );

    let read = read_committed(
        &store,
        &joined,
        keys.control(),
        &policy().retry,
        &caught.listing,
        at.keyring(),
    )
    .await
    .unwrap_or_else(|error| panic!("the live segments must read: {error}"));
    let wrap = PurposeKey::derive(&master_key(), Purpose::ContainerWrap);
    let opened: Vec<_> = read
        .key_table
        .elements()
        .iter()
        .map(|element| {
            let ContainerKeyStatus::Envelope(envelope) = element.key else {
                panic!("{} was committed with its key", element.container_id);
            };
            let key = unwrap_container_key(&wrap, &element.container_id, &envelope).unwrap_or_else(
                |error| panic!("{}'s envelope must open: {error}", element.container_id),
            );
            (element.container_id, *key.as_bytes())
        })
        .collect();
    assert_eq!(
        opened,
        CURRENT
            .iter()
            .map(|seed| (container_id(*seed), [*seed; 32]))
            .collect::<Vec<_>>(),
        "every current Container opens, with the key it was committed with",
    );
}

// KL-18: a record left in place still selects the segments it committed,
// the removed ones included, so no generation goes in that run; the next
// prune takes them.
#[tokio::test]
async fn a_record_left_in_place_keeps_the_removed_segments_too() {
    let keys = keys();
    let inner = InMemoryStore::new(8);
    let index = InMemoryIndex::new();
    library(&inner, &index, &keys).await;
    let before = names(&inner).await;
    let superseded = superseded(&before, &live(&index).await);

    let hiding = FaultyStore::hiding(&inner, &ObjectRef::new("head-2.cfrt"));
    let outcome = pruned(&hiding, &index, &keys).await;
    assert_eq!(outcome.unremoved.len(), 1, "{outcome:?}");
    assert!(outcome.removed_replicas.is_empty(), "{outcome:?}");
    assert!(outcome.unremoved_replicas.is_empty(), "{outcome:?}");
    assert!(
        names(&inner)
            .await
            .is_superset(&replicas_where(&before, |_| true)),
        "every Keyring replica stays",
    );

    let again = pruned(&inner, &index, &keys).await;
    assert!(again.unremoved.is_empty(), "{again:?}");
    assert_eq!(trashed(&again), superseded);
}

// CK-5, KL-2: the gate holds every live segment to a complete set, not the
// newest alone. A replica lost from the older live segment refuses the run,
// and nothing is removed.
#[tokio::test]
async fn a_short_older_live_segment_is_refused() {
    let keys = keys();
    let store = InMemoryStore::new(8);
    let index = InMemoryIndex::new();
    library(&store, &index, &keys).await;
    let at = checkpoint(&index).await;
    let [older, _newer] = at.keyring().segments() else {
        panic!("the Library stands on two live segments");
    };
    let lost = ControlObjectName::keyring_replica(
        older.generation(),
        older.set_digest(),
        ReplicaPosition::new(0, older.replica_count()).expect("position 0 of 2"),
    )
    .expect("a committed tuple names its replicas");
    store
        .purge(&ObjectRef::new(lost.to_string()))
        .await
        .expect("purging must succeed");
    let before = names(&store).await;

    match refused(&store, &index, &keys).await {
        PruneRefusal::KeyringIncomplete { short, .. } => {
            assert_eq!(short.generation(), older.generation());
            assert_eq!(short.lost(), 1);
        }
        other => panic!("expected the older segment to be refused, got {other:?}"),
    }
    let after = names(&store).await;
    assert!(after.is_superset(&before), "nothing was removed: {after:?}");
}
