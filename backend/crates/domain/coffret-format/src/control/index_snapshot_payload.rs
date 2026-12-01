use coffret_model::SnapshotContent;

use super::SnapshotActivation;

/// One Index Snapshot: the Library-wide content, activation or not, as a
/// manifest and its pieces assemble into it (spec: FM-16).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexSnapshotPayload {
    /// The Library-wide content this Snapshot holds (spec: CK-7).
    pub content: SnapshotContent,
    /// Set on an activation Snapshot, absent on an ordinary one (spec: MR-2).
    pub activation: Option<SnapshotActivation>,
}
