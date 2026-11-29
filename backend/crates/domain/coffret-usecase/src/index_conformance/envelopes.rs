use std::collections::BTreeSet;

use coffret_model::{
    ContainerKeyStatus, ContainerKind, Generation, IndexCheckpoint, KeyEnvelope, KeyTable,
    KeyringElement, MasterKeyEpoch, SnapshotContent,
};

use crate::device_state::{CommittedEnvelopes, KeptEnvelope};
use crate::index::Index;
use crate::index_conformance::fixtures::{addition, container_id, keyring, record, snapshot};
use crate::index_conformance::index_under_test::IndexUnderTest;

/// An envelope a fixture's Container is mapped to, told apart by its seed.
fn envelope(seed: u8) -> KeyEnvelope {
    KeyEnvelope::from_bytes([seed; KeyEnvelope::BYTE_LEN])
}

/// The key table mapping each of `elements`, in canonical order.
fn table(elements: Vec<KeyringElement>) -> KeyTable {
    KeyTable::canonical(elements).expect("a fixture maps each Container once")
}

/// The generation the head at `number` selects, of the first epoch, mapping
/// `elements`.
fn committed(number: u64, elements: Vec<KeyringElement>) -> CommittedEnvelopes {
    CommittedEnvelopes {
        master_key_epoch: MasterKeyEpoch::FIRST,
        keyring: keyring(number),
        key_table: table(elements),
    }
}

/// What `index` keeps of the keys of the Containers seeded `seeds`.
async fn kept_of(index: &dyn Index, seeds: &[u8]) -> Vec<(u8, KeptEnvelope)> {
    let ids: BTreeSet<_> = seeds.iter().map(|seed| container_id(*seed)).collect();
    let kept = index
        .kept_envelopes(&ids)
        .await
        .expect("reading the kept envelopes must succeed");
    seeds
        .iter()
        .filter_map(|seed| kept.get(&container_id(*seed)).map(|kept| (*seed, *kept)))
        .collect()
}

/// A row kept from the generation at `number` of the first epoch.
fn row(number: u64, key: ContainerKeyStatus) -> KeptEnvelope {
    KeptEnvelope {
        key,
        generation: Generation::new(number).expect("a fixture's generation is one"),
        master_key_epoch: MasterKeyEpoch::FIRST,
    }
}

/// The device keeps the envelope, or the key-lost marker, the committed
/// Keyring generation its checkpoint names maps each current Container to, and
/// only that generation's (spec: KL-7, KL-17, KL-19).
///
/// A key table of a generation the catalog does not stand at — one it has
/// moved past, or one it has not reached — is not kept, and leaves the rows as
/// they were: a row a fetch may open a Container with is one of the generation
/// the checkpoint names. An element for a Container the catalog does not hold
/// is not kept either.
pub async fn the_envelopes_of_the_generation_the_checkpoint_names_are_kept(
    fixture: &IndexUnderTest,
) {
    let index = fixture.index();
    assert!(
        !index
            .keep_envelopes(committed(4, Vec::new()))
            .await
            .expect("keeping envelopes on a fresh catalog must succeed"),
        "a catalog standing at no committed state keeps none",
    );

    index
        .restore(snapshot(
            4,
            vec![
                addition(1, ContainerKind::OneFile, &["a.jpg"]),
                addition(2, ContainerKind::OneFile, &["b.jpg"]),
            ],
            None,
        ))
        .await
        .expect("restoring a Snapshot must succeed");
    assert!(
        kept_of(index, &[1, 2]).await.is_empty(),
        "nothing is kept yet"
    );

    assert!(index
        .keep_envelopes(committed(
            4,
            vec![
                KeyringElement::envelope(container_id(1), envelope(1)),
                KeyringElement::key_lost(container_id(2)),
                // Not a Container this catalog holds.
                KeyringElement::envelope(container_id(9), envelope(9)),
            ],
        ))
        .await
        .expect("keeping the envelopes must succeed"));
    assert_eq!(
        kept_of(index, &[1, 2, 9]).await,
        vec![
            (1, row(4, ContainerKeyStatus::Envelope(envelope(1)))),
            (2, row(4, ContainerKeyStatus::KeyLost)),
        ],
        "the key-lost marker is kept as such, and nothing of a Container the catalog lacks",
    );

    for other in [3, 5] {
        assert!(
            !index
                .keep_envelopes(committed(
                    other,
                    vec![KeyringElement::envelope(container_id(1), envelope(7))],
                ))
                .await
                .expect("offering another generation must succeed"),
            "generation {other} is not the one the checkpoint names",
        );
    }
    assert_eq!(
        kept_of(index, &[1]).await,
        vec![(1, row(4, ContainerKeyStatus::Envelope(envelope(1))))],
        "and the rows are as they were",
    );
}

/// A restore and a replay leave the kept rows alone, and the generation the
/// catalog then stands at replaces every one of them: the rows of Containers
/// that left the current set are dropped (spec: KL-7, KL-19).
///
/// Left alone, the rows name a generation the catalog has moved past, which
/// [`KeptEnvelope::taken_at`] tells a fetch not to open a Container with.
pub async fn the_next_generation_replaces_every_kept_envelope(fixture: &IndexUnderTest) {
    let index = fixture.index();
    index
        .restore(snapshot(
            4,
            vec![
                addition(1, ContainerKind::OneFile, &["a.jpg"]),
                addition(2, ContainerKind::OneFile, &["b.jpg"]),
            ],
            None,
        ))
        .await
        .expect("restoring a Snapshot must succeed");
    assert!(index
        .keep_envelopes(committed(
            4,
            vec![
                KeyringElement::envelope(container_id(1), envelope(1)),
                KeyringElement::envelope(container_id(2), envelope(2)),
            ],
        ))
        .await
        .expect("keeping the envelopes must succeed"));

    index
        .apply(record(
            5,
            vec![addition(3, ContainerKind::OneFile, &["c.jpg"])],
            vec![container_id(2)],
        ))
        .await
        .expect("replaying a record must succeed");
    let checkpoint = index
        .checkpoint()
        .await
        .expect("reading the checkpoint must succeed")
        .expect("the catalog stands at a committed state");
    let rows = kept_of(index, &[1, 2]).await;
    assert_eq!(rows.len(), 2, "a replay leaves the rows alone: {rows:?}");
    assert!(
        rows.iter().all(|(_, kept)| !kept.taken_at(&checkpoint)),
        "and none of them is of the generation the catalog now stands at",
    );

    assert!(index
        .keep_envelopes(committed(
            5,
            vec![
                KeyringElement::envelope(container_id(1), envelope(1)),
                KeyringElement::envelope(container_id(3), envelope(3)),
            ],
        ))
        .await
        .expect("keeping the next generation must succeed"));
    assert_eq!(
        kept_of(index, &[1, 2, 3]).await,
        vec![
            (1, row(5, ContainerKeyStatus::Envelope(envelope(1)))),
            (3, row(5, ContainerKeyStatus::Envelope(envelope(3)))),
        ],
        "the removed Container's row is dropped",
    );
}

/// A Master Key rotation brings a new epoch, and the generation of that epoch
/// replaces every row (spec: KL-10, KL-19).
///
/// Its envelopes are sealed under the new Master Key, so a row of the old
/// epoch is no envelope a fetch could open the Container with, whatever its
/// generation.
pub async fn a_new_epoch_replaces_every_kept_envelope(fixture: &IndexUnderTest) {
    let index = fixture.index();
    index
        .restore(snapshot(
            4,
            vec![addition(1, ContainerKind::OneFile, &["a.jpg"])],
            None,
        ))
        .await
        .expect("restoring a Snapshot must succeed");
    assert!(index
        .keep_envelopes(committed(
            4,
            vec![KeyringElement::envelope(container_id(1), envelope(1))],
        ))
        .await
        .expect("keeping the envelopes must succeed"));

    let rotated = MasterKeyEpoch::FIRST
        .next()
        .expect("the first epoch has a successor");
    let (container, entries) = addition(1, ContainerKind::OneFile, &["a.jpg"]).into_locations();
    index
        .restore(
            SnapshotContent::canonical(
                IndexCheckpoint::at_head(
                    rotated,
                    Generation::new(5).expect("a generation"),
                    None,
                    keyring(5),
                ),
                None,
                vec![container],
                entries,
            )
            .expect("a fixture holds a Library an Index could stand at"),
        )
        .await
        .expect("restoring the activation's content must succeed");
    let checkpoint = index
        .checkpoint()
        .await
        .expect("reading the checkpoint must succeed")
        .expect("the catalog stands at a committed state");
    assert!(
        kept_of(index, &[1])
            .await
            .iter()
            .all(|(_, kept)| !kept.taken_at(&checkpoint)),
        "a row of the old epoch opens nothing under the new one",
    );
    assert!(
        !index
            .keep_envelopes(committed(
                5,
                vec![KeyringElement::envelope(container_id(1), envelope(1))],
            ))
            .await
            .expect("offering the old epoch's table must succeed"),
        "the generation of the old epoch is not the one the checkpoint names",
    );

    assert!(index
        .keep_envelopes(CommittedEnvelopes {
            master_key_epoch: rotated,
            keyring: keyring(5),
            key_table: table(vec![KeyringElement::envelope(container_id(1), envelope(8))]),
        })
        .await
        .expect("keeping the new epoch's envelopes must succeed"));
    assert_eq!(
        kept_of(index, &[1]).await,
        vec![(
            1,
            KeptEnvelope {
                key: ContainerKeyStatus::Envelope(envelope(8)),
                generation: Generation::new(5).expect("a generation"),
                master_key_epoch: rotated,
            },
        )],
    );
}
