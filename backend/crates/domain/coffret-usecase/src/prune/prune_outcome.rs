use coffret_model::{ControlObjectName, Generation};

use crate::prune::unremoved_record::UnremovedRecord;
use crate::prune::unremoved_replica::UnremovedReplica;
use crate::prune::unremoved_snapshot_object::UnremovedSnapshotObject;

/// What a prune did.
///
/// What it rested on, and what it removed: Journal records, the replicas of
/// the Keyring generations the Snapshot's live segments superseded, the
/// ordinary Snapshots older than it, and the pieces it does not list. A run
/// that removed nothing — the Library's Journal holds only its head, or a
/// prune a moment earlier took the rest — is an ordinary success, and every
/// list of what it removed is empty.
#[derive(Debug)]
pub struct PruneOutcome {
    /// The head the run caught up to, which it kept: the current head is never
    /// eligible (spec: CK-4).
    pub head: Generation,
    /// The ordinary Index Snapshot of that head the run rested on: `idx-<head>`
    /// (spec: CK-10).
    pub snapshot: ControlObjectName,
    /// Whether this run wrote that Snapshot, rather than finding the one
    /// another run had written (spec: CK-8, CK-11).
    pub wrote_snapshot: bool,
    /// The last Journal generation the Snapshot applies, at or before which
    /// records were eligible (spec: CK-1, CK-4).
    pub covered_through: Generation,
    /// The generations of the records this run moved to the trash, oldest
    /// first (spec: CK-6).
    pub removed: Vec<Generation>,
    /// The eligible generations whose records were already gone when the run
    /// came to them: another device pruned them first.
    pub already_gone: Vec<Generation>,
    /// The eligible head positions holding something other than a Journal
    /// record — an activation Snapshot — which the run kept (spec: CK-6).
    pub kept: Vec<Generation>,
    /// The records it could not remove, each with its reason.
    ///
    /// Those it did remove stay removed, and the next prune takes these.
    pub unremoved: Vec<UnremovedRecord>,
    /// The replicas of superseded Keyring generations this run moved to the
    /// trash, in name order: every one of a generation up to the newest live
    /// segment the Snapshot records, other than the live segments themselves
    /// (spec: KL-18).
    ///
    /// Empty where any eligible record was left in place, since a generation
    /// goes only after the records that selected it.
    pub removed_replicas: Vec<ControlObjectName>,
    /// The replicas of superseded generations it could not trash, each with its
    /// reason.
    ///
    /// Those it did trash stay trashed, and the next prune takes these.
    pub unremoved_replicas: Vec<UnremovedReplica>,
    /// The ordinary Index Snapshots older than the one the run rested on that
    /// it moved to the trash, oldest first (spec: CK-6). Either form: a
    /// manifest, or a whole Snapshot an earlier build wrote.
    pub removed_snapshots: Vec<ControlObjectName>,
    /// The older Snapshots it could not trash, each with its reason.
    pub unremoved_snapshots: Vec<UnremovedSnapshotObject>,
    /// The pieces this run moved to the trash, in name order: every one of a
    /// generation at or below the head that the Snapshot it rested on does not
    /// list (spec: CK-6, FM-12).
    pub removed_pieces: Vec<ControlObjectName>,
    /// The pieces it could not trash, each with its reason.
    pub unremoved_pieces: Vec<UnremovedSnapshotObject>,
}

impl PruneOutcome {
    /// Whether the run left in place something it was taking to the trash: a
    /// record, a Keyring replica, an older Snapshot or a piece. The next prune
    /// takes it.
    pub fn left_work(&self) -> bool {
        !(self.unremoved.is_empty()
            && self.unremoved_replicas.is_empty()
            && self.unremoved_snapshots.is_empty()
            && self.unremoved_pieces.is_empty())
    }

    /// The oldest and the newest generation the run removed, or `None` where
    /// it removed nothing.
    ///
    /// A range in the sense a person reads it, not a promise that every
    /// generation between the two was removed by this run: one another device
    /// took first, or one Storage would not trash, can stand inside it.
    pub fn removed_range(&self) -> Option<(Generation, Generation)> {
        Some((*self.removed.first()?, *self.removed.last()?))
    }
}
