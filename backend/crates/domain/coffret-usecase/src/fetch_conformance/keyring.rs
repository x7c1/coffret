use crate::commit::ShortKeyring;
use crate::entry_paths::entry_path;
use crate::fetch::{fetch_entry, fetch_folders, EntryFetch, Surfaced};
use crate::fetch_conformance::counting_store::CountingStore;
use crate::fetch_conformance::fetch_under_test::FetchUnderTest;
use crate::fetch_conformance::fixtures::{
    entry_at, entry_request, exists, keys, lose_key, map, overwrite, read, replica_name, request,
    sync_source, write,
};

/// RV-2: a Container the committed Keyring has no key for is reported
/// unreadable, and the rest of the batch is fetched.
///
/// A key-lost marker is a statement about the committed control state and nothing
/// else: the Container stays current, its ciphertext stays where it is, and it
/// leaves the current set only through a genuine committed removal (spec: KL-7,
/// KL-17). So the loss costs exactly the Entries that Container holds — they are
/// reported unreadable rather than fetched (spec: RV-2, RV-7) — and everything else in
/// the run is placed as usual.
///
/// A fetch that failed the whole run here would make one lost key look like a lost
/// Library.
pub async fn a_key_lost_container_is_reported_and_the_rest_is_fetched(fixture: &FetchUnderTest) {
    let keys = keys();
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

    let readable = b"the file whose key survived".as_slice();
    write(fixture.fs(), fixture.source_folder(), "a.jpg", readable);
    write(
        fixture.fs(),
        fixture.source_folder(),
        "b.jpg",
        b"the file whose key is gone",
    );
    sync_source(fixture, &keys, 1).await;

    let key_lost = entry_at(fixture.source(), "b.jpg").await.container_id;
    lose_key(fixture.store(), fixture.source(), key_lost).await;

    let outcome = fetch_folders(request(fixture.store(), fixture, &keys, 2))
        .await
        .unwrap_or_else(|error| panic!("a fetch meeting a lost key must succeed: {error}"));

    assert_eq!(
        outcome.fetched,
        vec![entry_path("a.jpg")],
        "the Container whose key survived was fetched and placed",
    );
    assert_eq!(outcome.key_lost, vec![key_lost]);
    assert_eq!(
        outcome.surfaced,
        vec![Surfaced::KeyLost {
            path: entry_path("b.jpg"),
            container_id: key_lost,
        }],
    );

    assert_eq!(
        read(fixture.fs(), &fixture.target_folder().join("a.jpg")),
        readable
    );
    assert!(
        !exists(fixture.fs(), &fixture.target_folder().join("b.jpg")),
        "a key-lost Container places nothing",
    );
    assert_eq!(
        entry_at(fixture.target(), "b.jpg").await.container_id,
        key_lost,
        "and stays current all the same (spec: KL-17)",
    );

    // The device keeps the marker as a marker: the next fetch reads no
    // replica and reports the Container exactly as this one did (spec: KL-19).
    let counting = CountingStore::around(fixture.store());
    let again = fetch_folders(request(&counting, fixture, &keys, 3))
        .await
        .unwrap_or_else(|error| panic!("a second fetch meeting a lost key must succeed: {error}"));
    assert_eq!(
        counting.keyring_reads(),
        0,
        "the marker kept is what it read"
    );
    assert_eq!(again.key_lost, vec![key_lost]);
    assert_eq!(
        again.surfaced,
        vec![Surfaced::KeyLost {
            path: entry_path("b.jpg"),
            container_id: key_lost,
        }],
    );
    let page = fetch_entry(entry_request(&counting, fixture, &keys, "b.jpg", 4))
        .await
        .unwrap_or_else(|error| panic!("a partial fetch meeting a lost key must succeed: {error}"));
    assert_eq!(
        page.fetch,
        EntryFetch::Surfaced(Surfaced::KeyLost {
            path: entry_path("b.jpg"),
            container_id: key_lost,
        }),
    );
    assert_eq!(counting.keyring_reads(), 0);
}

/// KL-11: a first Keyring replica that will not open costs a read and nothing
/// else.
///
/// One committed valid replica carries the whole logical Keyring, so the replica
/// count is redundancy and never a quorum (spec: KL-6): the walk steps over the
/// position it cannot read and takes the next. That is what makes a degraded set
/// still serve a restore rather than gate one (spec: KL-5, RV-2).
///
/// Repairing it is a separate obligation (spec: KL-13) and no part of a fetch,
/// which is the second half of what this holds and the half nothing in the
/// outcome would show: the run writes nothing to the Library at all. The repair
/// happens where the gate is, before a commit's own write (spec: KL-11), and a
/// read that took it on would be writing on behalf of a person who asked to be
/// handed their files.
pub async fn a_mangled_first_keyring_replica_falls_back(fixture: &FetchUnderTest) {
    let keys = keys();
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

    let content = b"the file behind a degraded Keyring".as_slice();
    write(fixture.fs(), fixture.source_folder(), "a.jpg", content);
    sync_source(fixture, &keys, 1).await;

    let committed = fixture
        .source()
        .checkpoint()
        .await
        .expect("reading the source checkpoint must succeed")
        .expect("the source device committed")
        .keyring()
        .segments()
        .last()
        .expect("a committed Library has a live segment")
        .clone();
    assert!(
        committed.replica_count() >= 2,
        "the case needs a second position to fall back onto (spec: KL-8)",
    );
    overwrite(
        fixture.store(),
        &replica_name(&committed, 0),
        b"not a Keyring replica at all".to_vec(),
    )
    .await;

    let counting = CountingStore::around(fixture.store());
    let outcome = fetch_folders(request(&counting, fixture, &keys, 2))
        .await
        .unwrap_or_else(|error| {
            panic!("a fetch against a degraded Keyring set must succeed: {error}")
        });

    assert_eq!(outcome.fetched, vec![entry_path("a.jpg")]);
    assert!(
        outcome.key_lost.is_empty(),
        "no key was lost, only a replica"
    );
    assert!(outcome.surfaced.is_empty());
    assert_eq!(
        read(fixture.fs(), &fixture.target_folder().join("a.jpg")),
        content
    );
    assert_eq!(
        counting.writes(),
        0,
        "a fetch reads a degraded set and repairs nothing (spec: KL-13, KL-16, RV-2)",
    );
    assert_eq!(
        outcome.short,
        Some(ShortKeyring::new(
            committed.generation(),
            committed.replica_count(),
            1,
            0,
        )),
        "and it tells whoever ran it that the set is short, since nothing it does \
         repairs the set (spec: KL-5, KL-15)",
    );
}

/// A run of one Entry over a short Keyring tells its caller so (spec: KL-5,
/// KL-15).
///
/// The same set a folder fetch reads through above, met by a reader who opens
/// one file. Such a reader never writes, so nothing they do repairs the set or
/// examines it — and the outcome of the run they asked for is the only place
/// they are told. The read that finds it is the run's own catch-up, which moves
/// a catalog that had never caught up and reads the committed Keyring to keep
/// its envelopes (spec: KL-19). The Entry is placed all the same (spec: RV-2).
pub async fn an_entry_fetch_over_a_short_keyring_says_so(fixture: &FetchUnderTest) {
    let keys = keys();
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

    let content = b"the page behind a degraded Keyring".as_slice();
    write(fixture.fs(), fixture.source_folder(), "a.jpg", content);
    sync_source(fixture, &keys, 1).await;

    let committed = fixture
        .source()
        .checkpoint()
        .await
        .expect("reading the source checkpoint must succeed")
        .expect("the source device committed")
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
        .unwrap_or_else(|error| {
            panic!("a partial fetch against a degraded Keyring set must succeed: {error}")
        });

    assert_eq!(fetched.fetch, EntryFetch::Placed);
    assert_eq!(
        fetched.short,
        Some(ShortKeyring::new(
            committed.generation(),
            committed.replica_count(),
            1,
            0,
        )),
    );
    assert_eq!(
        read(fixture.fs(), &fixture.target_folder().join("a.jpg")),
        content
    );
}
