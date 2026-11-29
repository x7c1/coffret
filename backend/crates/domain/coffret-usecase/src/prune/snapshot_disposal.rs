//! Trashing the ordinary Index Snapshots older than the one a prune rested on,
//! and the pieces that one does not list (spec: CK-6, FM-12, FM-16).

use std::collections::BTreeSet;
use std::slice;

use coffret_format::IndexSnapshotManifest;
use coffret_model::{ControlObjectName, Generation, Redacted};
use tracing::{debug, warn};

use crate::commit::{CommitPolicy, ControlListing, PieceListing};
use crate::object_store::ObjectStore;
use crate::prune::prune_outcome::PruneOutcome;
use crate::prune::trash_copies::trash_copies;
use crate::prune::unremoved_snapshot_object::UnremovedSnapshotObject;

/// Trashes every ordinary Snapshot the listing names for a head older than
/// `head`, the one the run rested on (spec: CK-6).
///
/// Either form goes, a manifest or a whole Snapshot an earlier build wrote:
/// the Snapshot of `head` has passed the gate (spec: CK-5), is newer than any
/// of them, and is the starting point every catch-up takes (spec: CK-9), so
/// none of them is a checkpoint a reader would use again. Only `idx-` names
/// are looked at. An activation Snapshot stands in the head chain under a
/// `head-` name, is no Journal record, and stays (spec: CK-4, CK-6).
///
/// Trash and not purge, for the reason a record is trashed. One already gone
/// is where the run was taking it — another device pruned first — and one
/// Storage will not trash is reported and left for the next prune.
pub(super) async fn dispose_of_older_snapshots(
    store: &dyn ObjectStore,
    policy: &CommitPolicy,
    listing: &ControlListing,
    head: Generation,
    outcome: &mut PruneOutcome,
) {
    for generation in listing.snapshots().filter(|generation| *generation < head) {
        let name = ControlObjectName::index_snapshot(generation);
        let Some(object) = listing.handle(&name.to_string()) else {
            continue;
        };
        match trash_copies(store, policy, slice::from_ref(object)).await {
            Ok(true) => outcome.removed_snapshots.push(name),
            Ok(false) => debug!(object = %name, "an older Snapshot was already gone"),
            Err(cause) => {
                warn!(
                    object = %name,
                    reason = %cause.redacted(),
                    "an older Snapshot was not trashed; the next prune takes it",
                );
                outcome.unremoved_snapshots.push(UnremovedSnapshotObject {
                    object: name,
                    cause,
                });
            }
        }
    }
}

/// Trashes every piece `listed` holds of a generation at or below `head` that
/// `resting` — the manifest the run rested on, or none where it rested on a
/// whole Snapshot — does not list (spec: CK-6, FM-12).
///
/// A piece's generation is that of the checkpoint that first wrote it
/// (spec: FM-12), and the only manifests at or below `head` left beside
/// `resting` are older ones the run could not trash, which no catch-up takes
/// (spec: CK-9), so such a piece is listed by nothing a reader takes. A piece
/// of a later generation is left alone: a device checkpointing a head past
/// this run's may have written it and be about to create the manifest that
/// lists it (spec: CK-8, FM-16).
///
/// Every object under a piece's name goes, because on a Storage whose names
/// are not unique a name can carry several (spec: FM-12), and a copy left
/// behind is a piece left behind. One already gone, and one Storage will not
/// trash, are treated as an older Snapshot is.
pub(super) async fn dispose_of_unused_pieces(
    store: &dyn ObjectStore,
    policy: &CommitPolicy,
    listed: &PieceListing,
    head: Generation,
    resting: Option<&IndexSnapshotManifest>,
    outcome: &mut PruneOutcome,
) {
    let kept: BTreeSet<String> = resting
        .map(|manifest| {
            manifest
                .pieces()
                .iter()
                .map(|reference| reference.object_name().to_string())
                .collect()
        })
        .unwrap_or_default();
    for (piece, copies) in listed.pieces() {
        if piece.generation() > head || kept.contains(&piece.to_string()) {
            continue;
        }
        match trash_copies(store, policy, copies).await {
            Ok(true) => outcome.removed_pieces.push(piece.clone()),
            Ok(false) => debug!(object = %piece, "an unused piece was already gone"),
            Err(cause) => {
                warn!(
                    object = %piece,
                    reason = %cause.redacted(),
                    "an unused piece was not trashed; the next prune takes it",
                );
                outcome.unremoved_pieces.push(UnremovedSnapshotObject {
                    object: piece.clone(),
                    cause,
                });
            }
        }
    }
}
