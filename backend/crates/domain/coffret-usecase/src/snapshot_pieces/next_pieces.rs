use coffret_model::IndexCheckpoint;

use super::NextPiece;

/// The piece list the catalog stands at, and the checkpoint it was read at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NextPieces {
    /// The committed state the catalog stood at for the whole of the reading:
    /// the checkpoint the pieces are of (spec: CK-1).
    pub checkpoint: IndexCheckpoint,
    /// The pieces, in Entry Path order, together holding every current Entry
    /// once (spec: FM-16).
    pub pieces: Vec<NextPiece>,
}
