use coffret_format::SnapshotPiece;
use coffret_model::EntryPath;

use crate::device_state::KeptPiece;

/// One piece of the list a [`recut`](super::recut()) reaches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NextPiece {
    /// A piece the device keeps, whose range nothing has changed: the next
    /// manifest lists it again as it is (spec: FM-16).
    Kept(KeptPiece),
    /// A piece cut afresh from the catalog, with its Containers, ready to be
    /// encoded and named by its digest (spec: FM-12, FM-16).
    Cut(SnapshotPiece),
}

impl NextPiece {
    /// The Entry Path the piece's range starts at.
    pub fn first_path(&self) -> &EntryPath {
        match self {
            Self::Kept(kept) => kept.first_path(),
            Self::Cut(piece) => piece
                .entries()
                .first()
                .expect("a piece holds at least one Entry")
                .path(),
        }
    }

    /// How many Entries the piece holds.
    pub fn entry_count(&self) -> u64 {
        match self {
            Self::Kept(kept) => kept.entry_count().get(),
            Self::Cut(piece) => piece.entries().len() as u64,
        }
    }
}
