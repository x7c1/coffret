//! Writing the pieces of the Index Snapshot a checkpoint is about to name, and
//! the manifest that names them (spec: FM-16, CK-8, CK-10).

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU64;

use coffret_format::{
    encode_control_object, encode_snapshot_piece, snapshot_piece_digest, ControlEncodeRequest,
    ControlPayload, IndexSnapshotManifest, SnapshotPiece,
};
use coffret_model::{
    ControlObjectKind, ControlObjectName, EntryPath, Generation, IndexCheckpoint, JournalRecord,
};
use tracing::debug;

use crate::byte_stream::ByteStream;
use crate::commit::commit_error::{CommitError, CommitResult};
use crate::commit::commit_policy::CommitPolicy;
use crate::commit::control_keys::ControlKeys;
use crate::commit::piece_listing::PieceListing;
use crate::device_state::{KeptPiece, KeptPieces};
use crate::index::Index;
use crate::index_error::IndexError;
use crate::object_store::ObjectStore;
use crate::snapshot_pieces::{recut_also_changed, NextPiece, NextPieces};

/// How many times the catalog is read afresh when another process moves it
/// while the pieces are being cut (spec: CK-13).
///
/// Past the last attempt the checkpoint is given up, which leaves the commit
/// valid: the next qualifying moment writes one (spec: CK-8).
const CUT_ATTEMPTS: u32 = 3;

/// The manifest of one head, its pieces already on Storage (spec: FM-16).
pub(super) struct WrittenPieces {
    /// What the conditional create at the head's snapshot slot is to hold.
    pub(super) manifest: IndexSnapshotManifest,
    /// The pieces it lists, as this device keeps them once the manifest
    /// stands (spec: FM-16).
    pub(super) pieces: Vec<KeptPiece>,
    /// The checkpoint it stands at, with the live Keyring segments the catalog
    /// keeps.
    pub(super) checkpoint: IndexCheckpoint,
}

/// Puts on Storage every piece the manifest of `record`'s head will list that
/// Storage does not hold already, and answers with that manifest
/// (spec: CK-8, FM-16).
///
/// The catalog is cut by the policy's boundary rule, recutting only the ranges
/// it has marked changed since the pieces this device keeps
/// ([`recut_also_changed`]). Then, piece by piece:
///
/// - a piece cut afresh is named by its content: the digest of its payload
///   under the piece-name key, and the generation of this head — or, where a
///   piece this device keeps holds the very same content, that piece's name,
///   so that a content already named is not written under a second name
///   (spec: FM-12). It is written by the unconditional write unless
///   `listed` already holds it: a second object under a name that fixes its
///   content is harmless;
/// - a kept piece whose range is unchanged is listed again as it is. Where
///   `listed` does not hold it, it is rewritten under the same name from the
///   catalog — the range it held is derivable from the catalog as long as
///   nothing in it changed — but only where the catalog reproduces it exactly:
///   a range the catalog no longer holds as the piece did is recut as a
///   changed one instead, and the piece is never written under its name with
///   other content.
///
/// Nothing here creates the manifest: that is the checkpoint's conditional
/// create, which comes after every piece it names is on Storage (spec: FM-16,
/// CK-10). A write that fails stops here, leaving the commit valid and the
/// marks in place, so the next qualifying moment writes them (spec: CK-8).
///
/// The Index has to stand at `record`'s head. Where another process has
/// carried it past, this head cannot be checkpointed from it, which is
/// reported as the head being one the catalog already stands past
/// ([`IndexError::AlreadyApplied`]).
pub(super) async fn write_pieces(
    store: &dyn ObjectStore,
    index: &dyn Index,
    keys: &ControlKeys,
    policy: &CommitPolicy,
    record: &JournalRecord,
    listed: &mut PieceListing,
) -> CommitResult<WrittenPieces> {
    // The pieces this device kept, by digest, for a cut piece holding the
    // same content as one of them to take its name.
    let kept_by_digest: BTreeMap<String, KeptPiece> = match index.kept_pieces().await? {
        Some(KeptPieces { list, .. }) => list
            .pieces()
            .iter()
            .map(|piece| (piece.digest().to_owned(), piece.clone()))
            .collect(),
        None => BTreeMap::new(),
    };
    let mut unreproducible = BTreeSet::new();
    'cut: loop {
        let next = cut(index, policy, record, &unreproducible).await?;
        let library_name = index.library_name().await?;
        let mut pieces = Vec::with_capacity(next.pieces.len());
        let mut written = 0usize;
        for (position, piece) in next.pieces.iter().enumerate() {
            match piece {
                NextPiece::Kept(kept) => {
                    if !listed.holds(kept.object_name()) {
                        let before = next.pieces.get(position + 1).map(NextPiece::first_path);
                        let Some(payload) = reproduce(index, keys, kept, before).await? else {
                            debug!(
                                piece = %kept.object_name(),
                                "a kept piece is gone from Storage and the catalog no longer \
                                 holds its range as it did; recutting the range",
                            );
                            unreproducible.insert(kept.first_path().clone());
                            continue 'cut;
                        };
                        put_piece(store, keys, policy, listed, kept.object_name(), &payload)
                            .await?;
                        written += 1;
                    }
                    pieces.push(kept.clone());
                }
                NextPiece::Cut(cut) => {
                    let payload = encode_snapshot_piece(cut, keys.master_key_epoch())?;
                    let digest = snapshot_piece_digest(keys.piece_name(), &payload)?;
                    let kept = match kept_by_digest.get(&digest) {
                        Some(same) => same.clone(),
                        None => new_piece(cut, record.generation(), &digest)?,
                    };
                    if !listed.holds(kept.object_name()) {
                        put_piece(store, keys, policy, listed, kept.object_name(), &payload)
                            .await?;
                        written += 1;
                    }
                    pieces.push(kept);
                }
            }
        }
        // Every read above is of one committed state, or the manifest would
        // list pieces of two (spec: CK-1).
        let stands_at = index.checkpoint().await?;
        if stands_at.as_ref() != Some(&next.checkpoint) {
            return Err(moved_past(record, stands_at.as_ref()));
        }

        debug!(
            pieces = pieces.len(),
            written,
            generation = record.generation().get(),
            "the pieces of this head's Index Snapshot are on Storage",
        );
        let checkpoint = next.checkpoint;
        let manifest = IndexSnapshotManifest::new(
            checkpoint.clone(),
            pieces.iter().map(KeptPiece::reference).collect(),
            None,
        )?
        .with_library_name(library_name);
        return Ok(WrittenPieces {
            manifest,
            pieces,
            checkpoint,
        });
    }
}

/// The catalog's pieces at `record`'s head, the ranges starting at
/// `also_changed` recut as changed ones.
async fn cut(
    index: &dyn Index,
    policy: &CommitPolicy,
    record: &JournalRecord,
    also_changed: &BTreeSet<EntryPath>,
) -> CommitResult<NextPieces> {
    for _ in 0..CUT_ATTEMPTS {
        match recut_also_changed(index, policy.pieces, also_changed).await? {
            Some(next) if next.checkpoint.head_generation() == record.generation() => {
                return Ok(next)
            }
            Some(next) => return Err(moved_past(record, Some(&next.checkpoint))),
            // The catalog moved while it was read: read it again.
            None => debug!("the catalog moved while it was cut into pieces; cutting it again"),
        }
    }
    Err(moved_past(record, index.checkpoint().await?.as_ref()))
}

/// What a checkpoint of `record`'s head is refused with where the catalog no
/// longer stands there.
///
/// Crate-visible, since `prune` reads the live Keyring segments of the head it
/// checkpointed off the same catalog, and is refused the same way where that
/// catalog moved on.
pub(crate) fn moved_past(
    record: &JournalRecord,
    stands_at: Option<&IndexCheckpoint>,
) -> CommitError {
    match stands_at {
        Some(stands_at) => CommitError::Index(IndexError::AlreadyApplied {
            generation: record.generation(),
            checkpoint: stands_at.head_generation(),
        }),
        None => CommitError::Index(IndexError::NoCheckpoint),
    }
}

/// The piece `cut` makes, named for the checkpoint at `generation` and its
/// content's `digest` (spec: FM-12).
fn new_piece(cut: &SnapshotPiece, generation: Generation, digest: &str) -> CommitResult<KeptPiece> {
    let first = cut
        .entries()
        .first()
        .expect("a piece holds at least one Entry");
    let count =
        NonZeroU64::new(cut.entries().len() as u64).expect("a piece holds at least one Entry");
    KeptPiece::new(first.path().clone(), generation, digest, count)
        .map_err(|cause| CommitError::UnwritableControlValue { cause })
}

/// The payload of `kept` as the catalog holds its range now, from its first
/// path up to `before`, where that is exactly the piece it names: the same
/// Entries, and content of the same digest. `None` where the catalog holds the
/// range otherwise.
async fn reproduce(
    index: &dyn Index,
    keys: &ControlKeys,
    kept: &KeptPiece,
    before: Option<&EntryPath>,
) -> CommitResult<Option<ControlPayload>> {
    let entries = index
        .entries_between(Some(kept.first_path()), before)
        .await?;
    if entries.len() as u64 != kept.entry_count().get()
        || entries.first().map(|entry| entry.path()) != Some(kept.first_path())
    {
        return Ok(None);
    }
    let ids = entries.iter().map(|entry| entry.container_id).collect();
    let containers = index.containers_among(&ids).await?;
    let Ok(piece) = SnapshotPiece::new(containers, entries) else {
        return Ok(None);
    };
    let payload = encode_snapshot_piece(&piece, keys.master_key_epoch())?;
    let digest = snapshot_piece_digest(keys.piece_name(), &payload)?;
    Ok((digest == kept.digest()).then_some(payload))
}

/// Writes one piece under `name`, by the unconditional write (spec: FM-16).
///
/// A piece's name fixes its content, so two writers putting one piece leave
/// two copies of one object, either of which is the piece (spec: FM-12): there
/// is no race to lose.
async fn put_piece(
    store: &dyn ObjectStore,
    keys: &ControlKeys,
    policy: &CommitPolicy,
    listed: &mut PieceListing,
    name: &ControlObjectName,
    payload: &ControlPayload,
) -> CommitResult<()> {
    let object = encode_control_object(&ControlEncodeRequest::new(
        name,
        ControlObjectKind::IndexSnapshotPiece,
        keys.of_kind(ControlObjectKind::IndexSnapshotPiece),
        payload,
    ))?;
    let spelling = name.to_string();
    let uploaded = policy
        .retry
        .run("put", || {
            store.put(&spelling, ByteStream::from(object.bytes().to_vec()))
        })
        .await?;
    debug!(piece = %spelling, "wrote a piece of this head's Index Snapshot");
    listed.note_written(name, uploaded.object_ref);
    Ok(())
}
