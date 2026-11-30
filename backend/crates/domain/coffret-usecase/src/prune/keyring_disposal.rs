//! Trashing the Keyring generations superseded by the live segments of the
//! Snapshot a prune rested on (spec: KL-18).

use std::collections::BTreeSet;

use coffret_model::{Generation, LiveKeyringSegments, MasterKeyEpoch, Redacted};
use tracing::{debug, warn};

use crate::commit::{CommitPolicy, ControlListing};
use crate::object_store::ObjectStore;
use crate::prune::prune_outcome::PruneOutcome;
use crate::prune::trash_copies::trash_copies;
use crate::prune::unremoved_replica::UnremovedReplica;

/// The Keyring generations of the current epoch a later one superseded
/// (spec: KL-10, KL-18): every generation up to the newest live segment the
/// Snapshot records, other than the live segments themselves.
///
/// The live segments are the head's, since the gate has just shown the
/// Snapshot records them (spec: CK-5), so no replica of a live segment is ever
/// disposed of. Every other generation up to the newest live one is
/// superseded: the live segments, each complete, are the key table
/// (spec: KL-2, KL-3, KL-20). That covers the generations below the oldest
/// live segment and the segments a record removed between and above the live
/// ones alike — a record removes only live segments, and every one it removes
/// stays removed (spec: FM-15, KL-20).
///
/// Nothing past the newest live segment goes, whatever the head's generation:
/// no later record commits a Keyring generation at or below it, so a set past
/// it may be a candidate another commit is writing, and stays (spec: FM-13,
/// FM-15, KL-18).
///
/// Only in the first epoch. A generation's number determines its epoch and
/// never restarts (spec: KL-10), so in the first epoch every older generation
/// is the epoch's own; past a rotation the older numbers include the previous
/// epochs' generations, whose replicas no name tells apart from the current
/// epoch's, and rotation — which deletes those outright (spec: MR-3) — is not
/// implemented. A Library past its first epoch keeps every generation.
///
/// Every set listed under a superseded number goes, whatever its digest: a
/// candidate that lost its commit slot at that number is no more reachable
/// than the committed set beside it, and which digest the records committed is
/// nothing the names say (spec: KL-14).
pub(super) struct Superseded {
    /// The newest live segment's generation: nothing past it goes.
    newest_live: Generation,
    /// Every live segment's generation: none of them goes.
    live: BTreeSet<Generation>,
}

impl Superseded {
    /// The superseded generations of a Snapshot recording `live` in `epoch`,
    /// or `None` where the run cannot tell which older generations are the
    /// epoch's own.
    pub(super) fn of(epoch: MasterKeyEpoch, live: &LiveKeyringSegments) -> Option<Self> {
        if epoch != MasterKeyEpoch::FIRST {
            return None;
        }
        let newest_live = live.newest()?;
        Some(Self {
            newest_live,
            live: live
                .segments()
                .iter()
                .map(|segment| segment.generation())
                .collect(),
        })
    }

    /// Whether `generation` is superseded.
    fn contains(&self, generation: Generation) -> bool {
        generation <= self.newest_live && !self.live.contains(&generation)
    }
}

/// Trashes every replica of every superseded Keyring generation
/// (spec: KL-18).
///
/// Trash and not purge, for the reason a record is trashed: only a Master Key
/// rotation deletes Keyring replicas irreversibly (spec: MR-3). A replica that
/// will not go is reported and the run goes on to the next.
pub(super) async fn dispose_of_superseded(
    store: &dyn ObjectStore,
    policy: &CommitPolicy,
    listing: &ControlListing,
    superseded: &Superseded,
    outcome: &mut PruneOutcome,
) {
    for (replica, copies) in listing.keyring_replicas() {
        if !superseded.contains(replica.generation()) {
            continue;
        }
        match trash_copies(store, policy, copies).await {
            Ok(true) => outcome.removed_replicas.push(replica.clone()),
            Ok(false) => debug!(
                object = %replica,
                "a superseded Keyring replica was already gone",
            ),
            Err(cause) => {
                warn!(
                    object = %replica,
                    reason = %cause.redacted(),
                    "a superseded Keyring replica was not trashed; the next prune takes it",
                );
                outcome.unremoved_replicas.push(UnremovedReplica {
                    replica: replica.clone(),
                    cause,
                });
            }
        }
    }
}
