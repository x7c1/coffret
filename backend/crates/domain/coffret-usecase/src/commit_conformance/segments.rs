//! What a commit writes to the Keyring, and what it reads of it before it
//! writes (spec: FM-15, FM-17, KL-11, KL-20).

use std::collections::BTreeSet;

use coffret_format::{
    decode_control_object, decode_keyring, encode_control_object, encode_journal_record,
    encode_keyring, keyring_set_digest, ControlEncodeRequest, Purpose,
};
use coffret_model::{
    ContainerKind, ControlObjectKind, ControlObjectName, Generation, JournalRecord, KeyTable,
    KeyringCommitment, KeyringElement, KeyringSelection, LibraryName, MasterKeyEpoch, ObjectRef,
};

use crate::byte_stream::ByteStream;
use crate::commit::{
    catch_up, commit_batch, read_committed, CommitPolicy, PreparedBatch, SegmentPolicy,
};
use crate::commit_conformance::commit_under_test::CommitUnderTest;
use crate::commit_conformance::counting_store::CountingStore;
use crate::commit_conformance::fixtures::{
    container_id, control_keys, policy, prepared, purpose_key, request, request_under,
};
use crate::commit_conformance::hashless_store::HashlessStore;
use crate::commit_conformance::library::{
    added, change, mangle_replica, mapped, replica_name, Library,
};
use crate::control_head::ControlHead;
use crate::error_chains::every_link;
use crate::generations::generation;
use crate::index::Index;
use crate::object_store::ObjectStore;

/// The batch that adds the Container `seed` names, with one file at a path of
/// its own.
fn adding(seed: u8) -> PreparedBatch {
    let path = format!("albums/{seed}.jpg");
    PreparedBatch::adding(vec![prepared(seed, ContainerKind::OneFile, &[&path])])
}

/// The suite's policy with small segments never merged, so that a case sees
/// one segment per commit.
fn unmerged() -> CommitPolicy {
    policy().with_segment_policy(SegmentPolicy {
        small_segment_limit: usize::MAX,
        ..SegmentPolicy::default()
    })
}

/// Commits one Container a batch, `seeds` in order, each uploaded first.
async fn commit_each(
    store: &dyn ObjectStore,
    index: &dyn Index,
    seeds: &[u8],
    policy: &CommitPolicy,
) -> Vec<JournalRecord> {
    let keys = control_keys();
    let mut records = Vec::new();
    for seed in seeds {
        Library::upload_container(store, container_id(*seed)).await;
        records.push(
            commit_batch(request_under(
                store,
                index,
                &keys,
                adding(*seed),
                policy.clone(),
            ))
            .await
            .unwrap_or_else(|failure| panic!("committing {seed} must succeed: {}", failure.error))
            .record,
        );
    }
    records
}

/// The Keyring replica names a store was written, by generation.
fn replicas_written(counting: &CountingStore<'_>) -> Vec<(Generation, String)> {
    counting
        .written()
        .into_iter()
        .filter_map(|name| match ControlObjectName::parse(&name) {
            Ok(ControlObjectName::KeyringReplica { generation, .. }) => Some((generation, name)),
            _ => None,
        })
        .collect()
}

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

/// Writes one Keyring generation holding `table` in `replicas` replicas,
/// unconditionally, the way a build before segments wrote one (spec: FM-17).
async fn write_whole_generation(
    store: &dyn ObjectStore,
    generation: Generation,
    table: &KeyTable,
    replicas: u16,
) -> KeyringCommitment {
    let digest = keyring_set_digest(table).expect("a key table always digests");
    let payload = encode_keyring(table, MasterKeyEpoch::FIRST).expect("a key table encodes");
    let commitment = KeyringCommitment::new(generation, replicas, &digest)
        .expect("a fresh digest names a commitment");
    for index in 0..replicas {
        let name = replica_name(&commitment, index);
        let object = encode_control_object(&ControlEncodeRequest::new(
            &name,
            ControlObjectKind::Keyring,
            &purpose_key(Purpose::ControlKeyring),
            &payload,
        ))
        .expect("sealing a replica must succeed");
        store
            .put(&name.to_string(), ByteStream::from(object.bytes().to_vec()))
            .await
            .expect("storing a replica must succeed");
    }
    commitment
}

/// Commits, on top of the head `index` stands at, a record of the
/// whole-Keyring form adding the Containers `seeds` name and selecting one
/// whole Keyring generation holding every current Container — the Library a
/// build before segments leaves (spec: FM-15, FM-17).
async fn commit_whole_form(store: &dyn ObjectStore, index: &dyn Index, seeds: &[u8]) {
    let keys = control_keys();
    catch_up(store, index, &keys, &policy().retry)
        .await
        .expect("catching up with the Library must succeed");
    let standing = index
        .checkpoint()
        .await
        .expect("reading the checkpoint must succeed")
        .expect("the Library has its first head");
    let additions: Vec<_> = seeds
        .iter()
        .map(|seed| {
            prepared(
                *seed,
                ContainerKind::OneFile,
                &[&format!("albums/{seed}.jpg")],
            )
        })
        .collect();
    for seed in seeds {
        Library::upload_container(store, container_id(*seed)).await;
    }
    let table = KeyTable::canonical(
        additions
            .iter()
            .map(|prepared| {
                KeyringElement::envelope(prepared.addition.container().id, prepared.envelope)
            })
            .collect(),
    )
    .expect("the fixture names each Container once");
    let whole = write_whole_generation(
        store,
        standing
            .keyring()
            .newest()
            .expect("the first head adds a segment")
            .next()
            .expect("a generation has a successor"),
        &table,
        policy().replica_count,
    )
    .await;

    let head = standing
        .head_generation()
        .next()
        .expect("a head has a successor");
    let commit_slot = ControlHead::at(standing.head_generation())
        .commit_slot(standing.next_commit_slot())
        .expect("the head has a successor");
    let control = ControlHead::at(head);
    let next_commit_slot = control
        .reserve_commit_slot(store)
        .await
        .expect("reserving the successor's slot must succeed");
    let snapshot_slot = control
        .reserve_snapshot_slot(store)
        .await
        .expect("reserving the checkpoint's slot must succeed");
    let record: JournalRecord<KeyringCommitment> = JournalRecord::canonical(
        head,
        Some(standing.head_generation()),
        MasterKeyEpoch::FIRST,
        whole,
        next_commit_slot.as_provider_id().map(str::to_owned),
        snapshot_slot.as_provider_id().map(str::to_owned),
        additions
            .into_iter()
            .map(|prepared| prepared.addition)
            .collect(),
        Vec::new(),
    )
    .expect("the fixture's record is one a commit could have written");
    let name = ControlObjectName::head(head);
    let object = encode_control_object(&ControlEncodeRequest::new(
        &name,
        ControlObjectKind::Journal,
        &purpose_key(Purpose::ControlJournal),
        &encode_journal_record(&record).expect("a whole-form record encodes"),
    ))
    .expect("sealing a Journal record must succeed");
    store
        .put_if_absent(&commit_slot, ByteStream::from(object.bytes().to_vec()))
        .await
        .expect("the whole-form record takes the head's slot");
}

/// FM-15, FM-17, KL-20, CK-9: a Library whose Keyring is one whole generation
/// opens, commits in the segment form without rewriting that generation, and
/// another device catches up and reads every Container's key.
///
/// The whole generation is read as the one live segment it is: the commit adds
/// a segment of its own Container beside it and writes nothing of it, and a
/// device with nothing reads the Library's key table from the two.
pub async fn a_library_of_one_whole_generation_commits_segments_beside_it(
    fixture: &CommitUnderTest,
) {
    let store = fixture.store();
    let index = fixture.index();
    let keys = control_keys();
    commit_whole_form(store, index, &[1, 2]).await;
    let whole = {
        let library = Library::read(store).await;
        match library.record(store, generation(1)).await.keyring() {
            KeyringSelection::Whole(whole) => whole.clone(),
            other => panic!("the fixture wrote the whole-Keyring form, got {other:?}"),
        }
    };

    Library::upload_container(store, container_id(3)).await;
    let counting = CountingStore::around(store);
    let outcome = commit_batch(request(&counting, index, &keys, adding(3)))
        .await
        .expect("a commit over a whole-Keyring Library must succeed");

    let (segments, removed) = change(&outcome.record);
    assert!(removed.is_empty(), "the whole generation stays live");
    let [segment] = segments else {
        panic!("one segment is added, got {segments:?}");
    };
    assert!(
        replicas_written(&counting)
            .iter()
            .all(|(generation, _)| *generation == segment.generation()),
        "the whole generation is not rewritten: {:?}",
        counting.written(),
    );
    let library = Library::read(store).await;
    assert_eq!(
        mapped(&library.keyring(store, segment).await),
        vec![container_id(3)]
    );

    let other = fixture.other();
    let caught = catch_up(store, other, &keys, &policy().retry)
        .await
        .expect("another device catches up");
    let standing = other
        .checkpoint()
        .await
        .expect("reading the checkpoint must succeed")
        .expect("the other device stands at the head");
    assert_eq!(
        standing.keyring().segments(),
        &[whole, segment.clone()],
        "the other device stands on the whole generation and the segment",
    );
    let read = read_committed(
        store,
        other,
        &keys,
        &policy().retry,
        &caught.listing,
        standing.keyring(),
    )
    .await
    .unwrap_or_else(|error| panic!("the live segments must read: {}", every_link(&error)));
    assert_eq!(
        mapped(read.key_table.elements()),
        vec![container_id(1), container_id(2), container_id(3)],
        "every Container's key is read from the live segments (spec: KL-7, KL-20)",
    );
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
    let page = store
        .list_by_prefix(ControlObjectName::KEYRING_REPLICA_NAME_PREFIX, None)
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
        store
            .trash(object)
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
    store
        .put(&spelling, ByteStream::from(object.bytes().to_vec()))
        .await
        .expect("storing the resealed replica must succeed");
}

/// FM-15, FM-17: once more small segments are live than the policy allows,
/// the commit merges them, and the one record that adds its own segment
/// carries the merge: the merged segment holds their current elements and the
/// batch's, and the record removes every one it merged.
pub async fn small_segments_are_merged_in_the_record_that_adds_a_segment(
    fixture: &CommitUnderTest,
) {
    let store = fixture.store();
    let index = fixture.index();
    let merging = policy().with_segment_policy(SegmentPolicy {
        small_segment_limit: 2,
        ..SegmentPolicy::default()
    });
    let records = commit_each(store, index, &[1, 2], &merging).await;

    // The first commit left two small segments live, the first head's and its
    // own; the second would have left three.
    let first = added(&records[0]).clone();
    let (segments, removed) = change(&records[1]);
    assert_eq!(
        removed,
        &[Generation::FIRST, first.generation()],
        "the record removes the segments it merged",
    );
    let [merged] = segments else {
        panic!("one merged segment is added, got {segments:?}");
    };
    let library = Library::read(store).await;
    assert_eq!(
        mapped(&library.keyring(store, merged).await),
        vec![container_id(1), container_id(2)],
        "the merged segment holds what the merged ones held and the batch's",
    );
    assert_eq!(
        mapped(&library.key_table(store, records[1].generation()).await),
        vec![container_id(1), container_id(2)],
    );
}

/// FM-15, KL-20: a segment more than half of whose elements are no longer
/// current is rebuilt out of its current elements, carried by the record that
/// adds the batch's segment.
pub async fn a_mostly_stale_segment_is_rebuilt_in_the_record_that_adds_a_segment(
    fixture: &CommitUnderTest,
) {
    let store = fixture.store();
    let index = fixture.index();
    let keys = control_keys();
    for seed in 1..=4 {
        Library::upload_container(store, container_id(seed)).await;
    }
    let first = commit_batch(request_under(
        store,
        index,
        &keys,
        PreparedBatch::adding(
            (1..=4)
                .map(|seed| {
                    prepared(
                        seed,
                        ContainerKind::OneFile,
                        &[&format!("albums/{seed}.jpg")],
                    )
                })
                .collect(),
        ),
        unmerged(),
    ))
    .await
    .expect("the first commit must succeed");
    let four = added(&first.record).clone();

    Library::upload_container(store, container_id(5)).await;
    let outcome = commit_batch(request_under(
        store,
        index,
        &keys,
        adding(5).removing(vec![container_id(1), container_id(2), container_id(3)]),
        unmerged(),
    ))
    .await
    .expect("a commit removing most of a segment must succeed");

    let (segments, removed) = change(&outcome.record);
    assert_eq!(
        removed,
        &[four.generation()],
        "the stale segment is removed"
    );
    let [rebuilt] = segments else {
        panic!("one segment carries the rebuild and the batch, got {segments:?}");
    };
    let library = Library::read(store).await;
    assert_eq!(
        mapped(&library.keyring(store, rebuilt).await),
        vec![container_id(4), container_id(5)],
        "the rebuilt segment holds the stale one's current element and the batch's",
    );
    assert_eq!(
        mapped(&library.key_table(store, outcome.record.generation()).await),
        vec![container_id(4), container_id(5)],
    );
}

/// FM-15, CP-8: a commit that adds no Container writes no Keyring object even
/// where it leaves a segment mostly stale: the record adds and removes no
/// segment, and the stale one stays live until a commit that adds Containers
/// rebuilds it.
pub async fn a_commit_adding_no_container_leaves_a_stale_segment_live(fixture: &CommitUnderTest) {
    let store = fixture.store();
    let index = fixture.index();
    let keys = control_keys();
    for seed in 1..=4 {
        Library::upload_container(store, container_id(seed)).await;
    }
    let first = commit_batch(request_under(
        store,
        index,
        &keys,
        PreparedBatch::adding(
            (1..=4)
                .map(|seed| {
                    prepared(
                        seed,
                        ContainerKind::OneFile,
                        &[&format!("albums/{seed}.jpg")],
                    )
                })
                .collect(),
        ),
        unmerged(),
    ))
    .await
    .expect("the first commit must succeed");
    let four = added(&first.record).clone();

    let counting = CountingStore::around(store);
    let outcome = commit_batch(request_under(
        &counting,
        index,
        &keys,
        PreparedBatch::default().removing(vec![container_id(1), container_id(2), container_id(3)]),
        unmerged(),
    ))
    .await
    .expect("a commit removing most of a segment must succeed");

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
    let library = Library::read(store).await;
    let live = library.live(store, outcome.record.generation()).await.0;
    assert!(
        live.segments().contains(&four),
        "the stale segment stays live: {live:?}",
    );
}

/// CK-9, RV-1, FM-16, KL-20: a manifest listing several live segments is
/// adopted, and the device that adopts it stands on every one of them.
pub async fn a_manifest_of_several_live_segments_is_adopted(fixture: &CommitUnderTest) {
    let store = fixture.store();
    let index = fixture.index();
    let keys = control_keys();
    commit_each(store, index, &[1], &unmerged()).await;
    let checkpointing = unmerged().with_checkpoint_threshold(0);
    let records = commit_each(store, index, &[2], &checkpointing).await;
    let head = records[0].generation();
    let library = Library::read(store).await;
    let (stored, manifest) = library.checkpoint(store, head).await;
    assert!(manifest.is_some(), "the checkpoint is a manifest");
    let live = library.live(store, head).await.0;
    assert_eq!(
        live.segments().len(),
        3,
        "the first head's, and one per commit"
    );
    assert_eq!(stored.checkpoint().keyring(), &live);

    let other = fixture.other();
    let caught = catch_up(store, other, &keys, &policy().retry)
        .await
        .expect("a device with nothing adopts the manifest");
    let standing = other
        .snapshot()
        .await
        .expect("the adopting device stands at a committed state");
    assert_eq!(
        standing.adopted_from(),
        Some(&ControlObjectName::index_snapshot(head)),
        "the manifest is what it started from",
    );
    assert_eq!(standing.checkpoint().keyring(), &live);
    let read = read_committed(store, other, &keys, &policy().retry, &caught.listing, &live)
        .await
        .unwrap_or_else(|error| panic!("the live segments must read: {}", every_link(&error)));
    assert_eq!(
        mapped(read.key_table.elements()),
        vec![container_id(1), container_id(2)],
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
