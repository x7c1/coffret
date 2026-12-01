use std::collections::BTreeSet;
use std::sync::Arc;

use coffret_format::SnapshotPiece;
use coffret_model::{EntryLocation, EntryPath};

use super::{Cutter, NextPiece, NextPieces, PiecePolicy};
use crate::device_state::{KeptPiece, KeptPieces};
use crate::index::Index;
use crate::index_error::{IndexError, IndexResult};

/// The pieces `index`'s catalog is cut into by `policy`: each kept piece whose
/// range is unchanged as it is, and every changed range cut afresh
/// (spec: FM-16).
///
/// The list is the one cutting the whole catalog from scratch by `policy`
/// gives, where the kept list was itself cut by `policy`: a range is recut from
/// the start of its piece, which is where a cut from scratch starts a piece
/// too, and the recut runs on into the ranges after it until it ends a piece
/// exactly where a kept, unchanged piece starts. Only the changed ranges, and
/// the ones a recut runs on into, are read. Where the device keeps no list,
/// every range is changed and the whole catalog is cut.
///
/// The marks are not cleared: that is the checkpoint's, once the manifest of
/// the pieces is written ([`Index::keep_pieces`]).
///
/// Answers `None` where the catalog moved while it was read — another process
/// replayed or restored between two of the reads — since the pieces would then
/// mix two committed states; read again.
///
/// # Errors
///
/// [`IndexError::NoCheckpoint`] on an Index that stands at no committed state,
/// and whatever the Index answers its reads with.
pub async fn recut(index: &dyn Index, policy: PiecePolicy) -> IndexResult<Option<NextPieces>> {
    recut_also_changed(index, policy, &BTreeSet::new()).await
}

/// [`recut`], with the ranges of the kept pieces that start at `also_changed`
/// recut as though the catalog had marked them (spec: FM-16, CK-8).
///
/// For a checkpoint that finds a kept piece gone from Storage and cannot
/// reproduce it from the catalog exactly: its range is then cut afresh, as a
/// changed one is, rather than listed under a name nothing stands at.
///
/// # Errors
///
/// As [`recut`].
pub async fn recut_also_changed(
    index: &dyn Index,
    policy: PiecePolicy,
    also_changed: &BTreeSet<EntryPath>,
) -> IndexResult<Option<NextPieces>> {
    let Some(checkpoint) = index.checkpoint().await? else {
        return Err(IndexError::NoCheckpoint);
    };
    let outcome = cut_the_changed_ranges(index, policy, also_changed).await;
    // A read that failed because the catalog moved under it — a Container
    // gone between reading its Entries and reading it — is the same answer as
    // one that went through over two committed states.
    if index.checkpoint().await?.as_ref() != Some(&checkpoint) {
        return Ok(None);
    }
    Ok(Some(NextPieces {
        checkpoint,
        pieces: outcome?,
    }))
}

/// The pieces of [`recut`], read without regard to whether the catalog
/// moved meanwhile.
async fn cut_the_changed_ranges(
    index: &dyn Index,
    policy: PiecePolicy,
    also_changed: &BTreeSet<EntryPath>,
) -> IndexResult<Vec<NextPiece>> {
    let kept = index.kept_pieces().await?;
    let (kept, changed): (&[KeptPiece], _) = match &kept {
        Some(KeptPieces { list, changed }) => (list.pieces(), Some(changed)),
        None => (&[], None),
    };
    let is_changed = |piece: &KeptPiece| {
        also_changed.contains(piece.first_path())
            || changed.is_none_or(|marks| marks.contains(piece.first_path()))
    };

    let mut next = Vec::with_capacity(kept.len());
    let mut cutter = Cutter::new(policy);
    for (position, piece) in kept.iter().enumerate() {
        if cutter.is_idle() && !is_changed(piece) {
            next.push(NextPiece::Kept(piece.clone()));
            continue;
        }
        // The first range takes in whatever sorts before its first path, and
        // the last whatever sorts after it.
        let from = (position > 0).then(|| piece.first_path());
        let before = kept.get(position + 1).map(KeptPiece::first_path);
        for entry in index.entries_between(from, before).await? {
            if let Some(entries) = cutter.push(entry, EntryLocation::path) {
                next.push(NextPiece::Cut(piece_of(index, entries).await?));
            }
        }
    }
    // A list of no pieces has no ranges, so nothing of the catalog is in one.
    if kept.is_empty() {
        for entry in index.entries_between(None, None).await? {
            if let Some(entries) = cutter.push(entry, EntryLocation::path) {
                next.push(NextPiece::Cut(piece_of(index, entries).await?));
            }
        }
    }
    if let Some(entries) = cutter.finish() {
        next.push(NextPiece::Cut(piece_of(index, entries).await?));
    }
    Ok(next)
}

/// The piece `entries` make, with the Containers they belong to.
async fn piece_of(index: &dyn Index, entries: Vec<EntryLocation>) -> IndexResult<SnapshotPiece> {
    const OPERATION: &str = "cutting the catalog into Index Snapshot pieces";
    let ids: BTreeSet<_> = entries.iter().map(|entry| entry.container_id).collect();
    let containers = index.containers_among(&ids).await?;
    SnapshotPiece::new(containers, entries).map_err(|cause| IndexError::UnreadableCatalog {
        operation: OPERATION,
        cause: Arc::new(cause),
    })
}
