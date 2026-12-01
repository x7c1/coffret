//! A Container whose recorded handle no longer opens.
//!
//! The handle a record carries is a cache, and a reader that cannot open the
//! object it names falls back to a lookup of the Container's name rather than
//! failing (spec: FM-3, FM-15). These cases move a Container's object to a new
//! handle on a store that mints identifiers — the same bytes under the same
//! name, the old handle gone — and fetch it through a catalog that still holds
//! the old one; and take it away altogether, where the fetch still fails.
//!
//! Not part of the backend suite: the cases need a store whose handles they
//! can move, which the in-memory store that mints identifiers is.

use crate::conformance_library::replace;
use crate::error::Error;
use crate::fetch::{fetch_entry, fetch_folders, EntryFetch, FetchError};
use crate::fetch_conformance::create_library;
use crate::fetch_conformance::fetch_under_test::FetchUnderTest;
use crate::fetch_conformance::fixtures::{
    container_handle, entry_request, keys, map, read, request, sync_source, write,
};
use crate::in_memory_index::InMemoryIndex;
use crate::in_memory_minting_store::InMemoryMintingStore;
use crate::missing::Missing;
use coffret_model::ContainerId;

/// The one file the source device carries in, and what it holds.
const FILE: (&str, &[u8]) = ("a.jpg", b"the bytes behind a handle that moved");

/// A Library whose one Container the source device synced, recorded with the
/// handle its upload was answered with, and that Container's ID.
async fn library() -> (FetchUnderTest, ContainerId) {
    let fixture = FetchUnderTest::new(
        Box::new(InMemoryMintingStore::new(16)),
        Box::new(InMemoryIndex::new()),
        Box::new(InMemoryIndex::new()),
    );
    create_library(&fixture).await;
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
    write(fixture.fs(), fixture.source_folder(), FILE.0, FILE.1);
    let synced = sync_source(&fixture, &keys(), 1).await;
    let [container_id] = synced.added[..] else {
        panic!("one file is one Container: {synced:?}");
    };
    (fixture, container_id)
}

/// Puts the Container's bytes back under its name as a new object, and takes
/// the old one away: the handle the record carries now names nothing.
async fn move_handle(fixture: &FetchUnderTest, container_id: ContainerId) {
    let store = fixture.store();
    let recorded = container_handle(store, container_id).await;
    let bytes = store
        .get(&recorded, None)
        .await
        .expect("the Container is readable before it moves")
        .into_bytes()
        .await
        .expect("draining the Container must succeed");
    replace(store, &container_id.object_name(), bytes).await;
    assert_ne!(
        container_handle(store, container_id).await,
        recorded,
        "the Container stands under a new handle",
    );
}

// FM-3, FM-15: a folder fetch whose catalog names the Container by a handle
// Storage no longer holds looks its name up and fetches the object found.
#[tokio::test]
async fn a_folder_fetch_reads_a_container_by_its_name_when_its_handle_is_gone() {
    let (fixture, container_id) = library().await;
    move_handle(&fixture, container_id).await;

    let outcome = fetch_folders(request(fixture.store(), &fixture, &keys(), 2))
        .await
        .unwrap_or_else(|error| panic!("a Container still under its name is fetched: {error}"));

    assert_eq!(outcome.containers, vec![container_id]);
    assert_eq!(
        read(fixture.fs(), &fixture.target_folder().join(FILE.0)),
        FILE.1
    );
}

// FM-3, FM-15: so does a fetch of one Entry, which reads the Container's front
// and then its parcels through the handle the lookup found.
#[tokio::test]
async fn an_entry_fetch_reads_a_container_by_its_name_when_its_handle_is_gone() {
    let (fixture, container_id) = library().await;
    move_handle(&fixture, container_id).await;

    let fetched = fetch_entry(entry_request(fixture.store(), &fixture, &keys(), FILE.0, 2))
        .await
        .unwrap_or_else(|error| panic!("a Container still under its name is fetched: {error}"));

    assert_eq!(fetched.fetch, EntryFetch::Placed);
    assert_eq!(
        read(fixture.fs(), &fixture.target_folder().join(FILE.0)),
        FILE.1
    );
}

// FM-15: a Container gone from its handle and from its name is not there to
// fall back on, and the fetch fails with Storage's own answer.
#[tokio::test]
async fn a_container_gone_under_its_name_too_still_fails() {
    let (fixture, container_id) = library().await;
    let store = fixture.store();
    store
        .purge(&container_handle(store, container_id).await)
        .await
        .expect("purging the Container must succeed");

    let result = fetch_folders(request(store, &fixture, &keys(), 2)).await;

    assert!(
        matches!(
            &result,
            Err(FetchError::Storage(Error::NotFound {
                missing: Missing::Object(_),
            }))
        ),
        "expected Storage's own refusal, got {:?}",
        result.as_ref().err(),
    );
}
