use crate::keyring_commitment::KeyringCommitment;
use crate::keyring_segment_change::KeyringSegmentChange;

/// What one Journal record says about the Keyring (spec: FM-15).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyringSelection {
    /// The whole-Keyring form: the one Keyring generation that holds the whole key
    /// table, which reads as "the live segments are this one" (spec: CP-10).
    Whole(KeyringCommitment),
    /// The segment form: the segments the commit added and removed.
    Segments(KeyringSegmentChange),
}

impl From<KeyringCommitment> for KeyringSelection {
    fn from(commitment: KeyringCommitment) -> Self {
        Self::Whole(commitment)
    }
}

impl From<KeyringSegmentChange> for KeyringSelection {
    fn from(change: KeyringSegmentChange) -> Self {
        Self::Segments(change)
    }
}
