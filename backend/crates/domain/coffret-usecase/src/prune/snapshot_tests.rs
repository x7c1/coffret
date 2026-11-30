//! What a prune does with the checkpoints it does not rest on and with the
//! pieces of Index Snapshots, and the gate it holds the pieces of the one it
//! rests on to (spec: CK-5, CK-6, CK-9, FM-12, FM-16).
//!
//! The Libraries here are cut a piece an Entry, so that a checkpoint lists
//! pieces earlier checkpoints wrote beside the ones it writes itself, and a
//! removal leaves a piece no later checkpoint lists. What Storage holds is
//! read off its listing by name, as the prune's other cases do.

use std::collections::BTreeSet;

use coffret_format::{
    decode_checkpoint, decode_control_object, decode_snapshot_piece, encode_control_object,
    encode_index_snapshot_manifest, encode_snapshot_piece, snapshot_piece_digest,
    ControlEncodeRequest, DecodedCheckpoint, IndexSnapshotManifest, PieceReference, Purpose,
    PurposeKey, SnapshotPiece,
};
use coffret_model::{
    ContainerKind, ControlObjectKind, ControlObjectName, Generation, MasterKeyEpoch, ObjectRef,
};

use super::tests::{checkpoint, heads, keys, names, policy, put, store_snapshot, RefusingOne};
use super::{prune_journal, PruneError, PruneOutcome, PruneRefusal, PruneRequest};
use crate::commit::{
    commit_batch, write_first_head, CommitError, CommitPolicy, CommitRequest, PreparedBatch,
};
use crate::commit_conformance::fixtures::{container_id, master_key, prepared};
use crate::commit_conformance::pieces::{checkpointing_every_entry, listed_pieces};
use crate::generations::generation;
use crate::in_memory_index::InMemoryIndex;
use crate::in_memory_store::InMemoryStore;
use crate::index::Index;
use crate::library_keys::LibraryKeys;
use crate::object_store::ObjectStore;

/// A piece an Entry, and a checkpoint at every commit.
fn checkpointing() -> CommitPolicy {
    checkpointing_every_entry()
        .with_replica_count(policy().replica_count)
        .with_segment_policy(policy().segments)
}

/// A piece an Entry, and no checkpoint but the one a prune writes.
fn not_checkpointing() -> CommitPolicy {
    checkpointing().with_checkpoint_threshold(1_000)
}

/// Commits a one-file Container of each of `files` and the removal of the
/// Containers of `removing`, from `index` under `policy`, the new Containers
/// put on Storage first.
async fn commit(
    store: &dyn ObjectStore,
    index: &dyn Index,
    keys: &LibraryKeys,
    files: &[(u8, &str)],
    removing: &[u8],
    policy: CommitPolicy,
) -> Generation {
    let mut additions = Vec::with_capacity(files.len());
    for (seed, path) in files {
        put(store, &container_id(*seed).object_name(), b"ciphertext").await;
        additions.push(prepared(*seed, ContainerKind::OneFile, &[path]));
    }
    let batch = PreparedBatch::adding(additions)
        .removing(removing.iter().copied().map(container_id).collect());
    commit_batch(CommitRequest::new(store, index, keys.control(), batch).with_policy(policy))
        .await
        .unwrap_or_else(|failure| panic!("an uncontested commit must succeed: {failure:?}"))
        .record
        .generation()
}

/// Runs a prune that has to succeed, cutting a piece an Entry.
async fn pruned(store: &dyn ObjectStore, index: &dyn Index, keys: &LibraryKeys) -> PruneOutcome {
    prune_journal(PruneRequest::new(store, index, keys).with_policy(not_checkpointing()))
        .await
        .unwrap_or_else(|error| panic!("the prune must succeed: {error}"))
}

/// A created Library checkpointed at its first head as a manifest of a and m,
/// at its second as one adding t, and then committed once more without a
/// checkpoint, removing a and adding z: the pieces of a are listed by the two
/// older manifests and by none a checkpoint of the head would write.
async fn several_checkpoints(store: &InMemoryStore, index: &dyn Index, keys: &LibraryKeys) {
    write_first_head(store, keys.control(), &checkpointing(), None)
        .await
        .expect("creating a Library in an empty store must succeed")
        .expect("an empty store holds no head to find instead");
    commit(
        store,
        index,
        keys,
        &[(1, "albums/a.jpg"), (2, "albums/m.jpg")],
        &[],
        checkpointing(),
    )
    .await;
    commit(
        store,
        index,
        keys,
        &[(3, "albums/t.jpg")],
        &[],
        checkpointing(),
    )
    .await;
    commit(
        store,
        index,
        keys,
        &[(4, "albums/z.jpg")],
        &[1],
        not_checkpointing(),
    )
    .await;
    let listed = names(store).await;
    assert!(
        listed.contains("idx-1.cfrt") && listed.contains("idx-2.cfrt"),
        "{listed:?}"
    );
    assert!(!listed.contains("idx-3.cfrt"), "{listed:?}");
}

/// The names in `names` of the pieces whose generation `keep` says yes to.
fn pieces_where(names: &BTreeSet<String>, keep: impl Fn(Generation) -> bool) -> BTreeSet<String> {
    names
        .iter()
        .filter(|name| {
            matches!(
                ControlObjectName::parse(name),
                Ok(ControlObjectName::IndexSnapshotPiece { generation, .. }) if keep(generation)
            )
        })
        .cloned()
        .collect()
}

/// The spellings of `names`.
fn spelled<'a>(names: impl IntoIterator<Item = &'a ControlObjectName>) -> BTreeSet<String> {
    names.into_iter().map(ToString::to_string).collect()
}

/// The name of a piece of a later generation than any head here, as a device
/// checkpointing a newer head would have written ahead of its manifest.
fn later_piece() -> String {
    format!("piece-9-{}.cfrt", "f".repeat(64))
}

// CK-6, FM-12: after several checkpoints the prune resting on the head's
// trashes the older ones and every piece at or below the head that the
// checkpoint it rests on does not list, to the trash and not purged; the
// pieces it lists stay, earlier checkpoints' among them, as do the head and a
// piece of a later generation, which a device checkpointing a newer head may
// be about to list.
#[tokio::test]
async fn unused_pieces_and_older_checkpoints_go_and_the_resting_ones_stay() {
    let keys = keys();
    let store = InMemoryStore::new(8);
    let index = InMemoryIndex::new();
    several_checkpoints(&store, &index, &keys).await;
    let older: BTreeSet<String> = spelled(&listed_pieces(&store, generation(1)).await)
        .union(&spelled(&listed_pieces(&store, generation(2)).await))
        .cloned()
        .collect();
    put(&store, &later_piece(), b"a piece ahead of its manifest").await;

    let outcome = pruned(&store, &index, &keys).await;

    assert!(outcome.wrote_snapshot, "{outcome:?}");
    assert_eq!(
        spelled(&outcome.removed_snapshots),
        BTreeSet::from(["idx-1.cfrt".to_owned(), "idx-2.cfrt".to_owned()]),
    );
    let resting = spelled(&listed_pieces(&store, generation(3)).await);
    let unused: BTreeSet<String> = older.difference(&resting).cloned().collect();
    assert!(!unused.is_empty(), "the removal left a piece unlisted");
    assert_eq!(spelled(&outcome.removed_pieces), unused);
    assert!(
        resting.iter().any(|piece| ControlObjectName::parse(piece)
            .is_ok_and(|parsed| parsed.generation() < generation(3))),
        "the checkpoint rested on lists a piece an earlier one wrote: {resting:?}",
    );
    assert!(!outcome.left_work(), "{outcome:?}");

    let after = names(&store).await;
    assert_eq!(
        pieces_where(&after, |found| found <= generation(3)),
        resting,
        "the pieces at or below the head are the ones the checkpoint rested on lists",
    );
    assert!(after.contains(&later_piece()), "{after:?}");
    assert!(after.contains("idx-3.cfrt"), "{after:?}");
    assert!(after.is_superset(&heads(3..4)), "the head stays: {after:?}");
    assert!(
        !after.contains("idx-1.cfrt") && !after.contains("idx-2.cfrt"),
        "{after:?}"
    );
    for removed in unused
        .iter()
        .map(String::as_str)
        .chain(["idx-1.cfrt", "idx-2.cfrt"])
    {
        store
            .get(&ObjectRef::new(removed), None)
            .await
            .unwrap_or_else(|error| panic!("{removed} is in the trash, not purged: {error}"));
    }
}

// CK-9, RV-1, CK-7: once the older checkpoints and their unused pieces are
// gone, a device holding nothing catches up from the checkpoint the prune
// rested on, and holds the Catalog the device that pruned holds.
#[tokio::test]
async fn a_device_restoring_after_the_prune_holds_the_same_catalog() {
    let keys = keys();
    let store = InMemoryStore::new(8);
    let index = InMemoryIndex::new();
    several_checkpoints(&store, &index, &keys).await;
    let outcome = pruned(&store, &index, &keys).await;
    assert!(!outcome.removed_pieces.is_empty(), "{outcome:?}");

    let joined = InMemoryIndex::new();
    crate::commit::catch_up(&store, &joined, keys.control(), &policy().retry)
        .await
        .expect("a device holding nothing catches up");

    let (held, _, containers, entries) = index
        .snapshot()
        .await
        .expect("the catalog snapshots")
        .into_parts();
    let restored = joined.snapshot().await.expect("the catalog snapshots");
    assert_eq!(
        restored.adopted_from().map(ToString::to_string).as_deref(),
        Some("idx-3.cfrt"),
        "the catalog came from the checkpoint the prune rested on",
    );
    let (joined_at, _, joined_containers, joined_entries) = restored.into_parts();
    assert_eq!(joined_at, held);
    assert_eq!(joined_containers, containers);
    assert_eq!(joined_entries, entries);
}

// CK-6, CK-8, FM-16: a Library checkpointed in the whole form moves to a
// manifest at the checkpoint the prune writes, and the prune resting on it
// trashes the whole Snapshots below it; every piece on Storage is then one the
// manifest lists.
#[tokio::test]
async fn whole_snapshots_below_the_first_manifest_go() {
    let keys = keys();
    let store = InMemoryStore::new(8);
    let index = InMemoryIndex::new();
    write_first_head(&store, keys.control(), &checkpointing(), None)
        .await
        .expect("creating a Library in an empty store must succeed")
        .expect("an empty store holds no head to find instead");
    for (seed, path) in [(1, "albums/a.jpg"), (2, "albums/m.jpg")] {
        let head = commit(
            &store,
            &index,
            &keys,
            &[(seed, path)],
            &[],
            not_checkpointing(),
        )
        .await;
        let content = index.snapshot().await.expect("the catalog snapshots");
        store_snapshot(&store, &ControlObjectName::index_snapshot(head), content).await;
    }
    commit(
        &store,
        &index,
        &keys,
        &[(3, "albums/t.jpg")],
        &[],
        not_checkpointing(),
    )
    .await;
    assert!(
        pieces_where(&names(&store).await, |_| true).is_empty(),
        "a Library checkpointed whole holds no piece"
    );

    let outcome = pruned(&store, &index, &keys).await;

    assert!(outcome.wrote_snapshot, "{outcome:?}");
    assert_eq!(
        spelled(&outcome.removed_snapshots),
        BTreeSet::from(["idx-1.cfrt".to_owned(), "idx-2.cfrt".to_owned()]),
    );
    let after = names(&store).await;
    assert!(
        !after.contains("idx-1.cfrt") && !after.contains("idx-2.cfrt"),
        "{after:?}"
    );
    assert_eq!(
        pieces_where(&after, |_| true),
        spelled(&listed_pieces(&store, generation(3)).await),
        "the manifest the prune wrote is what is left of the checkpoints",
    );
}

/// Runs a prune that has to be refused, and hands back why.
async fn refused(store: &dyn ObjectStore, index: &dyn Index, keys: &LibraryKeys) -> PruneRefusal {
    match prune_journal(PruneRequest::new(store, index, keys).with_policy(not_checkpointing()))
        .await
    {
        Err(PruneError::Refused(refusal)) => *refusal,
        other => panic!("expected the prune to be refused, got {other:?}"),
    }
}

// CK-5, FM-16: a checkpoint of the head another device wrote, whose manifest
// lists a piece Storage does not hold, one that does not open, and one whose
// content has another digest than its name, is not one a reader could take.
// The prune refuses, naming each piece, and removes nothing.
#[tokio::test]
async fn a_checkpoint_whose_pieces_are_not_all_there_and_intact_is_refused() {
    let keys = keys();
    let store = InMemoryStore::new(8);
    let index = InMemoryIndex::new();
    write_first_head(&store, keys.control(), &checkpointing(), None)
        .await
        .expect("creating a Library in an empty store must succeed")
        .expect("an empty store holds no head to find instead");
    commit(
        &store,
        &index,
        &keys,
        &[
            (1, "albums/a.jpg"),
            (2, "albums/m.jpg"),
            (3, "albums/t.jpg"),
        ],
        &[],
        checkpointing(),
    )
    .await;
    let Ok([other, mangled, lost]) =
        <[ControlObjectName; 3]>::try_from(listed_pieces(&store, generation(1)).await)
    else {
        panic!("one piece an Entry");
    };
    // The content of one piece, sealed under another's name: it opens, and
    // digests to something else than that name says.
    let key = PurposeKey::derive(&master_key(), Purpose::ControlIndexSnapshotPiece);
    let spelling = mangled.to_string();
    let bytes = store
        .get(&ObjectRef::new(&spelling), None)
        .await
        .expect("the piece is on Storage")
        .into_bytes()
        .await
        .expect("the piece reads");
    let decoded = decode_control_object(&bytes, &spelling, &key).expect("the piece opens");
    let resealed = encode_control_object(&ControlEncodeRequest::new(
        &other,
        ControlObjectKind::IndexSnapshotPiece,
        &key,
        &decoded.payload,
    ))
    .expect("sealing under a real key must succeed");
    put(&store, &other.to_string(), resealed.bytes()).await;
    put(&store, &spelling, b"no piece at all").await;
    store
        .purge(&ObjectRef::new(lost.to_string()))
        .await
        .expect("purging must succeed");
    let before = names(&store).await;

    let refusal = refused(&store, &index, &keys).await;
    // The message a person reads names both kinds of piece in one sentence.
    let message = refusal.to_string();
    assert!(
        message.starts_with("the checkpoint idx-1.cfrt lists pieces Storage does not hold ("),
        "{message}"
    );
    assert!(
        message.contains(") and pieces Storage holds that are not the ones it names ("),
        "{message}"
    );
    assert!(
        message.ends_with(
            "; the prune after the next sync, freeze or rename that commits a change writes a \
             checkpoint of its own"
        ),
        "{message}"
    );
    match refusal {
        PruneRefusal::PiecesUnusable {
            snapshot,
            missing,
            mismatching,
            disagreeing,
        } => {
            assert_eq!(snapshot.to_string(), "idx-1.cfrt");
            assert_eq!(spelled(&missing), spelled([&lost]));
            assert_eq!(
                spelled(mismatching.iter().map(|refused| &refused.piece)),
                spelled([&other, &mangled])
            );
            // Each keeps what it was refused for: the content under another
            // name digests to something else, and the other does not open.
            assert!(
                mismatching
                    .iter()
                    .all(|refused| matches!(refused.cause, CommitError::Format(_))),
                "{mismatching:?}"
            );
            assert!(disagreeing.is_none(), "{disagreeing:?}");
        }
        other => panic!("expected the pieces to be refused, got {other:?}"),
    }
    assert_eq!(names(&store).await, before, "nothing was removed");
    assert_eq!(checkpoint(&index).await.head_generation(), generation(1));
}

// CK-5: a piece an earlier checkpoint wrote, listed again by the checkpoint
// of the head, is held to the gate as one it wrote itself: that one missing
// is enough to refuse, and nothing goes.
#[tokio::test]
async fn one_missing_piece_is_enough_to_refuse() {
    let keys = keys();
    let store = InMemoryStore::new(8);
    let index = InMemoryIndex::new();
    several_checkpoints(&store, &index, &keys).await;
    commit(
        &store,
        &index,
        &keys,
        &[(5, "albums/q.jpg")],
        &[],
        checkpointing(),
    )
    .await;
    let resting = listed_pieces(&store, generation(4)).await;
    let lost = resting
        .iter()
        .find(|piece| piece.generation() < generation(4))
        .expect("the checkpoint lists a piece an earlier one wrote")
        .clone();
    store
        .purge(&ObjectRef::new(lost.to_string()))
        .await
        .expect("purging must succeed");
    let before = names(&store).await;

    match refused(&store, &index, &keys).await {
        PruneRefusal::PiecesUnusable {
            missing,
            mismatching,
            ..
        } => {
            assert_eq!(missing, vec![lost]);
            assert!(mismatching.is_empty(), "{mismatching:?}");
        }
        other => panic!("expected the pieces to be refused, got {other:?}"),
    }
    assert_eq!(names(&store).await, before, "nothing was removed");
}

// CK-6: an older checkpoint Storage will not trash is reported and the run
// goes on to the pieces; the next prune takes it.
#[tokio::test]
async fn an_older_checkpoint_storage_will_not_trash_is_left_for_the_next_prune() {
    let keys = keys();
    let inner = InMemoryStore::new(8);
    let index = InMemoryIndex::new();
    several_checkpoints(&inner, &index, &keys).await;
    let store = RefusingOne {
        inner: &inner,
        refused: "idx-1.cfrt".to_owned(),
    };

    let outcome = pruned(&store, &index, &keys).await;

    assert_eq!(
        spelled(&outcome.removed_snapshots),
        BTreeSet::from(["idx-2.cfrt".to_owned()])
    );
    assert_eq!(outcome.unremoved_snapshots.len(), 1, "{outcome:?}");
    assert_eq!(
        outcome.unremoved_snapshots[0].object.to_string(),
        "idx-1.cfrt"
    );
    assert!(!outcome.removed_pieces.is_empty(), "{outcome:?}");
    assert!(outcome.left_work(), "{outcome:?}");
    assert!(names(&inner).await.contains("idx-1.cfrt"));

    let again = pruned(&inner, &index, &keys).await;
    assert_eq!(
        spelled(&again.removed_snapshots),
        BTreeSet::from(["idx-1.cfrt".to_owned()])
    );
    assert!(!again.left_work(), "{again:?}");
}

/// The bytes stored under `name`, which has to be there.
async fn stored(store: &dyn ObjectStore, name: &str) -> Vec<u8> {
    store
        .get(&ObjectRef::new(name), None)
        .await
        .unwrap_or_else(|error| panic!("{name} is on Storage: {error}"))
        .into_bytes()
        .await
        .unwrap_or_else(|error| panic!("{name} reads: {error}"))
}

/// Seals `payload` as a control object of `kind` under `name`, with the key of
/// `purpose`, and stores it there in place of whatever was.
async fn seal(
    store: &dyn ObjectStore,
    name: &ControlObjectName,
    kind: ControlObjectKind,
    purpose: Purpose,
    payload: &coffret_format::ControlPayload,
) {
    let object = encode_control_object(&ControlEncodeRequest::new(
        name,
        kind,
        &PurposeKey::derive(&master_key(), purpose),
        payload,
    ))
    .expect("sealing under a real key must succeed");
    put(store, &name.to_string(), object.bytes()).await;
}

// CK-5, FM-16: pieces each on Storage and each the one named, that together
// make no Snapshot — two of them recording one Container differently — leave
// a manifest no reader takes. The prune refuses, saying why, and removes
// nothing.
#[tokio::test]
async fn pieces_that_together_make_no_snapshot_are_refused() {
    let keys = keys();
    let store = InMemoryStore::new(8);
    let index = InMemoryIndex::new();
    write_first_head(&store, keys.control(), &checkpointing(), None)
        .await
        .expect("creating a Library in an empty store must succeed")
        .expect("an empty store holds no head to find instead");
    // One Pack whose two Entries fall in two pieces, each of which lists it.
    put(&store, &container_id(1).object_name(), b"ciphertext").await;
    let batch = PreparedBatch::adding(vec![prepared(
        1,
        ContainerKind::Pack,
        &["albums/m.jpg", "albums/t.jpg"],
    )]);
    commit_batch(
        CommitRequest::new(&store, &index, keys.control(), batch).with_policy(checkpointing()),
    )
    .await
    .unwrap_or_else(|failure| panic!("an uncontested commit must succeed: {failure:?}"));

    let name = ControlObjectName::index_snapshot(generation(1));
    let spelling = name.to_string();
    let decoded = decode_control_object(
        &stored(&store, &spelling).await,
        &spelling,
        &PurposeKey::derive(&master_key(), Purpose::ControlIndexSnapshot),
    )
    .expect("the checkpoint opens");
    let Ok(DecodedCheckpoint::Manifest(manifest)) =
        decode_checkpoint(&decoded.payload, decoded.kind, generation(1))
    else {
        panic!("the checkpoint is a manifest");
    };
    let position = manifest.pieces().len() - 1;
    let last = &manifest.pieces()[position];
    let piece_spelling = last.object_name().to_string();
    let piece = decode_control_object(
        &stored(&store, &piece_spelling).await,
        &piece_spelling,
        &PurposeKey::derive(&master_key(), Purpose::ControlIndexSnapshotPiece),
    )
    .expect("the piece opens");
    let name_key = PurposeKey::derive(&master_key(), Purpose::IndexSnapshotPieceName);
    let (mut containers, entries) = decode_snapshot_piece(&piece.payload, &name_key, last, None)
        .expect("the piece holds its range")
        .into_parts();
    let [pack] = containers.as_mut_slice() else {
        panic!("the last piece lists the Pack alone");
    };
    // The same Container, recorded with a handle the other piece does not
    // give it: a piece of its own name and digest, which a manifest names.
    pack.object_ref = Some(ObjectRef::new("elsewhere".to_owned()));
    let payload = encode_snapshot_piece(
        &SnapshotPiece::new(containers, entries).expect("still a piece"),
        MasterKeyEpoch::FIRST,
    )
    .expect("a piece encodes");
    let digest = snapshot_piece_digest(&name_key, &payload).expect("a piece digests");
    let reference = PieceReference::new(
        last.first_path().clone(),
        generation(1),
        &digest,
        last.entry_count(),
    )
    .expect("a digest of 64 hex digits names a piece");
    seal(
        &store,
        reference.object_name(),
        ControlObjectKind::IndexSnapshotPiece,
        Purpose::ControlIndexSnapshotPiece,
        &payload,
    )
    .await;
    let mut pieces = manifest.pieces().to_vec();
    pieces[position] = reference;
    let resealed = IndexSnapshotManifest::new(manifest.checkpoint().clone(), pieces, None)
        .expect("the pieces are still in path order")
        .with_library_name(manifest.library_name().cloned());
    seal(
        &store,
        &name,
        ControlObjectKind::IndexSnapshot,
        Purpose::ControlIndexSnapshot,
        &encode_index_snapshot_manifest(&resealed).expect("a manifest encodes"),
    )
    .await;
    let before = names(&store).await;

    match refused(&store, &index, &keys).await {
        PruneRefusal::PiecesUnusable {
            snapshot,
            missing,
            mismatching,
            disagreeing,
        } => {
            assert_eq!(snapshot, name);
            assert!(missing.is_empty(), "{missing:?}");
            assert!(mismatching.is_empty(), "{mismatching:?}");
            assert!(
                matches!(
                    disagreeing,
                    Some(coffret_format::Error::PiecesDisagreeOnContainer { container_id })
                        if container_id == self::container_id(1)
                ),
                "{disagreeing:?}",
            );
        }
        other => panic!("expected the pieces to be refused, got {other:?}"),
    }
    assert_eq!(names(&store).await, before, "nothing was removed");
}
