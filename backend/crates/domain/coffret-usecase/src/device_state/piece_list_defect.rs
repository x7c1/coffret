use std::fmt;

/// What a list of kept pieces cannot be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PieceListDefect {
    /// The piece at `index` does not start after the one before it.
    OutOfOrder {
        /// Its position in the list.
        index: usize,
    },
    /// The piece at `index` was first written after the checkpoint the list
    /// is of.
    LaterThanTheList {
        /// Its position in the list.
        index: usize,
    },
}

impl fmt::Display for PieceListDefect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutOfOrder { index } => write!(
                f,
                "piece {index} of the list does not start after the piece before it"
            ),
            Self::LaterThanTheList { index } => write!(
                f,
                "piece {index} of the list was written after the checkpoint the list is of"
            ),
        }
    }
}

impl std::error::Error for PieceListDefect {}
