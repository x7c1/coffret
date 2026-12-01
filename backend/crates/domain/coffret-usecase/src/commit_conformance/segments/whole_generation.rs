//! A Library whose Keyring is one whole generation, as a build before
//! segments leaves it, committed in the segment form (spec: FM-15, FM-17).

use coffret_format::{
    encode_control_object, encode_journal_record, encode_keyring, keyring_set_digest,
    ControlEncodeRequest, Purpose,
};
use coffret_model::{
    ContainerKind, ControlObjectKind, ControlObjectName, Generation, JournalRecord, KeyTable,
    KeyringCommitment, KeyringElement, KeyringSelection, MasterKeyEpoch,
};

use crate::byte_stream::ByteStream;
use crate::commit::{catch_up, commit_batch, read_committed};
use crate::commit_conformance::commit_under_test::CommitUnderTest;
use crate::commit_conformance::counting_store::CountingStore;
use crate::commit_conformance::fixtures::{
    container_id, control_keys, policy, prepared, purpose_key, request,
};
use crate::commit_conformance::library::{change, mapped, replica_name, Library};
use crate::control_head::ControlHead;
use crate::error_chains::every_link;
use crate::generations::generation;
use crate::index::Index;
use crate::object_store::ObjectStore;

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
