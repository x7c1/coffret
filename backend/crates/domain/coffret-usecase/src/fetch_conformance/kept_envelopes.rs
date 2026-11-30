use std::collections::BTreeSet;

use crate::catch_up::{catch_up_catalog, CatchUpRequest};
use crate::commit::catch_up;
use crate::commit::ShortKeyring;
use crate::device_state::BatchId;
use crate::entry_paths::entry_path;
use crate::fetch::{fetch_entry, fetch_folders, EntryFetch, LibraryKeys};
use crate::fetch_conformance::counting_store::CountingStore;
use crate::fetch_conformance::fetch_under_test::FetchUnderTest;
use crate::fetch_conformance::fixtures::{
    at, entry_at, entry_request, keys, map, overwrite, policy, read, replica_name, request,
    sync_source, write,
};
use crate::index::Index;
use crate::sync::{sync_folders, SyncRequest};

/// Maps both devices' folders at the Library root.
async fn map_both(fixture: &FetchUnderTest) {
    map(
        fixture.source(),
        fixture.fs(),
        None,
        fixture.source_folder(),
    )
    .await;
    map(
        fixture.target(),
        fixture.fs(),
        None,
        fixture.target_folder(),
    )
    .await;
}

/// Catches the target device's catalog up as a person's catch-up does
/// (spec: CK-9).
async fn catch_up_target(fixture: &FetchUnderTest, keys: &LibraryKeys, run: i64) {
    let mut request = CatchUpRequest::new(
        fixture.store(),
        fixture.target(),
        keys,
        fixture.fs(),
        at(run),
    );
    request.policy = policy();
    catch_up_catalog(request)
        .await
        .unwrap_or_else(|error| panic!("catching the target up must succeed: {error}"));
}

/// How many of the Containers holding `paths` `index` keeps an envelope of
/// from the generation its checkpoint names (spec: KL-19).
async fn kept_at_checkpoint(index: &dyn Index, paths: &[&str]) -> usize {
    let checkpoint = index
        .checkpoint()
        .await
        .expect("reading the checkpoint must succeed")
        .expect("the catalog stands at a committed state");
    let mut ids = BTreeSet::new();
    for path in paths {
        ids.insert(entry_at(index, path).await.container_id);
    }
    index
        .kept_envelopes(&ids)
        .await
        .expect("reading the kept envelopes must succeed")
        .values()
        .filter(|kept| kept.taken_at(&checkpoint))
        .count()
}

/// KL-19: once a device has caught up, a fetch of a Container another device
/// committed opens it with the envelope the device keeps, and reads no Keyring
/// replica from Storage.
///
/// The catch-up that moved the catalog read the committed Keyring once and
/// kept its envelopes; a fetch after it, of one Entry or of a folder, reads the
/// Container and nothing of the Keyring. The replicas on Storage stay what a
/// restore and a repair rely on (spec: KL-6, KL-11, KL-13).
pub async fn a_fetch_after_a_catch_up_reads_no_keyring_replica(fixture: &FetchUnderTest) {
    let keys = keys();
    map_both(fixture).await;
    write(fixture.fs(), fixture.source_folder(), "a.jpg", b"first");
    sync_source(fixture, &keys, 1).await;
    catch_up_target(fixture, &keys, 2).await;

    // Another commit, by the other device, after this one last caught up.
    write(fixture.fs(), fixture.source_folder(), "b.jpg", b"second");
    sync_source(fixture, &keys, 3).await;
    catch_up_target(fixture, &keys, 4).await;
    assert_eq!(
        kept_at_checkpoint(fixture.target(), &["a.jpg", "b.jpg"]).await,
        2,
        "the catch-up kept the envelopes of the generation it reached",
    );

    let counting = CountingStore::around(fixture.store());
    let fetched = fetch_entry(entry_request(&counting, fixture, &keys, "b.jpg", 5))
        .await
        .unwrap_or_else(|error| panic!("a partial fetch must succeed: {error}"));
    assert_eq!(fetched.fetch, EntryFetch::Placed);
    assert_eq!(
        fetched.short, None,
        "nothing was read of the Keyring to find"
    );
    assert_eq!(
        counting.keyring_reads(),
        0,
        "the Container another device committed is opened with the envelope kept"
    );

    let counting = CountingStore::around(fixture.store());
    let outcome = fetch_folders(request(&counting, fixture, &keys, 6))
        .await
        .unwrap_or_else(|error| panic!("a fetch must succeed: {error}"));
    assert_eq!(outcome.fetched, vec![entry_path("a.jpg")]);
    assert_eq!(counting.keyring_reads(), 0, "and so is a folder's");
    assert_eq!(
        read(fixture.fs(), &fixture.target_folder().join("b.jpg")),
        b"second"
    );
}

/// KL-19: a device that keeps no envelope of a current Container — an Index
/// an upgrade gave the table empty, or one a catch-up that keeps nothing
/// brought to the head — still fetches it. The fetch reads the committed
/// Keyring as it always has and keeps what it read, so the next fetch reads no
/// replica.
pub async fn a_fetch_where_no_envelope_is_kept_reads_the_keyring_and_keeps_it(
    fixture: &FetchUnderTest,
) {
    let keys = keys();
    map_both(fixture).await;
    write(fixture.fs(), fixture.source_folder(), "a.jpg", b"first");
    write(fixture.fs(), fixture.source_folder(), "b.jpg", b"second");
    sync_source(fixture, &keys, 1).await;
    // The commit flow's own catch-up, which keeps nothing: a write run reads
    // the Keyring in its commit and keeps what it commits.
    catch_up(
        fixture.store(),
        fixture.target(),
        keys.control(),
        &policy().retry,
    )
    .await
    .unwrap_or_else(|error| panic!("catching the target up must succeed: {error}"));
    assert_eq!(
        kept_at_checkpoint(fixture.target(), &["a.jpg", "b.jpg"]).await,
        0,
        "the case starts from a device that keeps nothing",
    );

    let counting = CountingStore::around(fixture.store());
    let fetched = fetch_entry(entry_request(&counting, fixture, &keys, "a.jpg", 2))
        .await
        .unwrap_or_else(|error| panic!("a partial fetch must succeed: {error}"));
    assert_eq!(fetched.fetch, EntryFetch::Placed);
    assert!(
        counting.keyring_reads() > 0,
        "with nothing kept, the fetch reads the Keyring"
    );
    assert_eq!(
        kept_at_checkpoint(fixture.target(), &["a.jpg", "b.jpg"]).await,
        2,
        "and keeps every envelope it read",
    );

    let counting = CountingStore::around(fixture.store());
    let fetched = fetch_entry(entry_request(&counting, fixture, &keys, "b.jpg", 3))
        .await
        .unwrap_or_else(|error| panic!("a partial fetch must succeed: {error}"));
    assert_eq!(fetched.fetch, EntryFetch::Placed);
    assert_eq!(
        counting.keyring_reads(),
        0,
        "the next fetch reads no replica"
    );
    assert_eq!(
        read(fixture.fs(), &fixture.target_folder().join("b.jpg")),
        b"second"
    );
}

/// KL-19: a commit made on this device keeps the envelopes of the generation it
/// selected — the Containers it added among them — so a fetch on the device
/// that committed reads no replica either.
pub async fn a_commit_keeps_the_envelopes_of_the_generation_it_selected(fixture: &FetchUnderTest) {
    let keys = keys();
    map_both(fixture).await;
    write(fixture.fs(), fixture.source_folder(), "a.jpg", b"first");
    sync_source(fixture, &keys, 1).await;
    assert_eq!(kept_at_checkpoint(fixture.source(), &["a.jpg"]).await, 1);

    write(fixture.fs(), fixture.source_folder(), "b.jpg", b"second");
    sync_source(fixture, &keys, 2).await;
    assert_eq!(
        kept_at_checkpoint(fixture.source(), &["a.jpg", "b.jpg"]).await,
        2,
        "the second commit keeps the Container it added and the one it carried over",
    );
}

/// KL-19: a catch-up that starts from an Index Snapshot — a restore, which is
/// how a device that has just joined reaches the head (spec: CK-9, RV-1) —
/// keeps the envelopes of the generation the Snapshot's checkpoint names, so
/// the first fetch after it reads no replica.
pub async fn a_restore_keeps_the_envelopes_of_the_generation_it_reached(fixture: &FetchUnderTest) {
    let keys = keys();
    map_both(fixture).await;
    write(fixture.fs(), fixture.source_folder(), "a.jpg", b"first");
    // Checkpointed at every commit, so the target's catch-up adopts the
    // Snapshot rather than replaying the Journal.
    sync_folders(
        SyncRequest::new(
            fixture.store(),
            fixture.source(),
            &keys,
            fixture.fs(),
            fixture.fs(),
            fixture.fs(),
            fixture.fs(),
            fixture.spool_dir(),
            BatchId::new("run-1"),
            at(1),
        )
        .with_policy(policy().with_checkpoint_threshold(1)),
    )
    .await
    .unwrap_or_else(|error| panic!("a sync of the source folder must succeed: {error}"));

    catch_up_target(fixture, &keys, 2).await;
    assert!(
        fixture
            .target()
            .snapshot()
            .await
            .expect("reading the target's catalog must succeed")
            .adopted_from()
            .is_some(),
        "the case is about a catalog restored from a Snapshot",
    );
    assert_eq!(kept_at_checkpoint(fixture.target(), &["a.jpg"]).await, 1);

    let counting = CountingStore::around(fixture.store());
    let outcome = fetch_folders(request(&counting, fixture, &keys, 3))
        .await
        .unwrap_or_else(|error| panic!("a fetch must succeed: {error}"));
    assert_eq!(outcome.fetched, vec![entry_path("a.jpg")]);
    assert_eq!(counting.keyring_reads(), 0);
}

/// KL-15, KL-19: a fetch that keeps no envelope it may use reads the committed
/// Keyring, and so is a run that read the set: where it had to step over a
/// replica, it says the set is short on its outcome. The fetch after it opens
/// its Container with the envelopes that read kept, reads no replica, and says
/// nothing of the set.
pub async fn a_fetch_that_reads_the_keyring_reports_what_it_found_and_the_next_does_not(
    fixture: &FetchUnderTest,
) {
    let keys = keys();
    map_both(fixture).await;
    write(fixture.fs(), fixture.source_folder(), "a.jpg", b"first");
    write(fixture.fs(), fixture.source_folder(), "b.jpg", b"second");
    sync_source(fixture, &keys, 1).await;
    catch_up(
        fixture.store(),
        fixture.target(),
        keys.control(),
        &policy().retry,
    )
    .await
    .unwrap_or_else(|error| panic!("catching the target up must succeed: {error}"));
    let committed = fixture
        .target()
        .checkpoint()
        .await
        .expect("reading the checkpoint must succeed")
        .expect("the target stands at a committed state")
        .keyring()
        .segments()
        .last()
        .expect("a committed Library has a live segment")
        .clone();
    overwrite(
        fixture.store(),
        &replica_name(&committed, 0),
        b"not a Keyring replica at all".to_vec(),
    )
    .await;

    let fetched = fetch_entry(entry_request(fixture.store(), fixture, &keys, "a.jpg", 2))
        .await
        .unwrap_or_else(|error| panic!("a partial fetch must succeed: {error}"));
    assert_eq!(fetched.fetch, EntryFetch::Placed);
    assert_eq!(
        fetched.short,
        Some(ShortKeyring::new(
            committed.generation(),
            committed.replica_count(),
            1,
            0,
        )),
        "the fetch read the set, so it says what it found",
    );

    let counting = CountingStore::around(fixture.store());
    let fetched = fetch_entry(entry_request(&counting, fixture, &keys, "b.jpg", 3))
        .await
        .unwrap_or_else(|error| panic!("a partial fetch must succeed: {error}"));
    assert_eq!(fetched.fetch, EntryFetch::Placed);
    assert_eq!(counting.keyring_reads(), 0);
    assert_eq!(
        fetched.short, None,
        "a fetch that read no replica reports nothing of the set"
    );
}
