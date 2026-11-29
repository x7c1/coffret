use coffret_model::ControlObjectName;

use crate::commit::CommitError;

/// An older Index Snapshot, or a piece the checkpoint the prune rested on
/// does not list, that the prune did not trash (spec: CK-6).
///
/// Storage would not trash it, or one of the objects listed under its name.
/// Nothing is lost by leaving it: the Snapshot the run rested on is newer than
/// an older one and is what a catch-up starts from (spec: CK-9), and a piece
/// that Snapshot does not list is read by no reader that takes it; the next
/// prune takes it. The reason is kept as the value it was, for the reason
/// [`UnremovedRecord`]'s is.
///
/// No `PartialEq`, for the reason the errors have none.
///
/// [`UnremovedRecord`]: super::UnremovedRecord
#[derive(Debug, Clone)]
pub struct UnremovedSnapshotObject {
    /// The name of the object left in place: `idx-<generation>` or
    /// `piece-<generation>-<digest>`.
    pub object: ControlObjectName,
    /// What trashing it failed with.
    pub cause: CommitError,
}
