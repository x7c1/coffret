use crate::conformance::narrowed_listing::{put_object, CONTAINERS};
use crate::conformance::store_under_test::StoreUnderTest;

/// A name that is stored is found, under that name and readable through the
/// reference the lookup gives, and a longer name it starts is not.
///
/// Beside it are `head-1.cfrt.cfrt`, which the name starts, and
/// `head-10.cfrt`, which starts with all of it but its extension: a lookup that
/// matched by prefix, or by a provider's matching of words, would answer with
/// them too.
pub async fn objects_named_finds_a_stored_name(fixture: &StoreUnderTest) {
    let store = fixture.store();
    for name in CONTAINERS {
        put_object(store, name).await;
    }
    for name in ["head-1.cfrt", "head-10.cfrt", "head-1.cfrt.cfrt"] {
        put_object(store, name).await;
    }

    let found = store
        .objects_named("head-1.cfrt")
        .await
        .expect("looking a name up must succeed");

    let [object] = found.as_slice() else {
        panic!("expected exactly one object, found {found:?}");
    };
    assert_eq!(object.name, "head-1.cfrt");
    let stored = store
        .get(&object.object_ref, None)
        .await
        .expect("the reference a lookup reports must be readable");
    assert_eq!(stored.into_bytes().await.unwrap(), b"head-1.cfrt");
}

/// A name nothing is stored under is found nowhere, whatever is stored under
/// names it starts or names that start it.
pub async fn objects_named_misses_a_name_not_stored(fixture: &StoreUnderTest) {
    let store = fixture.store();
    for name in CONTAINERS {
        put_object(store, name).await;
    }
    for name in ["head-1.cfrt", "head-10.cfrt"] {
        put_object(store, name).await;
    }

    for name in ["head-2.cfrt", "head-1", "head-1.cfr"] {
        let found = store
            .objects_named(name)
            .await
            .expect("looking a name up must succeed");
        assert!(found.is_empty(), "looking up {name:?} found {found:?}");
    }
}

/// A trashed object is not live, so a lookup does not find it, and an object
/// beside it is still found.
pub async fn objects_named_skips_a_trashed_object(fixture: &StoreUnderTest) {
    let store = fixture.store();
    let removed = put_object(store, "head-1.cfrt").await;
    put_object(store, "head-2.cfrt").await;

    store
        .trash(&removed)
        .await
        .expect("trashing an object must succeed");

    let trashed = store
        .objects_named("head-1.cfrt")
        .await
        .expect("looking a name up must succeed");
    assert!(
        trashed.is_empty(),
        "a trashed object was found: {trashed:?}"
    );

    let kept = store
        .objects_named("head-2.cfrt")
        .await
        .expect("looking a name up must succeed");
    let names: Vec<&str> = kept.iter().map(|object| object.name.as_str()).collect();
    assert_eq!(names, ["head-2.cfrt"]);
}
