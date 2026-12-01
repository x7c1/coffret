use coffret_model::{EntryPath, Generation};

use super::{KeptPiece, PieceListDefect};

/// The pieces of the latest Index Snapshot manifest this device wrote or
/// adopted, in Entry Path order, and the generation of the checkpoint that
/// manifest stands at (spec: FM-16).
///
/// The ranges are the manifest's: a piece's range runs from its
/// [`first_path`](KeptPiece::first_path) up to, and not including, the next
/// piece's; the first piece's range also takes in every path before its own
/// first one, and the last piece's every path after it, so that every Entry
/// Path falls in exactly one range ([`range_of`](Self::range_of)). A list of no
/// pieces has no ranges, which is a Library of no Entries, or a device that
/// has not yet written or adopted a manifest: either way, every Entry the
/// catalog holds is outside what the list says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptPieceList {
    generation: Generation,
    pieces: Vec<KeptPiece>,
}

impl KeptPieceList {
    /// The list of `pieces`, of the manifest of the checkpoint at
    /// `generation`.
    ///
    /// # Errors
    ///
    /// - [`PieceListDefect::OutOfOrder`] where `pieces` is not strictly
    ///   increasing by first path, which is what keeps the ranges apart
    ///   (spec: FM-16).
    /// - [`PieceListDefect::LaterThanTheList`] where a piece was first written
    ///   at a generation past `generation`, which no manifest lists
    ///   (spec: FM-16).
    pub fn new(generation: Generation, pieces: Vec<KeptPiece>) -> Result<Self, PieceListDefect> {
        if let Some(index) = (1..pieces.len())
            .find(|index| pieces[index - 1].first_path() >= pieces[*index].first_path())
        {
            return Err(PieceListDefect::OutOfOrder { index });
        }
        if let Some(index) = pieces
            .iter()
            .position(|piece| piece.generation() > generation)
        {
            return Err(PieceListDefect::LaterThanTheList { index });
        }
        Ok(Self { generation, pieces })
    }

    /// The generation of the checkpoint whose manifest lists these pieces.
    pub fn generation(&self) -> Generation {
        self.generation
    }

    /// The pieces, in first-path order.
    pub fn pieces(&self) -> &[KeptPiece] {
        &self.pieces
    }

    /// Whether the list holds no piece.
    pub fn is_empty(&self) -> bool {
        self.pieces.is_empty()
    }

    /// The first path of the piece whose range `path` falls in, or `None` on a
    /// list of no pieces.
    ///
    /// The piece with the greatest first path at or before `path`, or the
    /// first piece where every first path is after it: the first range takes
    /// in whatever sorts before it.
    pub fn range_of(&self, path: &EntryPath) -> Option<&EntryPath> {
        let after = self
            .pieces
            .partition_point(|piece| piece.first_path() <= path);
        self.pieces
            .get(after.saturating_sub(1))
            .map(KeptPiece::first_path)
    }
}
