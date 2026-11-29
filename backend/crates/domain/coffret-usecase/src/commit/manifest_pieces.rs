//! Reading the pieces an Index Snapshot manifest lists, and holding the two
//! forms of Snapshot to the one Keyring tuple this build's catalog keeps
//! (spec: FM-16).

use coffret_format::{
    assemble_snapshot, decode_snapshot_piece, IndexSnapshotManifest, IndexSnapshotPayload,
    SnapshotPiece,
};
use coffret_model::{IndexCheckpoint, LiveKeyringSegments, SnapshotContent};

use crate::commit::catch_up::skippable;
use crate::commit::commit_error::{CommitError, CommitResult};
use crate::commit::control_keys::ControlKeys;
use crate::commit::control_object;
use crate::commit::piece_defect::PieceDefect;
use crate::commit::piece_listing::PieceListing;
use crate::device_state::KeptPiece;
use crate::error::Error;
use crate::object_store::ObjectStore;
use crate::retry::RetryPolicy;

/// Reads every piece `manifest` lists and assembles them into the Snapshot
/// they hold (spec: FM-16).
///
/// One piece at a time: each is fetched, opened under the piece purpose key,
/// held to the digest and the range the manifest gives it, and kept decoded —
/// its bytes dropped — before the next is fetched, so what a read holds at
/// once is the catalog and one piece's bytes, never the encoded Library in one
/// buffer. A piece Storage lists more than once is read copy by copy until one
/// is valid (spec: FM-12).
///
/// Answers with the [`PieceDefect`] that makes the manifest no Snapshot rather
/// than failing: whether that steps the manifest over is the caller's. What
/// fails is what says nothing about the manifest — Storage having a bad
/// minute, or a length this build cannot address (spec: CK-9).
pub(crate) async fn read_pieces(
    store: &dyn ObjectStore,
    retry: &RetryPolicy,
    keys: &ControlKeys,
    pieces: &PieceListing,
    manifest: &IndexSnapshotManifest,
) -> CommitResult<Result<IndexSnapshotPayload<LiveKeyringSegments>, PieceDefect>> {
    let mut read = Vec::with_capacity(manifest.pieces().len());
    for position in 0..manifest.pieces().len() {
        match read_piece(store, retry, keys, pieces, manifest, position).await? {
            Ok(piece) => read.push(piece),
            Err(defect) => return Ok(Err(defect)),
        }
    }
    Ok(assemble_snapshot(manifest, read).map_err(PieceDefect::Disagreeing))
}

/// The pieces `manifest` lists, as this device keeps them (spec: FM-16).
pub(crate) fn kept_pieces(manifest: &IndexSnapshotManifest) -> Vec<KeptPiece> {
    manifest.pieces().iter().map(KeptPiece::listed).collect()
}

/// `content` with its live Keyring segments read as the one Keyring tuple
/// this build's catalog holds, or `None` where they are not one segment.
///
/// A whole Snapshot names one tuple, read as one segment (spec: FM-16), and so
/// does every manifest this build writes, because every record it commits
/// names one (spec: FM-15). A manifest of several live segments is one a
/// later build wrote, whose records this build does not read either.
pub(crate) fn whole_keyring(
    content: SnapshotContent<LiveKeyringSegments>,
) -> Option<SnapshotContent> {
    let [segment] = content.checkpoint().keyring().segments() else {
        return None;
    };
    let segment = segment.clone();
    Some(content.map_keyring(|_| segment))
}

/// Reads the piece at `position` of `manifest`'s list: fetched, opened under
/// the piece purpose key, and held to the digest and the range the manifest
/// gives it (spec: FM-16).
///
/// A piece Storage lists more than once is read copy by copy until one is
/// valid (spec: FM-12). Answers with the [`PieceDefect`] that makes this one
/// piece no piece of the manifest — never [`PieceDefect::Disagreeing`], which
/// only the pieces together can say — and fails only on what says nothing
/// about the piece, as [`read_pieces`] does.
///
/// # Panics
///
/// Where `position` is past the end of the manifest's list.
pub(crate) async fn read_piece(
    store: &dyn ObjectStore,
    retry: &RetryPolicy,
    keys: &ControlKeys,
    pieces: &PieceListing,
    manifest: &IndexSnapshotManifest,
    position: usize,
) -> CommitResult<Result<SnapshotPiece, PieceDefect>> {
    let reference = &manifest.pieces()[position];
    let name = reference.object_name();
    let mut refused = None;
    for object in pieces.copies(name) {
        let opened = control_object::read(store, retry, keys, name, object)
            .await
            .and_then(|decoded| {
                Ok(decode_snapshot_piece(
                    &decoded.payload,
                    keys.piece_name(),
                    reference,
                    manifest.range_end(position),
                )?)
            });
        match opened {
            Ok(opened) => return Ok(Ok(opened)),
            // Listed a moment ago and gone now.
            Err(CommitError::Storage(Error::NotFound { .. })) => {}
            Err(error) if skippable(&error) => refused = Some(error),
            Err(error) => return Err(error),
        }
    }
    Ok(Err(match refused {
        Some(cause) => PieceDefect::Refused {
            piece: name.clone(),
            cause,
        },
        None => PieceDefect::Missing {
            piece: name.clone(),
        },
    }))
}

/// [`whole_keyring`], for a checkpoint read without its catalog.
pub(crate) fn whole_keyring_checkpoint(
    checkpoint: &IndexCheckpoint<LiveKeyringSegments>,
) -> Option<IndexCheckpoint> {
    let [segment] = checkpoint.keyring().segments() else {
        return None;
    };
    let segment = segment.clone();
    Some(checkpoint.clone().map_keyring(|_| segment))
}
