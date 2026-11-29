use crate::catch_up::{remote_head, RemoteHead};
use crate::conformance_library::Library;
use crate::device_state::BatchId;
use crate::fetch::fetch_folders;
use crate::fetch_conformance::fetch_under_test::FetchUnderTest;
use coffret_model::Mtime;

use crate::fetch_conformance::fixtures::{
    at, keys, map, place, plant, policy, request, write, Planted, OLDER,
};
use crate::listing_witness::ListingWitness;
use crate::sync::{sync_folders, SyncRequest};

/// The files another device committed without handles, by path and content.
const UNHANDLED: [(&str, &[u8]); 2] = [
    ("planted/a.jpg", b"a Container no record keeps a handle for"),
    (
        "planted/b.jpg",
        b"another Container no record keeps a handle for",
    ),
];

/// How many files, and so Containers, the case's source device syncs.
///
/// More than the in-memory suite's listing page, so a walk that listed them
/// would take pages of them.
const CONTAINERS: usize = 10;

/// FM-3, FM-12: what a commit, the remote-head poll, a catch-up and a fetch
/// read of Storage's listing is its control objects, and a Container is
/// reached by the handle the catalog keeps for it or by a lookup of its name.
///
/// Against a Library holding many more Containers than control objects. One
/// device syncs a folder in, which is a catch-up and a commit, and another
/// commits two Containers whose records carry no handle, as a writer that did
/// not keep one would. A second device polls for the head, fetches the
/// Library, which is a catch-up and a read of every Container — the two
/// through a lookup of their names, since its catalog keeps no handle for
/// them — polls again, and then syncs a change to one of the two back, which
/// commits the replacement and trashes the Container it superseded, again
/// through a lookup. None of it asks for the unnarrowed listing, and no
/// listing answers with a Container's name.
pub async fn the_control_walks_list_no_container(fixture: &FetchUnderTest) {
    let store = fixture.store();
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
    for file in 0..CONTAINERS {
        write(
            fixture.fs(),
            fixture.source_folder(),
            &format!("{file:02}.jpg"),
            format!("the bytes of file {file}").as_bytes(),
        );
    }

    let witness = ListingWitness::around(store);
    let synced = sync_folders(
        SyncRequest::new(
            &witness,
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
        .with_policy(policy()),
    )
    .await
    .unwrap_or_else(|error| panic!("a sync of the source folder must succeed: {error}"));
    assert_eq!(synced.added.len(), CONTAINERS, "one Container per file");

    let mut unhandled = Vec::new();
    for (path, content) in UNHANDLED {
        unhandled.push(
            plant(
                store,
                fixture.source(),
                &keys,
                Planted {
                    path,
                    content,
                    mtime: Mtime::from_unix_seconds(OLDER),
                    real: true,
                    actual_content: None,
                    meta_len: None,
                    short_by: None,
                    misrecorded: false,
                    unheld: None,
                },
            )
            .await,
        );
    }

    let retry = policy().retry;
    let polled = remote_head(&witness, fixture.target(), &retry, None)
        .await
        .expect("polling for the head must succeed");
    assert_eq!(
        polled,
        RemoteHead::Newer,
        "the target has caught up with nothing"
    );

    let fetched = fetch_folders(request(&witness, fixture, &keys, 2))
        .await
        .unwrap_or_else(|error| panic!("a fetch by a second device must succeed: {error}"));
    assert_eq!(
        fetched.fetched.len(),
        CONTAINERS + UNHANDLED.len(),
        "every file arrives",
    );
    for container_id in &unhandled {
        assert!(
            witness.looked_up(*container_id),
            "a Container the catalog keeps no handle for is looked up by its name",
        );
    }

    let polled = remote_head(&witness, fixture.target(), &retry, None)
        .await
        .expect("polling for the head must succeed");
    assert_eq!(polled, RemoteHead::Current);

    place(
        fixture.fs(),
        fixture.target_folder(),
        "planted/a.jpg",
        b"a planted file, changed on the second device",
    );
    let changed = sync_folders(
        SyncRequest::new(
            &witness,
            fixture.target(),
            &keys,
            fixture.fs(),
            fixture.fs(),
            fixture.fs(),
            fixture.fs(),
            fixture.spool_dir(),
            BatchId::new("run-3"),
            at(3),
        )
        .with_policy(policy()),
    )
    .await
    .unwrap_or_else(|error| panic!("a sync of the changed file must succeed: {error}"));
    let [superseded] = changed.replaced[..] else {
        panic!("one file changed, so one Container is replaced: {changed:?}");
    };
    assert_eq!(superseded, unhandled[0]);
    let untrashed = changed
        .commit
        .as_ref()
        .expect("the change is committed")
        .untrashed
        .len();
    assert_eq!(untrashed, 0, "the superseded Container is trashed");
    assert!(
        witness.looked_up(superseded),
        "the superseded Container's handle came from a lookup of its name",
    );
    assert!(
        !Library::read(store).await.holds_container(superseded),
        "the superseded Container is no longer live",
    );

    assert_eq!(
        witness.unnarrowed_pages(),
        0,
        "no flow here walks the whole listing",
    );
    assert_eq!(
        witness.listed_containers(),
        Vec::<String>::new(),
        "no listing answered with a Container's name",
    );
}
