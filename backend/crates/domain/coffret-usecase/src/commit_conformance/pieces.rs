use std::collections::BTreeSet;

use coffret_format::{encode_control_object, encode_index_snapshot, ControlEncodeRequest};
use coffret_format::{IndexSnapshotPayload, Purpose};
use coffret_model::{ContainerKind, ControlObjectKind, ControlObjectName, JournalRecord};

use crate::byte_stream::ByteStream;
use crate::commit::CommitPolicy;
use crate::commit::{catch_up, commit_batch, CheckpointOutcome, PreparedBatch};
use crate::commit_conformance::commit_under_test::CommitUnderTest;
use crate::commit_conformance::counting_store::CountingStore;
use crate::commit_conformance::fixtures::{
    container_id, control_keys, policy, prepared, purpose_key, request_under,
};
use crate::commit_conformance::library::Library;
use crate::control_head::ControlHead;
use crate::generations::generation;
use crate::in_memory_index::InMemoryIndex;
use crate::index::Index;
use crate::object_store::ObjectStore;
use crate::snapshot_pieces::PiecePolicy;

/// A policy that checkpoints every head and cuts a piece at every Entry, so
/// that a Library of a handful of Entries is a manifest of as many pieces, and
/// what a commit changes is one piece and not the only one.
pub(crate) fn checkpointing_every_entry() -> CommitPolicy {
    policy()
        .with_checkpoint_threshold(0)
        .with_piece_policy(PiecePolicy {
            min_entries: 1,
            max_entries: 1,
            boundary_divisor: 1,
        })
}

/// Commits one one-file Container of `seed` at each of `paths`, from `index`,
/// under `policy`, and answers with the record.
pub(crate) async fn commit_files(
    store: &dyn ObjectStore,
    index: &dyn Index,
    files: &[(u8, &str)],
    policy: CommitPolicy,
) -> (JournalRecord, CheckpointOutcome) {
    let mut additions = Vec::with_capacity(files.len());
    for (seed, path) in files {
        Library::upload_container(store, container_id(*seed)).await;
        additions.push(prepared(*seed, ContainerKind::OneFile, &[path]));
    }
    let keys = control_keys();
    let outcome = commit_batch(request_under(
        store,
        index,
        &keys,
        PreparedBatch::adding(additions),
        policy,
    ))
    .await
    .unwrap_or_else(|failure| panic!("an uncontested commit must succeed: {failure:?}"));
    (outcome.record, outcome.checkpoint)
}

/// The names of the pieces the checkpoint of `generation` lists, which has to
/// be a manifest.
pub(crate) async fn listed_pieces(
    store: &dyn ObjectStore,
    generation: coffret_model::Generation,
) -> Vec<ControlObjectName> {
    let (_, manifest) = Library::read(store)
        .await
        .checkpoint(store, generation)
        .await;
    manifest
        .expect("the checkpoint is a manifest")
        .pieces()
        .iter()
        .map(|piece| piece.object_name().clone())
        .collect()
}

/// The names of the pieces `store` was asked to write, in order.
fn pieces_written(store: &CountingStore<'_>) -> Vec<String> {
    store
        .written()
        .into_iter()
        .filter(|name| name.starts_with(ControlObjectName::INDEX_SNAPSHOT_PIECE_NAME_PREFIX))
        .collect()
}

/// A checkpoint after one small commit on a Library that already has a
/// manifest writes the pieces of the ranges that commit changed and the
/// manifest, and no piece it leaves as it was (spec: CK-8, FM-16).
///
/// The pieces are counted at the store, by the names the unconditional write
/// was aimed at, because what the case is about is what reached Storage: a
/// checkpoint that wrote every piece again would produce the same manifest.
pub async fn a_checkpoint_writes_only_the_pieces_whose_ranges_changed(fixture: &CommitUnderTest) {
    let store = fixture.store();
    let index = fixture.index();
    let (_, first) = commit_files(
        store,
        index,
        &[
            (1, "albums/a.jpg"),
            (2, "albums/m.jpg"),
            (3, "albums/t.jpg"),
        ],
        checkpointing_every_entry(),
    )
    .await;
    assert!(
        matches!(first, CheckpointOutcome::Written { .. }),
        "the first commit writes its checkpoint, got {first:?}"
    );
    let before = listed_pieces(store, generation(1)).await;
    assert_eq!(before.len(), 3, "one piece an Entry: {before:?}");

    let counting = CountingStore::around(store);
    let (_, second) = commit_files(
        &counting,
        index,
        &[(4, "albums/n.jpg")],
        checkpointing_every_entry(),
    )
    .await;
    assert!(
        matches!(second, CheckpointOutcome::Written { .. }),
        "the second commit writes its checkpoint too, got {second:?}"
    );

    let after = listed_pieces(store, generation(2)).await;
    assert_eq!(after.len(), 4, "the new Entry is a piece of its own");
    let new: Vec<String> = after
        .iter()
        .filter(|piece| !before.contains(piece))
        .map(ToString::to_string)
        .collect();
    assert_eq!(new.len(), 1, "one piece is new: {after:?} after {before:?}");
    assert_eq!(
        pieces_written(&counting),
        new,
        "the one new piece is the only piece written; the three the commit left alone are \
         listed again under the names they were written under",
    );
}

/// A Library checkpointed in the whole form is caught up from it, and the next
/// checkpoint writes a manifest, from which a device holding nothing catches
/// up to the same catalog (spec: CK-9, FM-16, RV-1).
///
/// The whole Snapshot is put in the head's slot the way a build before
/// manifests put it there. The second device adopts it, and so keeps no
/// pieces: its next checkpoint writes every piece, which is how a Library
/// moves to the new form. The third device holds nothing and starts from that
/// manifest, keeping its pieces with no range changed.
pub async fn a_library_checkpointed_whole_moves_to_manifests(fixture: &CommitUnderTest) {
    let store = fixture.store();
    let keys = control_keys();
    let (record, _) = commit_files(
        store,
        fixture.index(),
        &[(1, "albums/a.jpg"), (2, "albums/m.jpg")],
        policy(),
    )
    .await;

    // The whole Snapshot a build before manifests wrote into this head's slot.
    let content = fixture
        .index()
        .snapshot()
        .await
        .expect("a committed catalog snapshots");
    // A whole Snapshot names one Keyring tuple: the newest live segment, which
    // holds every Container this case committed, the first head's segment
    // mapping none (spec: FM-16).
    let content = content.map_keyring(|live| {
        live.segments()
            .last()
            .expect("a committed Library has a live segment")
            .clone()
    });
    let payload = encode_index_snapshot(&IndexSnapshotPayload::ordinary(content))
        .expect("a Snapshot of a real catalog encodes");
    let name = ControlObjectName::index_snapshot(record.generation());
    let object = encode_control_object(&ControlEncodeRequest::new(
        &name,
        ControlObjectKind::IndexSnapshot,
        &purpose_key(Purpose::ControlIndexSnapshot),
        &payload,
    ))
    .expect("sealing a Snapshot under a real key must succeed");
    let slot = ControlHead::at(record.generation()).snapshot_slot(record.snapshot_slot());
    store
        .put_if_absent(&slot, ByteStream::from(object.bytes().to_vec()))
        .await
        .expect("the head's snapshot slot is free");
    let (_, whole) = Library::read(store)
        .await
        .checkpoint(store, record.generation())
        .await;
    assert!(whole.is_none(), "the first checkpoint is whole");

    let other = fixture.other();
    let (moved, outcome) = commit_files(
        store,
        other,
        &[(3, "albums/t.jpg")],
        checkpointing_every_entry(),
    )
    .await;
    assert!(
        matches!(outcome, CheckpointOutcome::Written { .. }),
        "the device that caught up from the whole Snapshot writes the next checkpoint, got \
         {outcome:?}"
    );
    let listed = listed_pieces(store, moved.generation()).await;
    assert_eq!(listed.len(), 3, "every Entry is in a piece");

    let third = InMemoryIndex::new();
    catch_up(store, &third, &keys, &policy().retry)
        .await
        .expect("a Library checkpointed by a manifest is one to catch up with");
    let caught_up = third
        .snapshot()
        .await
        .expect("a caught-up catalog stands somewhere");
    assert_eq!(
        caught_up.adopted_from(),
        Some(&ControlObjectName::index_snapshot(moved.generation())),
        "the manifest is what the device holding nothing started from",
    );
    let committed = other
        .snapshot()
        .await
        .expect("the committing catalog stands somewhere");
    assert_eq!(caught_up.checkpoint(), committed.checkpoint());
    assert_eq!(caught_up.containers(), committed.containers());
    assert_eq!(
        caught_up.entries(),
        committed.entries(),
        "the catalog read out of the pieces is the one the committing device holds",
    );
    let kept = third
        .kept_pieces()
        .await
        .expect("reading the kept pieces must succeed")
        .expect("a device that adopted a manifest keeps its pieces");
    assert_eq!(
        kept.list
            .pieces()
            .iter()
            .map(|piece| piece.object_name().clone())
            .collect::<Vec<_>>(),
        listed,
        "the pieces kept are the manifest's",
    );
    assert!(kept.changed.is_empty(), "and no range is changed since");
}

/// A piece the newest manifest lists that is gone from Storage is written
/// again by the next checkpoint, under the same name, from the catalog
/// (spec: CK-8, FM-16).
///
/// The piece's range is one the next commit does not touch, so the catalog
/// still holds it as the piece did, and the manifest lists it again: a
/// manifest names pieces that are there.
pub async fn a_missing_piece_is_written_again_under_its_name(fixture: &CommitUnderTest) {
    let store = fixture.store();
    let index = fixture.index();
    commit_files(
        store,
        index,
        &[
            (1, "albums/a.jpg"),
            (2, "albums/m.jpg"),
            (3, "albums/t.jpg"),
        ],
        checkpointing_every_entry(),
    )
    .await;
    let before = listed_pieces(store, generation(1)).await;
    let lost = before.last().expect("the manifest lists pieces").clone();
    let library = Library::read(store).await;
    for object in library.copies(&lost) {
        store
            .trash(object)
            .await
            .expect("trashing a piece must succeed");
    }
    assert!(
        !Library::read(store).await.holds(&lost),
        "the piece is gone"
    );

    let counting = CountingStore::around(store);
    commit_files(
        &counting,
        index,
        &[(4, "albums/b.jpg")],
        checkpointing_every_entry(),
    )
    .await;

    let written: BTreeSet<String> = pieces_written(&counting).into_iter().collect();
    assert!(
        written.contains(&lost.to_string()),
        "the lost piece is written again under its own name: {written:?}"
    );
    assert!(
        listed_pieces(store, generation(2)).await.contains(&lost),
        "and the next manifest lists it as before"
    );
    // Reading the manifest back opened every piece it lists, the rewritten
    // one included, and held each to its digest.
    assert!(Library::read(store).await.holds(&lost));
}
