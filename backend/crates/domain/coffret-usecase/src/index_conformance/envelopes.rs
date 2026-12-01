use std::collections::{BTreeMap, BTreeSet};

use coffret_model::{
    ContainerKeyStatus, ContainerKind, Generation, IndexCheckpoint, KeyEnvelope, KeyTable,
    KeyringElement, KeyringSegmentChange, KeyringSelection, LiveKeyringSegments, MasterKeyEpoch,
    SnapshotContent,
};

use crate::device_state::{CommittedEnvelopes, KeptEnvelope, VerifiedReplica};
use crate::index::Index;
use crate::index_conformance::fixtures::{addition, container_id, keyring, record, snapshot};
use crate::index_conformance::index_under_test::IndexUnderTest;
use crate::index_error::IndexError;
use crate::provider_hash::ProviderHash;

/// An envelope a fixture's Container is mapped to, told apart by its seed.
fn envelope(seed: u8) -> KeyEnvelope {
    KeyEnvelope::from_bytes([seed; KeyEnvelope::BYTE_LEN])
}

/// The key table mapping each of `elements`, in canonical order.
fn table(elements: Vec<KeyringElement>) -> KeyTable {
    KeyTable::canonical(elements).expect("a fixture maps each Container once")
}

/// The one live segment the head at `number` stands on, of the first epoch,
/// mapping `elements`.
fn committed(number: u64, elements: Vec<KeyringElement>) -> CommittedEnvelopes {
    CommittedEnvelopes {
        master_key_epoch: MasterKeyEpoch::FIRST,
        live: keyring(number).into(),
        tables: vec![(
            Generation::new(number).expect("a fixture's generation is one"),
            table(elements),
        )],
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
                    keyring(5).into(),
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
            live: keyring(5).into(),
            tables: vec![(
                Generation::new(5).expect("a generation"),
                table(vec![KeyringElement::envelope(container_id(1), envelope(8))]),
            )],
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

/// The Journal record at `number` adding `additions` and the Keyring segments
/// `added` (each the fixture's tuple at that generation) and removing the
/// segments at `removed`, in the segment form (spec: FM-15).
fn segment_record(
    number: u64,
    additions: Vec<coffret_model::ContainerAddition>,
    added: &[u64],
    removed: &[u64],
) -> coffret_model::JournalRecord {
    let change = KeyringSegmentChange::new(
        added.iter().copied().map(keyring).collect(),
        removed
            .iter()
            .map(|number| Generation::new(*number).expect("a fixture's generation is one"))
            .collect(),
    )
    .expect("the fixture lists its segments in order");
    let whole = record(number, additions, Vec::new());
    coffret_model::JournalRecord::canonical(
        whole.generation(),
        whole.prev(),
        whole.master_key_epoch(),
        KeyringSelection::Segments(change),
        None,
        None,
        whole.into_additions(),
        Vec::new(),
    )
    .expect("a fixture holds a record a commit could have written")
}

/// The envelopes of every live segment are kept side by side: keeping one
/// segment's leaves another live segment's rows where they are, and the rows
/// of a segment a record removed are dropped the next time any are kept
/// (spec: KL-19, KL-20). The rows a catalog keeps are counted by the segment
/// they were taken from, a removed segment's not among them.
pub async fn the_envelopes_of_every_live_segment_are_kept_side_by_side(fixture: &IndexUnderTest) {
    let index = fixture.index();
    index
        .apply(segment_record(
            0,
            vec![addition(1, ContainerKind::OneFile, &["a.jpg"])],
            &[0],
            &[],
        ))
        .await
        .expect("the first record applies");
    let first = |number: u64, elements| CommittedEnvelopes {
        master_key_epoch: MasterKeyEpoch::FIRST,
        live: LiveKeyringSegments::new(
            [0, 1][..=usize::try_from(number).expect("a small number")]
                .iter()
                .copied()
                .map(keyring)
                .collect(),
        )
        .expect("in order"),
        tables: vec![(
            Generation::new(number).expect("a generation"),
            table(elements),
        )],
    };
    assert!(index
        .keep_envelopes(first(
            0,
            vec![KeyringElement::envelope(container_id(1), envelope(1))],
        ))
        .await
        .expect("keeping the first segment's envelopes must succeed"));

    index
        .apply(segment_record(
            1,
            vec![addition(2, ContainerKind::OneFile, &["b.jpg"])],
            &[1],
            &[],
        ))
        .await
        .expect("a record adding a segment applies");
    let checkpoint = index
        .checkpoint()
        .await
        .expect("reading the checkpoint must succeed")
        .expect("the catalog stands at a committed state");
    assert_eq!(
        checkpoint.keyring(),
        &LiveKeyringSegments::new(vec![keyring(0), keyring(1)]).expect("in order"),
        "the record's segment is live beside the one before it",
    );
    assert!(index
        .keep_envelopes(first(
            1,
            vec![KeyringElement::envelope(container_id(2), envelope(2))],
        ))
        .await
        .expect("keeping the second segment's envelopes must succeed"));
    assert_eq!(
        kept_of(index, &[1, 2]).await,
        vec![
            (1, row(0, ContainerKeyStatus::Envelope(envelope(1)))),
            (2, row(1, ContainerKeyStatus::Envelope(envelope(2)))),
        ],
        "the first segment's row stays beside the second's",
    );
    assert_eq!(
        index
            .kept_envelope_counts()
            .await
            .expect("counting the kept envelopes must succeed"),
        BTreeMap::from([
            (Generation::new(0).expect("a generation"), 1),
            (Generation::new(1).expect("a generation"), 1),
        ]),
    );

    // A record replacing the first segment: its row no longer opens anything,
    // and goes the next time envelopes are kept.
    index
        .apply(segment_record(2, Vec::new(), &[2], &[0]))
        .await
        .expect("a record replacing a segment applies");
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
        "a row of a removed segment opens nothing",
    );
    assert!(index
        .keep_envelopes(CommittedEnvelopes {
            master_key_epoch: MasterKeyEpoch::FIRST,
            live: checkpoint.keyring().clone(),
            tables: vec![(
                Generation::new(2).expect("a generation"),
                table(vec![KeyringElement::key_lost(container_id(1))]),
            )],
        })
        .await
        .expect("keeping the replacement's envelopes must succeed"));
    assert_eq!(
        kept_of(index, &[1, 2]).await,
        vec![
            (1, row(2, ContainerKeyStatus::KeyLost)),
            (2, row(1, ContainerKeyStatus::Envelope(envelope(2)))),
        ],
        "the replacement's row stands where the removed segment's did",
    );
}

/// A record whose Keyring lists are not ones a commit on the live segments
/// could have written is refused whole, and the catalog stays where it was
/// (spec: FM-15, KL-20).
pub async fn a_record_removing_a_segment_that_is_not_live_is_refused(fixture: &IndexUnderTest) {
    let index = fixture.index();
    index
        .apply(segment_record(0, Vec::new(), &[0], &[]))
        .await
        .expect("the first record applies");
    let before = index.snapshot().await.expect("the catalog snapshots");

    let refused = index
        .apply(segment_record(
            1,
            vec![addition(1, ContainerKind::OneFile, &["a.jpg"])],
            &[1],
            &[5],
        ))
        .await;
    assert!(
        matches!(
            refused,
            Err(IndexError::KeyringSegmentsRefused { generation, .. })
                if generation == Generation::new(1).expect("a generation")
        ),
        "{refused:?}",
    );
    assert_eq!(
        index.snapshot().await.expect("the catalog snapshots"),
        before,
        "nothing of the record was applied",
    );
}

/// The Keyring replicas a device verified are kept in place of the ones kept
/// before, and read back as they were kept (spec: KL-11).
pub async fn the_verified_replicas_are_kept_in_place_of_the_ones_before(fixture: &IndexUnderTest) {
    let index = fixture.index();
    assert!(index
        .verified_replicas()
        .await
        .expect("reading the verified replicas must succeed")
        .is_empty());
    let verified = |name: &str, hash: &str, elements: u64| {
        (
            name.to_owned(),
            VerifiedReplica {
                provider_hash: ProviderHash::new(hash),
                elements,
            },
        )
    };
    let first = BTreeMap::from([
        verified("key-1-ab-r0-of-2.cfrt", "md5-a", 3),
        verified("key-1-ab-r1-of-2.cfrt", "md5-b", 3),
    ]);
    index
        .keep_verified_replicas(first.clone())
        .await
        .expect("keeping the verified replicas must succeed");
    assert_eq!(
        index
            .verified_replicas()
            .await
            .expect("reading the verified replicas must succeed"),
        first
    );

    let second = BTreeMap::from([verified("key-2-cd-r0-of-1.cfrt", "\"etag\"", 0)]);
    index
        .keep_verified_replicas(second.clone())
        .await
        .expect("keeping the verified replicas must succeed");
    assert_eq!(
        index
            .verified_replicas()
            .await
            .expect("reading the verified replicas must succeed"),
        second,
        "every replica kept before is replaced",
    );
}
