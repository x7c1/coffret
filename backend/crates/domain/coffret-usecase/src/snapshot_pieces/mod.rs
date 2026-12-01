//! Cutting the catalog into Index Snapshot pieces, and recutting only the
//! ranges that changed (spec: FM-16).
//!
//! An Index Snapshot is a manifest listing pieces, each a contiguous range of
//! Entries in Entry Path order whose content never changes once made. For a
//! checkpoint to upload only what changed, a piece has to stay the same piece
//! across checkpoints that do not touch its range, which is what the boundary
//! rule ([`PiecePolicy`]) is for: a piece ends right after an Entry whose path
//! hashes to a boundary, so where a piece ends depends on that Entry and not on
//! what was added or removed elsewhere.
//!
//! The device keeps the list of the pieces of the latest manifest it wrote or
//! adopted, and every catalog write marks the ranges it changed
//! ([`KeptPieces`](crate::device_state::KeptPieces)). [`recut()`] turns the
//! two into the next list: every unmarked piece as it was, and every marked
//! range cut afresh into [`SnapshotPiece`](coffret_format::SnapshotPiece)
//! values with their Containers, ready to encode. The result is the list the
//! rule would cut the whole catalog into from scratch, without reading the
//! ranges nobody changed.

mod boundary;
pub use boundary::is_boundary;

mod changed_paths;
pub use changed_paths::changed_paths;

mod cutter;
pub use cutter::{cut, Cutter};

mod next_piece;
pub use next_piece::NextPiece;

mod next_pieces;
pub use next_pieces::NextPieces;

mod piece_policy;
pub use piece_policy::PiecePolicy;

mod recut;
pub use recut::{recut, recut_also_changed};

#[cfg(test)]
mod tests;
