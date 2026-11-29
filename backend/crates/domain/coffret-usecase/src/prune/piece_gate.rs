//! The pieces of the checkpoint a prune rests on, held to what a reader
//! adopting it would hold them to (spec: CK-5, CK-9, FM-16).

use coffret_format::{assemble_snapshot, IndexSnapshotManifest};
use coffret_model::{ControlObjectName, Redacted};
use tracing::{debug, warn};

use crate::commit::{read_piece, ControlKeys, PieceDefect, PieceListing};
use crate::object_store::ObjectStore;
use crate::prune::prune_error::PruneResult;
use crate::prune::prune_refusal::PruneRefusal;
use crate::prune::refused_piece::RefusedPiece;
use crate::retry::RetryPolicy;

/// Refuses the run unless every piece `manifest` lists is on Storage, is the
/// piece the manifest names, and the pieces together make one Snapshot
/// (spec: CK-5, FM-16).
///
/// Once the records are gone, the checkpoint is what a recovery starts from,
/// and a reader steps over a manifest whose pieces fail any of these
/// (spec: CK-9): resting on it would leave the Library no checkpoint a reader
/// could take. So the check is the reader's own — every piece fetched, opened
/// under the piece purpose key, held to its digest and its range, and the
/// pieces put together — and it reads every piece, collecting each one
/// missing or mismatching rather than stopping at the first, so that the
/// refusal names them all.
///
/// Whether a piece is on Storage is what `listed` says: the walk of the
/// pieces' own prefix, never of the Containers. Storage failing a read is a
/// failure of the run, not a refusal, as it is in the catch-up (spec: CK-9).
pub(super) async fn check_pieces(
    store: &dyn ObjectStore,
    retry: &RetryPolicy,
    keys: &ControlKeys,
    listed: &PieceListing,
    snapshot: &ControlObjectName,
    manifest: &IndexSnapshotManifest,
) -> PruneResult<()> {
    let mut read = Vec::with_capacity(manifest.pieces().len());
    let mut missing = Vec::new();
    let mut mismatching = Vec::new();
    let mut disagreeing = None;
    for position in 0..manifest.pieces().len() {
        match read_piece(store, retry, keys, listed, manifest, position).await? {
            Ok(piece) if missing.is_empty() && mismatching.is_empty() => read.push(piece),
            Ok(_) => {}
            Err(defect) => {
                read.clear();
                match defect {
                    PieceDefect::Missing { piece } => missing.push(piece),
                    PieceDefect::Refused { piece, cause } => {
                        debug!(
                            object = %piece,
                            reason = %cause.redacted(),
                            "a piece of the checkpoint is not the one its manifest names",
                        );
                        mismatching.push(RefusedPiece { piece, cause });
                    }
                    // `read_piece` never answers this, since only the pieces
                    // together can disagree; kept as the cause all the same.
                    PieceDefect::Disagreeing(cause) => disagreeing = Some(cause),
                }
            }
        }
    }
    if missing.is_empty() && mismatching.is_empty() && disagreeing.is_none() {
        match assemble_snapshot(manifest, read) {
            Ok(_) => return Ok(()),
            Err(cause) => disagreeing = Some(cause),
        }
    }
    warn!(
        object = %snapshot,
        missing = missing.len(),
        mismatching = mismatching.len(),
        disagreeing = disagreeing.is_some(),
        "the checkpoint's pieces do not make its Snapshot; pruning nothing",
    );
    Err(PruneRefusal::PiecesUnusable {
        snapshot: snapshot.clone(),
        missing,
        mismatching,
        disagreeing,
    }
    .into())
}
