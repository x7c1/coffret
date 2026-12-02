//! What the check before a commit reads of the live segments' replicas
//! (spec: KL-11).

use std::collections::BTreeSet;

use coffret_format::{
    decode_control_object, decode_keyring, encode_control_object, encode_keyring,
    ControlEncodeRequest, Purpose,
};
use coffret_model::{
    ControlObjectKind, ControlObjectName, KeyringCommitment, MasterKeyEpoch, ObjectRef,
};

use crate::byte_stream::ByteStream;
use crate::commit::commit_batch;
use crate::commit_conformance::commit_under_test::CommitUnderTest;
use crate::commit_conformance::counting_store::CountingStore;
use crate::commit_conformance::fixtures::{container_id, control_keys, purpose_key, request_under};
use crate::commit_conformance::hashless_store::HashlessStore;
use crate::commit_conformance::library::{added, replica_name, Library};
use crate::error_chains::every_link;
use crate::object_store::ObjectStore;
use crate::suite_calls::patiently;

use super::{adding, commit_each, unmerged};

/// Whether `counting` read any copy of the replica at `index` of `segment`.
fn read_replica(
    counting: &CountingStore<'_>,
    library: &Library,
    segment: &KeyringCommitment,
    index: u16,
) -> bool {
    let copies: BTreeSet<ObjectRef> = library
        .copies(&replica_name(segment, index))
        .iter()
        .cloned()
        .collect();
    counting.read().iter().any(|object| copies.contains(object))
}

/// KL-11: the check before a commit reads no replica whose listed digest is
/// the one this device recorded when it read and verified it.
///
/// The first commit after a segment is written reads it, since this device has
/// not read it back through a listing yet; the commit after that reads none of
/// it. A store that reports no digest has every replica read on every commit.
pub async fn a_replica_listed_unchanged_is_not_read_again(fixture: &CommitUnderTest) {
    let store = fixture.store();
    let index = fixture.index();
    let keys = control_keys();
    let first = commit_each(store, index, &[1], &unmerged()).await;
    let segment = added(&first[0]).clone();
    let reports_digests = reports_digests(store).await;

    // The next commit reads the segment through the listing, and records it.
    Library::upload_container(store, container_id(2)).await;
    let counting = CountingStore::around(store);
    commit_batch(request_under(
        &counting,
        index,
        &keys,
        adding(2),
        unmerged(),
    ))
    .await
    .expect("the second commit must succeed");
    let library = Library::read(store).await;
    assert!(
        read_replica(&counting, &library, &segment, 0),
        "a replica seen for the first time is read",
    );

    // The one after it reads none of it, where the listing says it is unchanged.
    Library::upload_container(store, container_id(3)).await;
    let counting = CountingStore::around(store);
    commit_batch(request_under(
        &counting,
        index,
        &keys,
        adding(3),
        unmerged(),
    ))
    .await
    .expect("the third commit must succeed");
    for position in 0..segment.replica_count() {
        assert_eq!(
            read_replica(&counting, &library, &segment, position),
            !reports_digests,
            "position {position} is read again only where the store reports no digest",
        );
    }
}

/// KL-11: a replica whose listed digest changed since this device verified it
/// is read again.
///
/// The replica is sealed again with the same key table, so it is still valid
/// and its name still holds — and its bytes, and so the digest a provider
/// reports for them, are new.
pub async fn a_replica_whose_digest_changed_is_read_again(fixture: &CommitUnderTest) {
    let store = fixture.store();
    let index = fixture.index();
    let keys = control_keys();
    let first = commit_each(store, index, &[1, 2], &unmerged()).await;
    let segment = added(&first[0]).clone();

    reseal_replica(store, &segment, 1).await;
    let library = Library::read(store).await;
    Library::upload_container(store, container_id(3)).await;
    let counting = CountingStore::around(store);
    let outcome = commit_batch(request_under(
        &counting,
        index,
        &keys,
        adding(3),
        unmerged(),
    ))
    .await
    .expect("a commit over a resealed replica must succeed");
    assert!(outcome.repairs.is_empty(), "a resealed replica is valid");
    assert!(
        read_replica(&counting, &library, &segment, 1),
        "the replica whose bytes changed is read",
    );
}

/// KL-11: on a store that reports no digest every replica of every live
/// segment is read before every commit.
pub async fn every_replica_is_read_where_the_store_reports_no_digest(fixture: &CommitUnderTest) {
    let hashless = HashlessStore::around(fixture.store());
    let index = fixture.index();
    let keys = control_keys();
    let first = commit_each(&hashless, index, &[1, 2], &unmerged()).await;
    let segment = added(&first[0]).clone();

    Library::upload_container(&hashless, container_id(3)).await;
    let counting = CountingStore::around(&hashless);
    commit_batch(request_under(
        &counting,
        index,
        &keys,
        adding(3),
        unmerged(),
    ))
    .await
    .expect("a commit over a store that reports no digest must succeed");
    let library = Library::read(fixture.store()).await;
    for position in 0..segment.replica_count() {
        assert!(
            read_replica(&counting, &library, &segment, position),
            "position {position} is read: nothing says it is unchanged",
        );
    }
}

/// Whether the store's listing reports a digest for the Keyring replicas it
/// holds, as every provider this build reads does but a store wrapped to say
/// nothing.
async fn reports_digests(store: &dyn ObjectStore) -> bool {
    let page = patiently("list", || {
        store.list_by_prefix(ControlObjectName::KEYRING_REPLICA_NAME_PREFIX, None)
    })
    .await
    .expect("listing the replicas must succeed");
    page.objects.iter().any(|object| object.hash.is_some())
}

/// Seals the replica at `index` of `segment` again, with the same key table
/// and a fresh nonce, in place of every copy under its name (spec: FM-11,
/// KL-14).
async fn reseal_replica(store: &dyn ObjectStore, segment: &KeyringCommitment, index: u16) {
    let library = Library::read(store).await;
    let name = replica_name(segment, index);
    let spelling = name.to_string();
    let decoded = decode_control_object(
        &library.bytes(store, &spelling).await,
        &spelling,
        &purpose_key(Purpose::ControlKeyring),
    )
    .unwrap_or_else(|error| panic!("{spelling:?} must open: {}", every_link(&error)));
    let table = decode_keyring(&decoded.payload).expect("a valid replica decodes");
    for object in library.copies(&name) {
        patiently("trash", || store.trash(object))
            .await
            .expect("removing the replica must succeed");
    }
    let payload = encode_keyring(&table, MasterKeyEpoch::FIRST).expect("a key table encodes");
    let object = encode_control_object(&ControlEncodeRequest::new(
        &name,
        ControlObjectKind::Keyring,
        &purpose_key(Purpose::ControlKeyring),
        &payload,
    ))
    .expect("sealing a replica must succeed");
    patiently("put", || {
        store.put(&spelling, ByteStream::from(object.bytes().to_vec()))
    })
    .await
    .expect("storing the resealed replica must succeed");
}
