//! A Library whose live Keyring includes a generation written before segments
//! existed — one generation holding every Container of the Library at the
//! time — committed, caught up, restored and pruned beside it
//! (spec: FM-15, FM-17).

use coffret_format::{
    encode_control_object, encode_journal_record, encode_keyring, keyring_set_digest,
    ControlEncodeRequest, Purpose,
};
use coffret_model::{
    ContainerKind, ControlObjectKind, ControlObjectName, Generation, JournalRecord, KeyTable,
    KeyringCommitment, KeyringElement, KeyringSegmentChange, MasterKeyEpoch,
};

use crate::byte_stream::ByteStream;
use crate::commit::{catch_up, commit_batch, read_committed};
use crate::commit_conformance::commit_under_test::CommitUnderTest;
use crate::commit_conformance::counting_store::CountingStore;
use crate::commit_conformance::fixtures::{
    container_id, control_keys, master_key, policy, prepared, purpose_key, request,
};
use crate::commit_conformance::library::{change, mapped, replica_name, Library};
use crate::control_head::ControlHead;
use crate::error_chains::every_link;
use crate::generations::generation;
use crate::in_memory_index::InMemoryIndex;
use crate::index::Index;
use crate::library_keys::LibraryKeys;
use crate::object_store::ObjectStore;
use crate::prune::{prune_journal, PruneRequest};
use crate::suite_calls::patiently;

use super::{adding, replicas_written};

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
        let spelling = name.to_string();
        patiently("put", || {
            store.put(&spelling, ByteStream::from(object.bytes().to_vec()))
        })
        .await
        .expect("storing a replica must succeed");
    }
    commitment
}

/// Commits, on top of the head `index` stands at, a record adding the
/// Containers `seeds` name and making one whole Keyring generation, holding
/// every current Container, the only live segment — the Keyring a Library
/// written before segments stands on (spec: FM-15, FM-17).
///
/// The record removes every segment live before it and adds that generation,
/// so the live Keyring is the one generation, as it is in a Library a build
/// before segments wrote and a later build moved to the current forms.
async fn commit_whole_generation(store: &dyn ObjectStore, index: &dyn Index, seeds: &[u8]) {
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
    let change = KeyringSegmentChange::new(
        vec![whole],
        standing
            .keyring()
            .segments()
            .iter()
            .map(KeyringCommitment::generation)
            .collect(),
    )
    .expect("the live segments are in generation order");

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
    let record = JournalRecord::canonical(
        head,
        Some(standing.head_generation()),
        MasterKeyEpoch::FIRST,
        change,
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
        &encode_journal_record(&record).expect("a record encodes"),
    ))
    .expect("sealing a Journal record must succeed");
    patiently("put_if_absent", || {
        store.put_if_absent(&commit_slot, ByteStream::from(object.bytes().to_vec()))
    })
    .await
    .expect("the record takes the head's slot");
}

/// FM-15, FM-17, KL-20, CK-9, CK-5: a Library whose live Keyring is one whole
/// generation written before segments commits without rewriting that
/// generation, another device catches up and reads every Container's key, a
/// prune rests on a checkpoint naming it among the live segments and keeps it,
/// and a device with nothing restores from that checkpoint and reads every key.
///
/// The whole generation is read as the one live segment it is: the commit adds
/// a segment of its own Container beside it and writes nothing of it.
pub async fn a_library_of_one_whole_generation_commits_segments_beside_it(
    fixture: &CommitUnderTest,
) {
    let store = fixture.store();
    let index = fixture.index();
    let keys = control_keys();
    commit_whole_generation(store, index, &[1, 2]).await;
    let whole = {
        let library = Library::read(store).await;
        let record = library.record(store, generation(1)).await;
        let (added, _) = change(&record);
        let [whole] = added else {
            panic!("the fixture added one generation, got {added:?}");
        };
        whole.clone()
    };

    Library::upload_container(store, container_id(3)).await;
    let counting = CountingStore::around(store);
    let outcome = commit_batch(request(&counting, index, &keys, adding(3)))
        .await
        .expect("a commit beside a whole generation must succeed");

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
        &[whole.clone(), segment.clone()],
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

    // The prune checkpoints the head, its manifest naming both live segments,
    // and keeps every replica of the whole generation (spec: CK-5, CK-6).
    let library_keys = LibraryKeys::derive(&master_key(), MasterKeyEpoch::FIRST);
    let pruned =
        prune_journal(PruneRequest::new(store, other, &library_keys).with_policy(policy()))
            .await
            .unwrap_or_else(|error| panic!("the prune must succeed: {error}"));
    assert!(
        pruned
            .removed_replicas
            .iter()
            .all(|name| name.generation() != whole.generation()),
        "the whole generation is live, and no replica of it goes: {:?}",
        pruned.removed_replicas,
    );
    let (stored, _) = Library::read(store)
        .await
        .checkpoint(store, pruned.head)
        .await;
    assert_eq!(
        stored.checkpoint().keyring().segments(),
        &[whole, segment.clone()],
        "the checkpoint names the whole generation among the live segments",
    );

    let restoring = &InMemoryIndex::new();
    let caught = catch_up(store, restoring, &keys, &policy().retry)
        .await
        .expect("a device with nothing restores from the checkpoint");
    let restored = restoring
        .snapshot()
        .await
        .expect("the restoring device stands at the head");
    assert_eq!(
        restored.adopted_from(),
        Some(&ControlObjectName::index_snapshot(pruned.head)),
        "the device with nothing started from the checkpoint",
    );
    let read = read_committed(
        store,
        restoring,
        &keys,
        &policy().retry,
        &caught.listing,
        restored.checkpoint().keyring(),
    )
    .await
    .unwrap_or_else(|error| panic!("the live segments must read: {}", every_link(&error)));
    assert_eq!(
        mapped(read.key_table.elements()),
        vec![container_id(1), container_id(2), container_id(3)],
        "every Container's key is read after the restore (spec: KL-7, KL-20)",
    );
}
