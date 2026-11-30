use coffret_model::{ContainerKind, Generation};

use crate::commit::{commit_batch, CheckpointOutcome, PreparedBatch};
use crate::commit_conformance::commit_under_test::CommitUnderTest;
use crate::commit_conformance::fixtures::{container_id, control_keys, path, prepared, request};
use crate::commit_conformance::library::{added, mapped, Library};
use crate::generations::generation;

/// CP-10: a commit makes the batch the Library's current state (spec: CP-1).
///
/// Four things have to be true together for that claim to mean anything, and
/// only one of them is about the call's return value. The record another device
/// would fetch has to decode to the batch that was committed (spec: FM-15); the
/// Keyring tuple that record names has to be a complete, valid set on Storage
/// (spec: CP-10, KL-1, KL-2); and this device's own Index has to answer the new
/// state without being told again (spec: CP-1, EP-5).
pub async fn a_commit_makes_the_batch_the_current_state(fixture: &CommitUnderTest) {
    let store = fixture.store();
    let index = fixture.index();
    let keys = control_keys();

    Library::upload_container(store, container_id(1)).await;
    Library::upload_container(store, container_id(2)).await;

    let batch = PreparedBatch::adding(vec![
        prepared(1, ContainerKind::OneFile, &["albums/a.jpg"]),
        prepared(2, ContainerKind::Pack, &["books/p-1.png", "books/p-2.png"]),
    ]);
    let outcome = commit_batch(request(store, index, &keys, batch))
        .await
        .expect("a commit into a newly created Library must succeed");

    // The Library's first commit takes generation 1 and succeeds the head it
    // was created with, through the slot that head carries (spec: CP-2,
    // FM-13).
    assert_eq!(outcome.record.generation(), generation(1));
    assert_eq!(outcome.record.prev(), Some(Generation::FIRST));
    assert_eq!(outcome.attempts, 1);
    assert!(matches!(outcome.checkpoint, CheckpointOutcome::NotDue));
    assert!(outcome.untrashed.is_empty());

    let library = Library::read(store).await;
    assert_eq!(
        library.record(store, generation(1)).await,
        outcome.record,
        "the record on Storage is the one the commit reported",
    );

    let keyring = library.key_table(store, generation(1)).await;
    assert_eq!(
        mapped(&keyring),
        vec![container_id(1), container_id(2)],
        "the committed Keyring maps every current Container and no other (spec: KL-7)",
    );
    let segment = added(&outcome.record);
    assert_eq!(segment.generation(), generation(1));
    assert_eq!(
        mapped(&library.keyring(store, segment).await),
        vec![container_id(1), container_id(2)],
        "the segment the commit adds holds the Containers it adds (spec: FM-15, KL-20)",
    );

    for (text, held_by) in [
        ("albums/a.jpg", container_id(1)),
        ("books/p-1.png", container_id(2)),
        ("books/p-2.png", container_id(2)),
    ] {
        let location = index
            .entry_at(&path(text))
            .await
            .expect("asking the Index for a path must succeed")
            .expect("the committed Entry is current");
        assert_eq!(location.container_id, held_by);
    }
    let checkpoint = index
        .checkpoint()
        .await
        .expect("reading the checkpoint must succeed")
        .expect("a committed device stands at a committed state");
    assert_eq!(checkpoint.head_generation(), generation(1));
    assert_eq!(
        checkpoint.keyring(),
        &library.live(store, generation(1)).await.0,
        "the Index stands on the live segments the records leave (spec: KL-20)",
    );
}

/// CP-8, KL-10: a removal leaves the current set, and its object is trashed.
///
/// The record is what makes the Container non-current (spec: CP-1, CP-14) and
/// trashing the object is what happens after, which is why the two are asserted
/// separately. Trashed and not purged: the object leaves the listing and stays
/// restorable, which is what removing a Container means. The batch also moves
/// an Entry Path from the Container it removes to the one it adds, which is the
/// reordering EP-6 exists for: removals leave the path map before additions
/// enter it.
pub async fn a_removal_leaves_the_current_set_and_is_trashed(fixture: &CommitUnderTest) {
    let store = fixture.store();
    let index = fixture.index();
    let keys = control_keys();

    for seed in [1, 2, 3] {
        Library::upload_container(store, container_id(seed)).await;
    }
    let first = PreparedBatch::adding(vec![
        prepared(1, ContainerKind::OneFile, &["albums/a.jpg"]),
        prepared(2, ContainerKind::OneFile, &["albums/b.jpg"]),
    ]);
    commit_batch(request(store, index, &keys, first))
        .await
        .expect("the first commit must succeed");

    // Container 3 replaces Container 1 at the same Entry Path.
    let second =
        PreparedBatch::adding(vec![prepared(3, ContainerKind::OneFile, &["albums/a.jpg"])])
            .removing(vec![container_id(1)]);
    let outcome = commit_batch(request(store, index, &keys, second))
        .await
        .expect("replacing a Container must succeed");

    assert_eq!(outcome.record.generation(), generation(2));
    assert_eq!(outcome.record.prev(), Some(generation(1)));
    assert_eq!(outcome.record.removals(), vec![container_id(1)]);
    assert!(
        outcome.untrashed.is_empty(),
        "every removed Container's object was trashed",
    );

    let library = Library::read(store).await;
    assert!(
        !library.holds_container(container_id(1)),
        "a removed Container's object leaves the listing",
    );
    assert!(library.holds_container(container_id(2)));
    assert!(library.holds_container(container_id(3)));

    let keyring = library.key_table(store, generation(2)).await;
    assert_eq!(
        mapped(&keyring),
        vec![container_id(2), container_id(3)],
        "the live segments cover (current - removals) union additions (spec: CP-8, KL-20)",
    );
    let segment = added(&outcome.record);
    assert_eq!(
        segment.generation(),
        generation(2),
        "each commit adds a segment of its own (spec: KL-9, KL-10)",
    );
    assert_eq!(
        mapped(&library.keyring(store, segment).await),
        vec![container_id(3)],
        "the segment holds only what the commit added (spec: FM-15)",
    );

    let moved = index
        .entry_at(&path("albums/a.jpg"))
        .await
        .expect("asking the Index for a path must succeed")
        .expect("the path is still current, held by the replacement");
    assert_eq!(moved.container_id, container_id(3));
}
