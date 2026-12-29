//! Reading the pieces an Index Snapshot manifest lists (spec: FM-16).

use coffret_format::{
    assemble_snapshot, decode_snapshot_piece, IndexSnapshotManifest, IndexSnapshotPayload,
    SnapshotPiece,
};

use futures_util::stream::{self, StreamExt};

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
/// [`READ_AT_ONCE`](control_object::READ_AT_ONCE) pieces at a time: each is
/// fetched, opened under the piece purpose key, held to the digest and the range
/// the manifest gives it, and kept decoded, its bytes dropped. So what a read
/// holds at once is the catalog and that many pieces' bytes, never the encoded
/// Library in one buffer. They are taken in the manifest's order, whichever
/// arrives first, and `read_one` is called for each as it is. A piece Storage lists more than once is read copy by copy until one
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
    mut read_one: impl FnMut() + Send,
) -> CommitResult<Result<IndexSnapshotPayload, PieceDefect>> {
    let mut read = Vec::with_capacity(manifest.pieces().len());
    let reads: Vec<_> = (0..manifest.pieces().len())
        .map(|position| read_piece(store, retry, keys, pieces, manifest, position))
        .collect();
    let mut coming = stream::iter(reads).buffered(control_object::READ_AT_ONCE);
    while let Some(piece) = coming.next().await {
        match piece? {
            Ok(piece) => {
                read.push(piece);
                read_one();
            }
            Err(defect) => return Ok(Err(defect)),
        }
    }
    Ok(assemble_snapshot(manifest, read).map_err(PieceDefect::Disagreeing))
}

/// The pieces `manifest` lists, as this device keeps them (spec: FM-16).
pub(crate) fn kept_pieces(manifest: &IndexSnapshotManifest) -> Vec<KeptPiece> {
    manifest.pieces().iter().map(KeptPiece::listed).collect()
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
