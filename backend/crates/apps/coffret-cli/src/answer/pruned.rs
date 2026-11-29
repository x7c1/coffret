//! What `prune` answers with.

use serde::Serialize;

use coffret_device::PruneOutcome;

/// What `prune` did.
///
/// Generations rather than object names for records: the names follow from
/// them (`head-<n>`, `idx-<n>`), and a script comparing two runs compares
/// numbers. A Keyring replica, an older checkpoint or a piece left in place is
/// named in full: a replica's or a piece's generation alone does not say which
/// object it is, and the three are named alike.
#[derive(Serialize)]
pub struct Pruned {
    head: u64,
    snapshot: String,
    wrote_snapshot: bool,
    removed: usize,
    oldest_removed: Option<u64>,
    newest_removed: Option<u64>,
    unremoved: Vec<u64>,
    removed_replicas: usize,
    unremoved_replicas: Vec<String>,
    removed_snapshots: usize,
    unremoved_snapshots: Vec<String>,
    removed_pieces: usize,
    unremoved_pieces: Vec<String>,
}

impl Pruned {
    /// The answer of a prune that rested on the Snapshot of `head`, removed
    /// the records from `oldest` to `newest` and trashed `removed_replicas`
    /// Keyring replicas, and no older checkpoint or piece, for the golden
    /// cases, which cannot assemble a whole outcome without a Library.
    #[cfg(test)]
    pub(super) fn assembled(
        head: u64,
        wrote_snapshot: bool,
        removed: std::ops::RangeInclusive<u64>,
        unremoved: Vec<u64>,
        removed_replicas: usize,
        unremoved_replicas: Vec<String>,
    ) -> Self {
        Self {
            head,
            snapshot: format!("idx-{head}.cfrt"),
            wrote_snapshot,
            removed: removed.clone().count(),
            oldest_removed: Some(*removed.start()),
            newest_removed: Some(*removed.end()),
            unremoved,
            removed_replicas,
            unremoved_replicas,
            removed_snapshots: 0,
            unremoved_snapshots: Vec::new(),
            removed_pieces: 0,
            unremoved_pieces: Vec::new(),
        }
    }
}

impl From<&PruneOutcome> for Pruned {
    fn from(outcome: &PruneOutcome) -> Self {
        let range = outcome.removed_range();
        Self {
            head: outcome.head.get(),
            snapshot: outcome.snapshot.to_string(),
            wrote_snapshot: outcome.wrote_snapshot,
            removed: outcome.removed.len(),
            oldest_removed: range.map(|(oldest, _)| oldest.get()),
            newest_removed: range.map(|(_, newest)| newest.get()),
            unremoved: outcome
                .unremoved
                .iter()
                .map(|unremoved| unremoved.generation.get())
                .collect(),
            removed_replicas: outcome.removed_replicas.len(),
            unremoved_replicas: outcome
                .unremoved_replicas
                .iter()
                .map(|unremoved| unremoved.replica.to_string())
                .collect(),
            removed_snapshots: outcome.removed_snapshots.len(),
            unremoved_snapshots: outcome
                .unremoved_snapshots
                .iter()
                .map(|unremoved| unremoved.object.to_string())
                .collect(),
            removed_pieces: outcome.removed_pieces.len(),
            unremoved_pieces: outcome
                .unremoved_pieces
                .iter()
                .map(|unremoved| unremoved.object.to_string())
                .collect(),
        }
    }
}
