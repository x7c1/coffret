//! Which live segments a commit merges and rebuilds, and how much of them it
//! carries over (spec: FM-15, FM-17, KL-20).

use std::collections::BTreeSet;

use coffret_format::{unwrap_container_key, Purpose};
use coffret_model::{
    ContainerId, ContainerKeyStatus, ContainerKind, Generation, JournalRecord, KeyringCommitment,
};

use crate::commit::{
    catch_up, commit_batch, read_committed, CommitPolicy, ControlKeys, PreparedBatch, SegmentPolicy,
};
use crate::commit_conformance::commit_under_test::CommitUnderTest;
use crate::commit_conformance::counting_store::CountingStore;
use crate::commit_conformance::fixtures::{
    container_id, control_keys, policy, prepared, purpose_key, request_under,
};
use crate::commit_conformance::library::{added, change, mapped, Library};
use crate::error_chains::every_link;
use crate::object_store::ObjectStore;

use super::{adding, commit_each, replicas_written, unmerged};

/// FM-15, FM-17: once more small segments are live than the policy allows,
/// the commit merges them, and the one record that adds its own segment
/// carries the merge: the merged segment holds their current elements and the
/// batch's, and the record removes every one it merged.
pub async fn small_segments_are_merged_in_the_record_that_adds_a_segment(
    fixture: &CommitUnderTest,
) {
    let store = fixture.store();
    let index = fixture.index();
    let merging = policy().with_segment_policy(SegmentPolicy {
        small_segment_limit: 2,
        ..SegmentPolicy::default()
    });
    let records = commit_each(store, index, &[1, 2], &merging).await;

    // The first commit left two small segments live, the first head's and its
    // own; the second would have left three.
    let first = added(&records[0]).clone();
    let (segments, removed) = change(&records[1]);
    assert_eq!(
        removed,
        &[Generation::FIRST, first.generation()],
        "the record removes the segments it merged",
    );
    let [merged] = segments else {
        panic!("one merged segment is added, got {segments:?}");
    };
    let library = Library::read(store).await;
    assert_eq!(
        mapped(&library.keyring(store, merged).await),
        vec![container_id(1), container_id(2)],
        "the merged segment holds what the merged ones held and the batch's",
    );
    assert_eq!(
        mapped(&library.key_table(store, records[1].generation()).await),
        vec![container_id(1), container_id(2)],
    );
}

/// FM-15, KL-20: a segment more than half of whose elements are no longer
/// current is rebuilt out of its current elements, carried by the record that
/// adds the batch's segment.
pub async fn a_mostly_stale_segment_is_rebuilt_in_the_record_that_adds_a_segment(
    fixture: &CommitUnderTest,
) {
    let store = fixture.store();
    let index = fixture.index();
    let keys = control_keys();
    for seed in 1..=4 {
        Library::upload_container(store, container_id(seed)).await;
    }
    let first = commit_batch(request_under(
        store,
        index,
        &keys,
        PreparedBatch::adding(
            (1..=4)
                .map(|seed| {
                    prepared(
                        seed,
                        ContainerKind::OneFile,
                        &[&format!("albums/{seed}.jpg")],
                    )
                })
                .collect(),
        ),
        unmerged(),
    ))
    .await
    .expect("the first commit must succeed");
    let four = added(&first.record).clone();

    Library::upload_container(store, container_id(5)).await;
    let outcome = commit_batch(request_under(
        store,
        index,
        &keys,
        adding(5).removing(vec![container_id(1), container_id(2), container_id(3)]),
        unmerged(),
    ))
    .await
    .expect("a commit removing most of a segment must succeed");

    let (segments, removed) = change(&outcome.record);
    assert_eq!(
        removed,
        &[four.generation()],
        "the stale segment is removed"
    );
    let [rebuilt] = segments else {
        panic!("one segment carries the rebuild and the batch, got {segments:?}");
    };
    let library = Library::read(store).await;
    assert_eq!(
        mapped(&library.keyring(store, rebuilt).await),
        vec![container_id(4), container_id(5)],
        "the rebuilt segment holds the stale one's current element and the batch's",
    );
    assert_eq!(
        mapped(&library.key_table(store, outcome.record.generation()).await),
        vec![container_id(4), container_id(5)],
    );
}

/// The suite's policy with segments of at most six elements, so that a few
/// one-Container commits leave small segments holding more elements, all
/// told, than one commit carries over; small segments are merged once more
/// than `limit` are live.
fn six_a_segment(limit: usize) -> CommitPolicy {
    policy().with_segment_policy(SegmentPolicy {
        element_cap: 6,
        small_segment_limit: limit,
        ..SegmentPolicy::default()
    })
}

/// The generations a record removes, as a set.
fn removed_by(record: &JournalRecord) -> BTreeSet<Generation> {
    change(record).1.iter().copied().collect()
}

/// The generations of the segments a record adds.
fn added_by(record: &JournalRecord) -> Vec<Generation> {
    change(record)
        .0
        .iter()
        .map(KeyringCommitment::generation)
        .collect()
}

/// The Containers the segments a record adds map, all told.
async fn mapped_by_added(store: &dyn ObjectStore, record: &JournalRecord) -> Vec<ContainerId> {
    let library = Library::read(store).await;
    let mut ids = Vec::new();
    for segment in change(record).0 {
        ids.extend(mapped(&library.keyring(store, segment).await));
    }
    ids.sort();
    ids
}

/// FM-17, FM-15: with more small segments live than the policy allows, whose
/// elements are more than one commit carries over, a commit that adds a
/// Container merges only the smallest of them that fit in the cap and leaves
/// the rest live; the next commit that adds a Container merges more of them.
/// Throughout, every current Container is mapped by exactly one live segment,
/// and a device with no Index catches up and opens every one (spec: KL-20).
pub async fn small_segments_are_merged_a_segments_worth_at_a_time(fixture: &CommitUnderTest) {
    let store = fixture.store();
    let index = fixture.index();
    let keys = control_keys();
    // The first head's segment, mapping nothing, and eight of one element each:
    // eight elements among nine small segments.
    let singles = commit_each(
        store,
        index,
        &[1, 2, 3, 4, 5, 6, 7, 8],
        &six_a_segment(usize::MAX),
    )
    .await;
    let single: Vec<Generation> = singles
        .iter()
        .map(|record| added(record).generation())
        .collect();

    let merging = six_a_segment(2);
    let first = commit_each(store, index, &[9], &merging).await.remove(0);
    let expected: BTreeSet<Generation> = std::iter::once(Generation::FIRST)
        .chain(single[..6].iter().copied())
        .collect();
    assert_eq!(
        removed_by(&first),
        expected,
        "the smallest segments, ties by generation, are merged up to six elements",
    );
    assert_eq!(
        mapped_by_added(store, &first).await,
        [1, 2, 3, 4, 5, 6, 9].map(container_id).to_vec(),
        "what is added holds the merged elements and the batch's",
    );
    let library = Library::read(store).await;
    let live = library.live(store, first.generation()).await.0;
    for left in &single[6..] {
        assert!(
            live.segments()
                .iter()
                .any(|segment| segment.generation() == *left),
            "{left:?} does not fit and stays live: {live:?}",
        );
    }

    let second = commit_each(store, index, &[10], &merging).await.remove(0);
    let removed = removed_by(&second);
    for left in &single[6..] {
        assert!(
            removed.contains(left),
            "the next commit merges {left:?}, left live before: {removed:?}",
        );
    }

    let all: Vec<u8> = (1..=10).collect();
    assert_each_mapped_once_and_opened(fixture, &keys, second.generation(), &all).await;
}

/// That at `head` every current Container — `seeds` — is mapped by exactly one
/// live segment, and that a device with no Index catches up and opens each
/// with the key it was committed with (spec: KL-7, KL-20).
async fn assert_each_mapped_once_and_opened(
    fixture: &CommitUnderTest,
    keys: &ControlKeys,
    head: Generation,
    seeds: &[u8],
) {
    let store = fixture.store();
    let library = Library::read(store).await;
    let (live, current) = library.live(store, head).await;
    let expected: Vec<ContainerId> = seeds.iter().copied().map(container_id).collect();
    assert_eq!(current.iter().copied().collect::<Vec<_>>(), expected);
    let mut mapping: Vec<ContainerId> = Vec::new();
    for segment in live.segments() {
        mapping.extend(
            mapped(&library.keyring(store, segment).await)
                .into_iter()
                .filter(|id| current.contains(id)),
        );
    }
    mapping.sort();
    assert_eq!(
        mapping, expected,
        "every current Container is mapped by exactly one live segment",
    );

    let other = fixture.other();
    let caught = catch_up(store, other, keys, &policy().retry)
        .await
        .expect("a device with nothing catches up");
    let read = read_committed(store, other, keys, &policy().retry, &caught.listing, &live)
        .await
        .unwrap_or_else(|error| panic!("the live segments must read: {}", every_link(&error)));
    let wrap = purpose_key(Purpose::ContainerWrap);
    let opened: Vec<(ContainerId, [u8; 32])> = read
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
        seeds
            .iter()
            .map(|seed| (container_id(*seed), [*seed; 32]))
            .collect::<Vec<_>>(),
        "every current Container opens, with the key it was committed with",
    );
}

/// FM-17, FM-15: a commit whose candidates are a mostly stale segment and more
/// small segments than the policy allows carries over at most the cap from
/// them all told: it rebuilds the stale one first, then merges the smallest
/// small ones that fit in what is left, and leaves the rest live.
pub async fn a_commit_carries_over_at_most_the_cap_from_rebuilds_and_merges(
    fixture: &CommitUnderTest,
) {
    let store = fixture.store();
    let index = fixture.index();
    let keys = control_keys();
    let unmerged = six_a_segment(usize::MAX);
    for seed in 1..=4 {
        Library::upload_container(store, container_id(seed)).await;
    }
    let four = commit_batch(request_under(
        store,
        index,
        &keys,
        PreparedBatch::adding(
            (1..=4)
                .map(|seed| {
                    prepared(
                        seed,
                        ContainerKind::OneFile,
                        &[&format!("albums/{seed}.jpg")],
                    )
                })
                .collect(),
        ),
        unmerged.clone(),
    ))
    .await
    .expect("the first commit must succeed");
    let four = added(&four.record).generation();
    let singles = commit_each(store, index, &[5, 6, 7, 8, 9, 10], &unmerged).await;
    let single: Vec<Generation> = singles
        .iter()
        .map(|record| added(record).generation())
        .collect();

    // Removing three of the four leaves that segment mostly stale, with one
    // current element; seven small segments hold six more.
    Library::upload_container(store, container_id(11)).await;
    let outcome = commit_batch(request_under(
        store,
        index,
        &keys,
        adding(11).removing(vec![container_id(1), container_id(2), container_id(3)]),
        six_a_segment(2),
    ))
    .await
    .expect("the commit must succeed");

    let expected: BTreeSet<Generation> = [four, Generation::FIRST]
        .into_iter()
        .chain(single[..5].iter().copied())
        .collect();
    assert_eq!(
        removed_by(&outcome.record),
        expected,
        "the stale segment is rebuilt, and the small ones merged while they fit",
    );
    let carried: Vec<ContainerId> = mapped_by_added(store, &outcome.record)
        .await
        .into_iter()
        .filter(|id| *id != container_id(11))
        .collect();
    assert_eq!(
        carried,
        [4, 5, 6, 7, 8, 9].map(container_id).to_vec(),
        "six elements, the cap, are carried over besides the batch's",
    );
    assert!(
        !added_by(&outcome.record).is_empty(),
        "the record adds the segments that carry them",
    );
    let library = Library::read(store).await;
    let live = library.live(store, outcome.record.generation()).await.0;
    assert!(
        live.segments()
            .iter()
            .any(|segment| segment.generation() == single[5]),
        "the small segment that does not fit stays live: {live:?}",
    );
    let current: Vec<u8> = (4..=11).collect();
    assert_each_mapped_once_and_opened(fixture, &keys, outcome.record.generation(), &current).await;
}

/// FM-15, CP-8: a commit that adds no Container writes no Keyring object even
/// where it leaves a segment mostly stale: the record adds and removes no
/// segment, and the stale one stays live until a commit that adds Containers
/// rebuilds it.
pub async fn a_commit_adding_no_container_leaves_a_stale_segment_live(fixture: &CommitUnderTest) {
    let store = fixture.store();
    let index = fixture.index();
    let keys = control_keys();
    for seed in 1..=4 {
        Library::upload_container(store, container_id(seed)).await;
    }
    let first = commit_batch(request_under(
        store,
        index,
        &keys,
        PreparedBatch::adding(
            (1..=4)
                .map(|seed| {
                    prepared(
                        seed,
                        ContainerKind::OneFile,
                        &[&format!("albums/{seed}.jpg")],
                    )
                })
                .collect(),
        ),
        unmerged(),
    ))
    .await
    .expect("the first commit must succeed");
    let four = added(&first.record).clone();

    let counting = CountingStore::around(store);
    let outcome = commit_batch(request_under(
        &counting,
        index,
        &keys,
        PreparedBatch::default().removing(vec![container_id(1), container_id(2), container_id(3)]),
        unmerged(),
    ))
    .await
    .expect("a commit removing most of a segment must succeed");

    assert_eq!(
        change(&outcome.record),
        (&[][..], &[][..]),
        "the record adds and removes no segment",
    );
    assert!(
        replicas_written(&counting).is_empty(),
        "no Keyring object is written: {:?}",
        counting.written(),
    );
    let library = Library::read(store).await;
    let live = library.live(store, outcome.record.generation()).await.0;
    assert!(
        live.segments().contains(&four),
        "the stale segment stays live: {live:?}",
    );
}
