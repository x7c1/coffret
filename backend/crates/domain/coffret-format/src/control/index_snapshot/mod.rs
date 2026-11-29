//! The whole form of an Index Snapshot, ordinary and epoch-activating: the
//! payload of schema 4 and 5, which carries the whole catalog in one object
//! (spec: FM-16).
//!
//! The form every device writes until the writers move to the manifest and its
//! pieces ([`super::snapshot_manifest`], [`super::snapshot_piece`]), and the
//! form a reader of the manifest still takes, its one Keyring tuple read as one
//! live Keyring segment, so that a Library checkpointed before pieces is read
//! without a rewrite. Everything that spells the whole form is here, so that
//! once no Library needs migrating this module goes in one piece.
//!
//! A Snapshot is the Index of the whole Library at one committed state: the
//! checkpoint it stands at (spec: CK-1, CK-2, CK-3), every current Container,
//! and every current Entry with the Container that holds it. Both Snapshot
//! kinds carry that same content, and the activation kind carries beyond it the
//! two fields that say which head it fenced (spec: MR-2) — so one schema serves
//! both, and which of them an object is stays where FM-11 put it: in the
//! authenticated header.
//!
//! An Entry names its Container by index into `containers` rather than by ID,
//! because a Library holds far more Entries than Containers and the 16-byte ID
//! would otherwise be repeated once per Entry. That index is the one thing a
//! reader has to check beyond the field shapes: an index past the end of
//! `containers` is a Snapshot that cannot be read back into an Index at all.
//!
//! Beside it each Entry carries `entry`, its entry number in that Container's
//! table (spec: FM-9). The Snapshot's own order is the Entry Path order, so the
//! position would otherwise be lost. And each carries `deposited_at`, when the
//! content now at its path was deposited into the Library, which a catalog
//! rebuilt from the Snapshot holds exactly as the records left it
//! (spec: FM-16).
//!
//! What a Snapshot never carries is device state (spec: CK-7) — including
//! [`SnapshotContent::adopted_from`](coffret_model::SnapshotContent::adopted_from),
//! which is this Index's own provenance rather than Library content. The
//! encoder ignores it and the decoder yields `None`.

pub(super) use super::IndexSnapshotPayload;

mod encode;
pub use encode::encode;

mod decode;
pub use decode::decode;
pub(super) use decode::decode_fields;

#[cfg(test)]
mod rejection_tests;
#[cfg(test)]
mod round_trip_tests;
#[cfg(test)]
mod size_tests;

#[cfg(test)]
mod testing;

/// The schema this crate writes for an Index Snapshot payload (spec: FM-16):
/// 5, the first whose Snapshots may carry `library_name`.
///
/// Not what a reader refuses below: that is [`LOWEST_READ_SCHEMA`], so that a
/// later build writing a new field under a higher schema goes on reading the
/// Snapshots written before it.
pub(super) const SCHEMA: u64 = 5;

/// The lowest schema a reader accepts: 4, the first whose Entries carry
/// `deposited_at` (spec: FM-16).
///
/// A Snapshot of an earlier schema lacks the deposit time of every Entry it
/// lists, and the records it checkpoints lack it too, so nothing could supply
/// one: it is refused as a schema this build does not read, and a Library
/// holding one is recreated rather than migrated.
///
/// Below [`SCHEMA`]: a Snapshot of schema 4 was written before a checkpoint
/// could carry a name, and reads as one that carries none.
pub(super) const LOWEST_READ_SCHEMA: u64 = 4;

const KEYRING_GENERATION: &str = "keyring_generation";
const KEYRING_REPLICA_COUNT: &str = "keyring_replica_count";
const KEYRING_SET_DIGEST: &str = "keyring_set_digest";
