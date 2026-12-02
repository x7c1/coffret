//! Making the checkpoint a catch-up's walk found its starting point
//! (spec: CK-9, FM-16).

use coffret_model::{ControlObjectName, Generation, SnapshotContent};
use tracing::debug;

use crate::commit::commit_error::CommitResult;
use crate::device_state::{KeptPiece, KeptPieceList};
use crate::index::Index;

/// A checkpoint the walk can start from, and what this device keeps of the
/// pieces it is made of (spec: CK-9, FM-16).
pub(super) struct Adoptable {
    /// The name it stands under, which the catalog records as where it was
    /// adopted from.
    pub(super) object: ControlObjectName,
    /// The Library-wide content.
    pub(super) content: SnapshotContent,
    /// The pieces its manifest lists.
    pub(super) pieces: Vec<KeptPiece>,
}

/// Makes one checkpoint this catalog's starting point (spec: CK-9).
///
/// The content replaces the catalog, and the pieces this device keeps are the
/// ones the checkpoint is made of: its manifest's, with no range marked
/// changed, so that the next checkpoint lists them again rather than writing
/// them (spec: FM-16).
///
/// The two are two Index operations, and a stop between them is safe: it
/// leaves the list kept before with the restore's ranges marked changed,
/// which still says what the next checkpoint has to write. Another process
/// carrying the catalog past this checkpoint in between makes the list
/// refused rather than kept, which is safe for the same reason.
pub(super) async fn adopt(
    index: &dyn Index,
    generation: Generation,
    adoptable: Adoptable,
) -> CommitResult<()> {
    // Which checkpoint this catalog came from is its own provenance and no
    // part of what a Snapshot carries, so it is stamped on here rather than
    // read out of the payload (spec: CK-7, CK-9).
    index
        .restore(adoptable.content.adopted_from_object(adoptable.object))
        .await?;
    let list = KeptPieceList::new(generation, adoptable.pieces)
        .expect("a manifest lists its pieces in path order, none later than itself");
    if !index.keep_pieces(list).await? {
        debug!(
            generation = generation.get(),
            "the catalog moved past the adopted checkpoint before its pieces were kept",
        );
    }
    Ok(())
}
