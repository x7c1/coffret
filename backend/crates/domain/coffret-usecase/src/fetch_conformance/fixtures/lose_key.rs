use coffret_format::{
    decode_control_object, decode_keyring, encode_control_object, encode_keyring,
    encode_segmented_journal_record, keyring_set_digest, ControlEncodeRequest, Purpose,
};
use coffret_model::{
    ContainerId, ContainerKeyStatus, ControlObjectKind, ControlObjectName, JournalRecord, KeyTable,
    KeyringCommitment, KeyringElement, KeyringSegmentChange, MasterKeyEpoch,
};

use crate::byte_stream::ByteStream;
use crate::commit_slot::CommitSlot;
use crate::control_head::ControlHead;
use crate::error_chains::every_link;
use crate::fetch_conformance::fixtures::keys::purpose_key;
use crate::fetch_conformance::fixtures::objects::{handles, overwrite, replica_name};
use crate::index::Index;
use crate::object_store::ObjectStore;

/// Commits a Keyring segment that records one Container's key as lost in
/// place of the live segment that held it, and the head that adds the one and
/// removes the other (spec: FM-15, KL-3, KL-7, RV-7).
///
/// Written by hand because no flow produces it: losing a key is not something a
/// commit does, and `replicate` refuses to invent a marker for a Container the
/// held key table has an envelope for — rightly, since that would record a loss
/// the Library never suffered. What a device *would* meet is the state after
/// another device rebuilt the Keyring from the material it had (spec: RV-8), and
/// this is that state: the segment's surviving envelopes carried forward into a
/// replacement, a marker where the key is gone, and a Journal record adding the
/// replacement and removing the segment it replaces.
///
/// The record adds and removes no Container. Nothing in the Library changes but
/// which Keyring segments are live, which is exactly what a rebuild changes.
///
/// `index` is the catalog of a device caught up to the Library's head, which
/// the record succeeds; it is read, never written. The control objects are
/// sealed under the Master Key every suite's Library is enrolled under,
/// `[0x5a; 32]` at the first epoch, so a Library made under another one is not
/// one this can write into.
pub async fn lose_key(store: &dyn ObjectStore, index: &dyn Index, container_id: ContainerId) {
    let checkpoint = index
        .checkpoint()
        .await
        .expect("reading a checkpoint must succeed")
        .expect("the source device has committed");
    let live = checkpoint.keyring();
    let mut holding = None;
    for segment in live.segments() {
        let table = read_keyring(store, segment).await;
        if table
            .elements()
            .iter()
            .any(|element| element.container_id == container_id)
        {
            holding = Some((segment.clone(), table));
        }
    }
    let (committed, held) =
        holding.unwrap_or_else(|| panic!("a live segment must map {container_id}"));
    let key_table = KeyTable::new(
        held.elements()
            .iter()
            .map(|element| {
                if element.container_id == container_id {
                    KeyringElement::key_lost(container_id)
                } else {
                    *element
                }
            })
            .collect(),
    )
    .expect("a key table keeps its order when one of its elements changes");
    assert!(
        key_table
            .elements()
            .iter()
            .any(|element| element.container_id == container_id
                && element.key == ContainerKeyStatus::KeyLost),
        "the committed Keyring must have held an envelope for {container_id} to lose",
    );

    let generation = live
        .newest()
        .expect("a committed Library has a live segment")
        .next()
        .expect("a generation has a successor");
    let digest = keyring_set_digest(&key_table).expect("a key table always digests");
    let payload =
        encode_keyring(&key_table, MasterKeyEpoch::FIRST).expect("a key table always encodes");

    let replicas = committed.replica_count();
    let commitment = KeyringCommitment::new(generation, replicas, &digest)
        .expect("a fresh digest is a valid one");
    for index_of in 0..replicas {
        let name = replica_name(&commitment, index_of);
        overwrite(
            store,
            &name,
            control_bytes(&name, ControlObjectKind::Keyring, &payload),
        )
        .await;
    }

    let head = checkpoint
        .head_generation()
        .next()
        .expect("a generation has a successor");
    // The slots the record hands out, reserved the way a writer reserves its
    // own: nothing to persist where the store keys objects by name, so a slot
    // is re-derived when it is consumed, and the minted identifier where the
    // store mints one (spec: CP-2, CP-15, CK-10).
    let control = ControlHead::at(head);
    let next_commit_slot = control
        .reserve_commit_slot(store)
        .await
        .expect("reserving the successor's slot must succeed");
    let snapshot_slot = control
        .reserve_snapshot_slot(store)
        .await
        .expect("reserving the checkpoint's slot must succeed");
    let record = JournalRecord::new(
        head,
        Some(checkpoint.head_generation()),
        MasterKeyEpoch::FIRST,
        KeyringSegmentChange::new(vec![commitment], vec![committed.generation()])
            .expect("one segment added and one removed are in order"),
        next_commit_slot.as_provider_id().map(str::to_owned),
        snapshot_slot.as_provider_id().map(str::to_owned),
        Vec::new(),
        Vec::new(),
    )
    .expect("a fixture holds a record succeeding the head it read");
    let name = ControlObjectName::head(head).to_string();
    let payload = encode_segmented_journal_record(&record).expect("a record always encodes");
    let bytes = control_bytes(&name, ControlObjectKind::Journal, &payload);
    // Into the slot the head it succeeds carries where that is a minted
    // identifier, as a commit would; by name otherwise (spec: CP-2).
    match checkpoint.next_commit_slot() {
        Some(id) => {
            store
                .put_if_absent(&CommitSlot::provider_id(&name, id), ByteStream::from(bytes))
                .await
                .unwrap_or_else(|error| {
                    panic!("creating {name:?} must succeed: {}", every_link(&error))
                });
        }
        None => overwrite(store, &name, bytes).await,
    }
}

/// The key table one live segment holds, read from its first replica
/// (spec: KL-1, KL-6).
async fn read_keyring(store: &dyn ObjectStore, commitment: &KeyringCommitment) -> KeyTable {
    let name = replica_name(commitment, 0);
    let object = handles(store)
        .await
        .remove(&name)
        .unwrap_or_else(|| panic!("{name:?} must be in Storage"));
    let bytes = store
        .get(&object, None)
        .await
        .unwrap_or_else(|error| {
            panic!("reading {name:?} back must succeed: {}", every_link(&error))
        })
        .into_bytes()
        .await
        .expect("the stream is as long as it claims");

    let decoded = decode_control_object(&bytes, &name, &purpose_key(Purpose::ControlKeyring))
        .unwrap_or_else(|error| panic!("{name:?} must open as a Keyring: {}", every_link(&error)));
    assert_eq!(decoded.kind, ControlObjectKind::Keyring);
    decode_keyring(&decoded.payload)
        .unwrap_or_else(|error| panic!("{name:?} must decode as FM-17: {}", every_link(&error)))
}

/// Frames one control payload the way its name and kind require (spec: FM-11).
fn control_bytes(
    name: &str,
    kind: ControlObjectKind,
    payload: &coffret_format::ControlPayload,
) -> Vec<u8> {
    let name = ControlObjectName::parse(name).expect("the suite spells valid names");
    encode_control_object(&ControlEncodeRequest::new(
        &name,
        kind,
        &purpose_key(match kind {
            ControlObjectKind::Keyring => Purpose::ControlKeyring,
            ControlObjectKind::Journal => Purpose::ControlJournal,
            ControlObjectKind::IndexSnapshot => Purpose::ControlIndexSnapshot,
            ControlObjectKind::ActivationSnapshot => Purpose::ControlActivationSnapshot,
            ControlObjectKind::IndexSnapshotPiece => Purpose::ControlIndexSnapshotPiece,
        }),
        payload,
    ))
    .expect("framing a control object must succeed")
    .bytes()
    .to_vec()
}
