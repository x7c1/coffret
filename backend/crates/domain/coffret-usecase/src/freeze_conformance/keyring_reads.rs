use std::collections::BTreeMap;

use coffret_model::{ControlObjectName, KeyringCommitment, ObjectRef};

use crate::commit::ShortKeyring;
use crate::entry_paths::entry_path;
use crate::freeze::NotFrozen;
use crate::freeze_conformance::counting_store::CountingStore;
use crate::freeze_conformance::fixtures::{
    freeze, freeze_against, keys, lose_key, map, touch, write, OLDER, TARGET,
};
use crate::freeze_conformance::freeze_under_test::FreezeUnderTest;
use crate::object_store::ObjectStore;

/// KL-11, KL-19: a freeze over a Library whose committed Keyring is complete
/// reads no Keyring replica.
///
/// A freeze checks the live segments the way a commit's check does: a
/// position listed under the digest this device recorded when it verified it
/// is valid without a read. And it learns which Containers are key-lost from
/// the entries the device keeps rather than from a segment. So once this
/// device has verified the set, a freeze costs no read of a segment however
/// many Containers the Library holds.
///
/// The run that commits writes a segment it does not verify through a listing
/// (spec: KL-11), so the run after it reads that segment's positions once:
/// that is the run that verifies them, and the one after it reads none.
pub async fn a_freeze_over_a_complete_keyring_reads_no_replica(fixture: &FreezeUnderTest) {
    let store = fixture.store();
    let keys = keys();
    map(fixture.source(), None, fixture.source_folder()).await;
    write(
        fixture.fs(),
        fixture.source_folder(),
        "albums/a.jpg",
        b"a page",
    );
    write(
        fixture.fs(),
        fixture.source_folder(),
        "albums/b.jpg",
        b"another page",
    );
    let first = freeze(fixture, &keys, TARGET, 1).await;
    assert!(first.commit.is_some(), "the folder is worth a commit");

    let verifying = CountingStore::around(store);
    let second = freeze_against(&verifying, fixture, &keys, TARGET, 2).await;
    assert!(second.commit.is_none(), "everything is packed already");
    assert!(
        replicas_read(store, &verifying).await > 0,
        "the run after the commit reads the positions of the segment it wrote, which this \
         device has not verified through a listing",
    );

    let counting = CountingStore::around(store);
    let third = freeze_against(&counting, fixture, &keys, TARGET, 3).await;
    assert!(third.commit.is_none());
    assert_eq!(third.short, None, "the set is complete");
    assert_eq!(
        replicas_read(store, &counting).await,
        0,
        "a set this device has verified is not read again (spec: KL-11)",
    );
}

/// KL-7, KL-19, PK-14: a freeze that reads no replica still treats a key-lost
/// Container as unreadable.
///
/// The marker comes from the entry this device keeps of the live segment that
/// maps the Container. The first freeze after the loss keeps none of the
/// segment that records it, so it reads that segment and keeps what it read;
/// the one after it reads nothing and surfaces the Pack all the same.
pub async fn a_freeze_that_reads_no_replica_still_surfaces_a_key_lost_pack(
    fixture: &FreezeUnderTest,
) {
    let store = fixture.store();
    let index = fixture.source();
    let keys = keys();
    map(index, None, fixture.source_folder()).await;
    let path = write(
        fixture.fs(),
        fixture.source_folder(),
        "albums/a.jpg",
        b"what the unreadable Pack holds",
    );
    touch(fixture.fs(), &path, OLDER);
    let first = freeze(fixture, &keys, TARGET, 1).await;
    let pack = first.packs[0].container_id;
    lose_key(store, index, pack).await;

    let expected = vec![NotFrozen::KeyLostInPack {
        path: entry_path("albums/a.jpg"),
        container_id: pack,
    }];
    let reading = freeze(fixture, &keys, TARGET, 2).await;
    assert_eq!(reading.surfaced, expected);

    let counting = CountingStore::around(store);
    let outcome = freeze_against(&counting, fixture, &keys, TARGET, 3).await;
    assert_eq!(
        replicas_read(store, &counting).await,
        0,
        "the marker comes from the entry this device keeps (spec: KL-19)",
    );
    assert_eq!(
        outcome.surfaced, expected,
        "a key-lost Pack is surfaced however its key was learned (spec: PK-14)",
    );
    assert!(outcome.commit.is_none());
}

/// KL-1, KL-11, KL-15: a freeze still reports a short set, from what the
/// listing shows, without reading a replica.
///
/// A position the listing does not hold is one the set has lost, and the
/// check needs no read to know it; the others are listed under the digests
/// this device verified them at. A freeze with nothing to commit has no
/// examination to repair or report it, so the finding travels on its outcome.
pub async fn a_freeze_reports_a_short_keyring_without_reading_it(fixture: &FreezeUnderTest) {
    let store = fixture.store();
    let keys = keys();
    map(fixture.source(), None, fixture.source_folder()).await;
    write(
        fixture.fs(),
        fixture.source_folder(),
        "albums/a.jpg",
        b"a page",
    );
    let first = freeze(fixture, &keys, TARGET, 1).await;
    let commitment = added_segment(
        first
            .commit
            .expect("the folder is worth a commit")
            .record
            .keyring()
            .added(),
    );
    // Verifies the set the commit wrote.
    freeze(fixture, &keys, TARGET, 2).await;

    let lost = replica_name(&commitment, 0);
    let handle = keyring_replicas(store)
        .await
        .remove(&lost)
        .unwrap_or_else(|| panic!("{lost} must be in Storage"));
    store
        .trash(&handle)
        .await
        .expect("removing a replica must succeed");

    let counting = CountingStore::around(store);
    let outcome = freeze_against(&counting, fixture, &keys, TARGET, 3).await;
    assert!(outcome.commit.is_none(), "there was nothing to commit");
    assert_eq!(
        outcome.short,
        Some(ShortKeyring::new(
            commitment.generation(),
            commitment.replica_count(),
            1,
            0,
        )),
        "the set is short by the position the listing no longer holds (spec: KL-15)",
    );
    assert_eq!(replicas_read(store, &counting).await, 0);
}

/// The one segment a record adds.
fn added_segment(added: &[KeyringCommitment]) -> KeyringCommitment {
    let [segment] = added else {
        panic!("the commit adds one segment");
    };
    segment.clone()
}

/// The name one position of a committed set is stored under (spec: FM-12).
fn replica_name(commitment: &KeyringCommitment, index: u16) -> String {
    let replica = coffret_model::ReplicaPosition::new(index, commitment.replica_count())
        .expect("a declared replica index is a valid position");
    ControlObjectName::keyring_replica(commitment.generation(), commitment.set_digest(), replica)
        .expect("a committed digest is a valid one")
        .to_string()
}

/// Every Keyring replica in Storage, by name.
async fn keyring_replicas(store: &dyn ObjectStore) -> BTreeMap<String, ObjectRef> {
    /// How many listing pages a case may take before it calls Storage broken.
    const MAX_PAGES: usize = 1000;

    let mut replicas = BTreeMap::new();
    let mut token = None;
    for _ in 0..MAX_PAGES {
        let page = store
            .list(token.as_ref())
            .await
            .expect("listing a store must succeed");
        for object in page.objects {
            if matches!(
                ControlObjectName::parse(&object.name),
                Ok(ControlObjectName::KeyringReplica { .. })
            ) {
                replicas.insert(object.name, object.object_ref);
            }
        }
        token = page.next;
        if token.is_none() {
            return replicas;
        }
    }
    panic!("listing did not end within {MAX_PAGES} pages");
}

/// How many of the Keyring replicas in Storage the counting store saw read.
async fn replicas_read(store: &dyn ObjectStore, counting: &CountingStore<'_>) -> usize {
    keyring_replicas(store)
        .await
        .values()
        .filter(|object| counting.read_object(object))
        .count()
}
