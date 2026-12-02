use crate::byte_stream::ByteStream;
use crate::conformance::listing_walk::ListingWalk;
use crate::conformance::store_under_test::StoreUnderTest;
use crate::object_store::ObjectStore;
use crate::suite_calls::patiently;

/// Container-shaped names: 32 hex digits and the extension (spec: FM-3).
///
/// What a narrowed listing exists to leave out, so the cases put them beside
/// the control objects they ask for. They start with a digit and with a letter
/// of the hex alphabet, so neither kind of first character can be mistaken for
/// a control prefix.
pub(crate) const CONTAINERS: [&str; 3] = [
    "0123456789abcdef0123456789abcdef.cfrt",
    "abcdef0123456789abcdef0123456789.cfrt",
    "f0e1d2c3b4a5968778695a4b3c2d1e0f.cfrt",
];

/// A prefix among Container-shaped names lists the control objects it starts,
/// and nothing else.
///
/// Leaving the Containers out is the point of the operation: a caller after the
/// control objects would otherwise page through every Container of the
/// Library to find them.
pub async fn list_by_prefix_lists_only_the_names_it_starts(fixture: &StoreUnderTest) {
    let store = fixture.store();
    for name in CONTAINERS {
        put_object(store, name).await;
    }
    for name in ["head-1.cfrt", "idx-1.cfrt", "key-1-ab-r0-of-1.cfrt"] {
        put_object(store, name).await;
    }

    for (prefix, expected) in [
        ("head-", "head-1.cfrt"),
        ("idx-", "idx-1.cfrt"),
        ("key-", "key-1-ab-r0-of-1.cfrt"),
    ] {
        let walk = ListingWalk::read_by_prefix(store, prefix).await;
        assert_eq!(walk.distinct_names(), [expected], "listing by {prefix:?}");
    }
}

/// A prefix nothing starts with lists nothing, and the listing ends.
pub async fn list_by_prefix_lists_nothing_when_nothing_matches(fixture: &StoreUnderTest) {
    let store = fixture.store();
    for name in CONTAINERS {
        put_object(store, name).await;
    }
    put_object(store, "head-1.cfrt").await;

    let walk = ListingWalk::read_by_prefix(store, "idx-").await;

    assert!(walk.names().is_empty(), "found {:?}", walk.names());
}

/// More matching objects than fit on a page are still walked exactly once,
/// with the objects that do not match left out of every page.
pub async fn list_by_prefix_walks_every_page_exactly_once(fixture: &StoreUnderTest) {
    let store = fixture.store();
    for name in CONTAINERS {
        put_object(store, name).await;
    }

    // One more than two full pages, so the walk has to follow a token and the
    // last page is a partial one.
    let count = fixture.page_size() * 2 + 1;
    let mut expected: Vec<String> = Vec::with_capacity(count);
    for index in 0..count {
        let name = format!("head-{index}.cfrt");
        put_object(store, &name).await;
        expected.push(name);
    }
    expected.sort();

    let walk = ListingWalk::read_by_prefix(store, "head-").await;

    assert_eq!(walk.distinct_names(), expected);
    assert!(
        walk.page_count() > 1,
        "{count} matching objects came back on a single page of {}",
        fixture.page_size()
    );
}

/// A trashed object is left out of a narrowed listing as it is out of the
/// whole one, and its neighbours under the prefix stay.
pub async fn list_by_prefix_leaves_out_trashed_objects(fixture: &StoreUnderTest) {
    let store = fixture.store();
    let removed = put_object(store, "head-1.cfrt").await;
    put_object(store, "head-2.cfrt").await;

    store
        .trash(&removed)
        .await
        .expect("trashing an object must succeed");

    let walk = ListingWalk::read_by_prefix(store, "head-").await;
    assert_eq!(walk.distinct_names(), ["head-2.cfrt"]);
}

/// A prefix that is a whole name lists that name and every longer name it
/// starts, and none it does not.
///
/// `head-1` starts `head-10.cfrt` too: a prefix is about how a name starts, not
/// a name of its own, and an adapter that matched whole words would drop it.
pub async fn list_by_prefix_lists_every_name_the_prefix_starts(fixture: &StoreUnderTest) {
    let store = fixture.store();
    for name in ["head-1.cfrt", "head-10.cfrt", "head-2.cfrt"] {
        put_object(store, name).await;
    }

    let walk = ListingWalk::read_by_prefix(store, "head-1").await;

    assert_eq!(walk.distinct_names(), ["head-1.cfrt", "head-10.cfrt"]);
}

/// Stores an object whose bytes are its own name, and hands back its reference.
pub(crate) async fn put_object(store: &dyn ObjectStore, name: &str) -> coffret_model::ObjectRef {
    patiently("put", || store.put(name, ByteStream::from(name.as_bytes())))
        .await
        .expect("putting an object must succeed")
        .object_ref
}
