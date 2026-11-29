use coffret_model::LiveKeyringSegments;

use super::IndexSnapshotManifest;
use crate::control::IndexSnapshotPayload;

/// What an object of the two Snapshot kinds holds, whichever form it was
/// written in (spec: FM-16).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodedCheckpoint {
    /// A whole Snapshot of schema 4 or 5, the whole catalog in one object, its
    /// one Keyring tuple read as one live Keyring segment.
    ///
    /// The value a manifest and its pieces assemble into
    /// ([`assemble_snapshot`](crate::assemble_snapshot)), so a caller holds one
    /// value whichever form a Library was checkpointed in.
    Whole(IndexSnapshotPayload<LiveKeyringSegments>),
    /// A manifest of schema 6 or above, whose pieces hold the catalog.
    Manifest(IndexSnapshotManifest),
}
