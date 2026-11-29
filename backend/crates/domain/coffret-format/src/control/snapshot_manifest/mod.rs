//! The manifest of an Index Snapshot, ordinary and epoch-activating
//! (spec: FM-16).
//!
//! An ordinary checkpoint at `idx-<generation>` (spec: CK-10), and an
//! activation Snapshot at `head-<generation>` (spec: MR-2), are manifests: the
//! checkpoint the Snapshot stands at (spec: CK-1, CK-2, CK-3) — with the live
//! Keyring segments in place of one Keyring tuple — the Library name, and the
//! list of the pieces ([`super::snapshot_piece`]) that together hold every
//! current Entry. Each element of `pieces` names one piece by the Entry Path
//! its range starts at, the generation and digest its object name is spelled
//! from (spec: FM-12), and the number of Entries it holds. The pieces are in
//! path order and their ranges do not overlap: a piece's range runs from its
//! own first path to the next piece's.
//!
//! A manifest is written after its pieces, by the conditional create that
//! decides the checkpoint, so a manifest a reader finds names pieces that are
//! already there.
//!
//! [`decode_checkpoint`](crate::decode_checkpoint) reads whichever form an
//! object of the two Snapshot kinds is — this one, or the whole form a Library
//! checkpointed before pieces holds ([`super::index_snapshot`]) — and
//! [`assemble_snapshot`](crate::assemble_snapshot) puts a manifest and its
//! pieces back together into the same value a whole Snapshot reads as.

mod assemble;
pub use assemble::assemble;

mod decode;
pub use decode::decode_checkpoint;

mod decoded_checkpoint;
pub use decoded_checkpoint::DecodedCheckpoint;

mod encode;
pub use encode::encode;

mod index_snapshot_manifest;
pub use index_snapshot_manifest::IndexSnapshotManifest;

mod piece_reference;
pub use piece_reference::PieceReference;

#[cfg(test)]
mod rejection_tests;
#[cfg(test)]
mod round_trip_tests;
#[cfg(test)]
mod size_tests;

#[cfg(test)]
pub(in crate::control) mod testing;

/// The schema this crate writes for an Index Snapshot manifest, and the one
/// this reader implements (spec: FM-16): 6, the first whose Snapshots are
/// manifests.
const SCHEMA: u64 = 6;

/// What every manifest names in `required_schema`: 6 (spec: FM-9, FM-16).
///
/// The pieces and the live Keyring segments are must-understand: a reader that
/// ignored them would hold a checkpoint with no catalog and no Keyring. Naming
/// 6 makes a reader of the whole form alone, which implements schema 5, stop at
/// the manifest as needing a newer build.
const REQUIRED_SCHEMA_WRITTEN: u64 = 6;

const KEYRING_SEGMENTS: &str = "keyring_segments";
const PIECES: &str = "pieces";
const FIRST_PATH: &str = "first_path";
const GENERATION: &str = "generation";
const DIGEST: &str = "digest";
const ENTRY_COUNT: &str = "entry_count";
