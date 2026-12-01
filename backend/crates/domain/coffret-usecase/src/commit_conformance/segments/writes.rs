//! What a commit writes to the Keyring: the segment it adds and nothing else
//! of it, nothing where it adds no Container, and a replacement for a lost
//! newest segment (spec: FM-13, FM-15, KL-16, KL-20).

use coffret_model::LibraryName;

use crate::commit::{commit_batch, PreparedBatch};
use crate::commit_conformance::commit_under_test::CommitUnderTest;
use crate::commit_conformance::counting_store::CountingStore;
use crate::commit_conformance::fixtures::{
    container_id, control_keys, policy, request, request_under,
};
use crate::commit_conformance::library::{added, change, mangle_replica, mapped, Library};

use super::{adding, commit_each, replicas_written, unmerged};

/// FM-15, KL-20, CP-8: a commit that adds one Container to a Library of many
/// writes one segment holding that Container's element only, in as many
/// replicas as the policy declares, and a record of the segment form adding it
/// and removing nothing. No live segment is written again.
pub async fn a_commit_writes_only_the_segment_it_adds(fixture: &CommitUnderTest) {
    let store = fixture.store();
    let index = fixture.index();
    let keys = control_keys();
    commit_each(store, index, &[1, 2, 3, 4], &unmerged()).await;

    Library::upload_container(store, container_id(5)).await;
    let counting = CountingStore::around(store);
    let outcome = commit_batch(request_under(
        &counting,
        index,
        &keys,
        adding(5),
        unmerged(),
    ))
    .await
    .expect("a commit adding one Container must succeed");

    let (segments, removed) = change(&outcome.record);
    assert!(removed.is_empty(), "the commit removes no segment");
    let [segment] = segments else {
        panic!("one segment is added, got {segments:?}");
    };
    let written = replicas_written(&counting);
    assert_eq!(
        written.len(),
        usize::from(policy().replica_count),
        "one segment's replicas and nothing else of the Keyring: {written:?}",
    );
    assert!(
        written
            .iter()
            .all(|(generation, _)| *generation == segment.generation()),
        "every Keyring object written is of the segment added: {written:?}",
    );
    let library = Library::read(store).await;
    assert_eq!(
        mapped(&library.keyring(store, segment).await),
        vec![container_id(5)],
        "the segment holds the Container the commit added and no other",
    );
    assert_eq!(
        mapped(&library.key_table(store, outcome.record.generation()).await),
        (1..=5).map(container_id).collect::<Vec<_>>(),
        "the live segments together map every current Container (spec: KL-7)",
    );
}

/// FM-15: a commit that adds no Container writes no Keyring object and adds
/// no segment.
pub async fn a_commit_adding_no_container_writes_no_keyring_object(fixture: &CommitUnderTest) {
    let store = fixture.store();
    let index = fixture.index();
    let keys = control_keys();
    commit_each(store, index, &[1], &unmerged()).await;

    let counting = CountingStore::around(store);
    let name = LibraryName::parse("renamed").expect("a fixture's name is one");
    let outcome = commit_batch(request_under(
        &counting,
        index,
        &keys,
        PreparedBatch::default().naming(name),
        unmerged(),
    ))
    .await
    .expect("a naming batch commits");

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
}
/// FM-13, FM-15, KL-16: a newest live segment that lost every replica and maps
/// no current Container is still replaced, by a segment mapping nothing, in a
/// commit that adds no Container.
///
/// The newest live segment is never removed by a record that adds none, since
/// the next segment's number is taken past the newest live one (spec: FM-13,
/// KL-10). So a lost newest segment with no current element to carry over
/// would otherwise stay live: every later commit would find it lost again and
/// replace it with nothing, and no reader of the live segments could read it.
/// The commit adds an empty segment in its place, which keeps the numbering
/// moving and leaves no lost segment live.
pub async fn a_lost_newest_segment_mapping_nothing_is_replaced(fixture: &CommitUnderTest) {
    let store = fixture.store();
    let index = fixture.index();
    let keys = control_keys();

    Library::upload_container(store, container_id(1)).await;
    commit_batch(request(store, index, &keys, adding(1)))
        .await
        .expect("a commit into a newly created Library must succeed");
    Library::upload_container(store, container_id(2)).await;
    let newer = added(
        &commit_batch(request(store, index, &keys, adding(2)))
            .await
            .expect("the second commit must succeed")
            .record,
    )
    .clone();
    commit_batch(request(
        store,
        index,
        &keys,
        PreparedBatch::default().removing(vec![container_id(2)]),
    ))
    .await
    .expect("removing the newer segment's one Container must succeed");

    for position in 0..newer.replica_count() {
        mangle_replica(store, &newer, position).await;
    }

    let name = LibraryName::parse("renamed").expect("a fixture's name is one");
    let outcome = commit_batch(request(
        store,
        index,
        &keys,
        PreparedBatch::default().naming(name),
    ))
    .await
    .expect("a lost segment mapping no current Container is replaced");

    let (added_segments, removed) = change(&outcome.record);
    assert_eq!(
        removed,
        &[newer.generation()],
        "the lost segment is removed"
    );
    let [replacement] = added_segments else {
        panic!("one segment replaces the lost one, got {added_segments:?}");
    };
    assert!(replacement.generation() > newer.generation());
    let library = Library::read(store).await;
    assert!(
        library.keyring(store, replacement).await.is_empty(),
        "the replacement maps nothing: the lost segment had no current element",
    );
    assert_eq!(
        mapped(&library.key_table(store, outcome.record.generation()).await),
        vec![container_id(1)],
        "the live segments still map every current Container (spec: KL-7)",
    );
}
