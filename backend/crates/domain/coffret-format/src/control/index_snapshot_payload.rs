use coffret_model::{ControlObjectKind, KeyringCommitment, SnapshotContent};

use super::SnapshotActivation;

/// One Index Snapshot: the Library-wide content, activation or not.
///
/// `K` is what its checkpoint says about the Keyring: one whole Keyring tuple,
/// as the whole form carries it, or the live Keyring segments a manifest names
/// (spec: FM-16). A whole Snapshot read as the segment form, and one assembled
/// from a manifest and its pieces, are both an
/// `IndexSnapshotPayload<LiveKeyringSegments>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexSnapshotPayload<K = KeyringCommitment> {
    /// The Library-wide content this Snapshot holds (spec: CK-7).
    pub content: SnapshotContent<K>,
    /// Set on an activation Snapshot, absent on an ordinary one (spec: MR-2).
    pub activation: Option<SnapshotActivation>,
}

impl<K> IndexSnapshotPayload<K> {
    /// The ordinary checkpoint of one head (spec: CK-10).
    pub fn ordinary(content: SnapshotContent<K>) -> Self {
        Self {
            content,
            activation: None,
        }
    }

    /// The Snapshot that activates an epoch by taking a head position
    /// (spec: MR-2).
    pub fn activating(content: SnapshotContent<K>, activation: SnapshotActivation) -> Self {
        Self {
            content,
            activation: Some(activation),
        }
    }

    /// Which control-object kind this payload has to be framed as
    /// (spec: FM-11).
    ///
    /// The two kinds share this schema, so the kind follows from whether the
    /// activation fields are here rather than from a flag a caller could set
    /// against them.
    pub fn control_object_kind(&self) -> ControlObjectKind {
        match self.activation {
            Some(_) => ControlObjectKind::ActivationSnapshot,
            None => ControlObjectKind::IndexSnapshot,
        }
    }

    /// The same Snapshot, its checkpoint saying what `map` makes of its Keyring
    /// (see [`SnapshotContent::map_keyring`]).
    pub fn map_keyring<L>(self, map: impl FnOnce(K) -> L) -> IndexSnapshotPayload<L> {
        IndexSnapshotPayload {
            content: self.content.map_keyring(map),
            activation: self.activation,
        }
    }
}
