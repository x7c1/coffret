//! What a Master Key tried on a Library's Keyring is told, and that a Keyring
//! which is damaged or out of reach is never told as one under another key.

use std::ops::Range;

use async_trait::async_trait;
use coffret_model::{ControlObjectKind, ControlObjectName, MasterKey, MasterKeyEpoch, ObjectRef};

use super::*;
use crate::byte_stream::ByteStream;
use crate::commit::control_fixtures::{control_keys, once, store_control, PAGE_SIZE};
use crate::commit::{write_first_head, CommitPolicy};
use crate::commit_slot::CommitSlot;
use crate::error::{Error, Result};
use crate::generations::generation;
use crate::in_memory_store::InMemoryStore;
use crate::object_page::ObjectPage;
use crate::page_token::PageToken;
use crate::uploaded_object::UploadedObject;

/// The control keys of a Master Key that is not the fixtures' own.
fn other_keys() -> ControlKeys {
    let master_key = MasterKey::from_bytes([0xa5; MasterKey::BYTE_LEN]);
    ControlKeys::derive(&master_key, MasterKeyEpoch::FIRST)
}

/// A Library as it is just after it was created: its first Keyring generation
/// and its first head, under [`control_keys`].
async fn created() -> InMemoryStore {
    let store = InMemoryStore::new(PAGE_SIZE);
    write_first_head(&store, &control_keys(), &CommitPolicy::default(), None)
        .await
        .expect("a store in memory takes the first head")
        .expect("an empty store holds no head yet");
    store
}

async fn names(store: &InMemoryStore, prefix: &str) -> Vec<String> {
    let mut names = Vec::new();
    walk_prefix(store, &once(), prefix, |name, _, _| {
        names.push(name);
        Ok(())
    })
    .await
    .expect("a store in memory lists");
    names
}

/// Changes one byte of the object called `name`, `at` that far from its end.
async fn damage(store: &InMemoryStore, name: &str, at: usize) {
    let mut bytes = store
        .get(&ObjectRef::new(name), None)
        .await
        .expect("the object is there")
        .into_bytes()
        .await
        .expect("a body in memory drains");
    let index = bytes.len() - at;
    bytes[index] ^= 0xff;
    store
        .put(name, ByteStream::from(bytes))
        .await
        .expect("a store in memory takes a write");
}

async fn damage_the_keyring(store: &InMemoryStore) {
    for name in names(store, ControlObjectName::KEYRING_REPLICA_NAME_PREFIX).await {
        damage(store, &name, 1).await;
    }
}

// FM-18, RV-3: the Library is the one whose Keyring authenticates under the
// Master Key, and another Library's Master Key opens nothing of it.
#[tokio::test]
async fn a_keyring_opens_under_its_own_master_key_alone() {
    let store = created().await;
    assert!(matches!(
        try_keyring(&store, &control_keys(), &once()).await,
        KeyringTrial::Opens
    ));
    assert!(matches!(
        try_keyring(&store, &other_keys(), &once()).await,
        KeyringTrial::AnotherKey
    ));
}

#[tokio::test]
async fn a_place_with_no_keyring_says_nothing() {
    let store = InMemoryStore::new(PAGE_SIZE);
    store
        .put(
            "key-of-the-cellar.txt",
            ByteStream::from(b"a note".to_vec()),
        )
        .await
        .expect("a store in memory takes a write");
    assert!(matches!(
        try_keyring(&store, &control_keys(), &once()).await,
        KeyringTrial::NoKeyring
    ));
}

// KL-1, KL-6: one replica that reads back is enough.
#[tokio::test]
async fn one_whole_replica_is_enough() {
    let store = created().await;
    let replicas = names(&store, ControlObjectName::KEYRING_REPLICA_NAME_PREFIX).await;
    let (_, others) = replicas.split_last().expect("a Keyring has replicas");
    assert!(!others.is_empty(), "the policy writes more than one");
    for name in others {
        damage(&store, name, 1).await;
    }
    assert!(matches!(
        try_keyring(&store, &control_keys(), &once()).await,
        KeyringTrial::Opens
    ));
}

// KL-5, RV-7: a Keyring every replica of which is damaged fails to authenticate
// under its own Master Key exactly as under another's. The head still opens, so
// it is said to be unreadable rather than another key's.
#[tokio::test]
async fn a_damaged_keyring_is_not_told_as_another_key_s() {
    let store = created().await;
    damage_the_keyring(&store).await;
    let trial = try_keyring(&store, &control_keys(), &once()).await;
    assert!(
        matches!(
            &trial,
            KeyringTrial::Undecided(CommitError::KeyringUnreadable {
                cause: UnusableReplica::Unreadable(_),
                ..
            })
        ),
        "{trial:?}"
    );
}

// RV-7: a Keyring every replica of which is gone is lost, and a head that opens
// still says whose the Library is; under another key nothing there does.
#[tokio::test]
async fn a_lost_keyring_is_not_told_as_one_not_written_yet() {
    let whole = created().await;
    let store = InMemoryStore::new(PAGE_SIZE);
    for name in names(&whole, ControlObjectName::HEAD_NAME_PREFIX).await {
        let head = whole
            .get(&ObjectRef::new(&name), None)
            .await
            .expect("the head is there");
        store
            .put(&name, head)
            .await
            .expect("a store in memory takes a write");
    }
    let trial = try_keyring(&store, &control_keys(), &once()).await;
    assert!(
        matches!(
            &trial,
            KeyringTrial::Undecided(CommitError::KeyringUnreadable {
                cause: UnusableReplica::Absent,
                ..
            })
        ),
        "{trial:?}"
    );
    assert!(matches!(
        try_keyring(&store, &other_keys(), &once()).await,
        KeyringTrial::NoKeyring
    ));
}

// Bytes that are no control object's at all are under no key, so they say
// nothing about whose the Library is.
#[tokio::test]
async fn replicas_that_are_no_control_objects_say_nothing_of_the_key() {
    let store = created().await;
    for name in names(&store, ControlObjectName::KEYRING_REPLICA_NAME_PREFIX).await {
        store
            .put(&name, ByteStream::from(b"not one".to_vec()))
            .await
            .expect("a store in memory takes a write");
    }
    let trial = try_keyring(&store, &other_keys(), &once()).await;
    assert!(
        matches!(
            &trial,
            KeyringTrial::Undecided(CommitError::KeyringUnreadable { .. })
        ),
        "{trial:?}"
    );
}

/// A store that will not hand over the objects whose names start with `refused`.
struct Withholding {
    store: InMemoryStore,
    refused: &'static str,
}

#[async_trait]
impl ObjectStore for Withholding {
    async fn get(&self, object: &ObjectRef, range: Option<Range<u64>>) -> Result<ByteStream> {
        if object.as_str().starts_with(self.refused) {
            return Err(Error::PermissionDenied {
                detail: "withheld".to_owned(),
                source: None,
            });
        }
        self.store.get(object, range).await
    }
    async fn list_by_prefix(&self, prefix: &str, page: Option<&PageToken>) -> Result<ObjectPage> {
        self.store.list_by_prefix(prefix, page).await
    }
    async fn put(&self, _: &str, _: ByteStream) -> Result<UploadedObject> {
        unreachable!("a trial writes nothing")
    }
    async fn put_if_absent(&self, _: &CommitSlot, _: ByteStream) -> Result<ObjectRef> {
        unreachable!("a trial writes nothing")
    }
    fn object_at(&self, _: &CommitSlot) -> Result<ObjectRef> {
        unreachable!("a trial writes nothing")
    }
    async fn list(&self, _: Option<&PageToken>) -> Result<ObjectPage> {
        unreachable!("a trial lists by prefix")
    }
    async fn reserve_create(&self, _: &str) -> Result<CommitSlot> {
        unreachable!("a trial writes nothing")
    }
    async fn trash(&self, _: &ObjectRef) -> Result<()> {
        unreachable!("a trial removes nothing")
    }
    async fn purge(&self, _: &ObjectRef) -> Result<()> {
        unreachable!("a trial removes nothing")
    }
}

// KL-15: of a replica Storage would not hand over nothing is known, under
// whichever key the Library is.
#[tokio::test]
async fn a_keyring_out_of_reach_is_undecided_under_any_key() {
    for refused in [
        ControlObjectName::KEYRING_REPLICA_NAME_PREFIX,
        ControlObjectName::HEAD_NAME_PREFIX,
    ] {
        let store = Withholding {
            store: created().await,
            refused,
        };
        let trial = try_keyring(&store, &other_keys(), &once()).await;
        assert!(
            matches!(&trial, KeyringTrial::Undecided(_)),
            "{refused}: {trial:?}"
        );
    }
}

// KL-10: while a rotation is incomplete the Keyring holds generations of
// two epochs, and each epoch's Master Key is this Library's: a Recovery Code
// from before the rotation is not another Library's.
#[tokio::test]
async fn a_generation_of_either_epoch_opens_the_library() {
    let store = created().await;
    let rotated = other_keys();
    let replica = names(&store, ControlObjectName::KEYRING_REPLICA_NAME_PREFIX)
        .await
        .remove(0);
    let ControlObjectName::KeyringReplica {
        set_digest,
        replica,
        ..
    } = ControlObjectName::parse(&replica).expect("a listed replica parses")
    else {
        panic!("{replica} names a replica");
    };
    let table = coffret_format::encode_keyring(&Default::default(), MasterKeyEpoch::FIRST)
        .expect("a key table of nothing encodes");
    let name = ControlObjectName::keyring_replica(generation(1), &set_digest, replica)
        .expect("a real digest names a replica");
    store_control(&store, &rotated, &name, ControlObjectKind::Keyring, &table).await;

    for keys in [control_keys(), rotated] {
        assert!(matches!(
            try_keyring(&store, &keys, &once()).await,
            KeyringTrial::Opens
        ));
    }
}
