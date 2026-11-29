use std::fmt;

use coffret_model::{ControlObjectName, Redacted};

use crate::commit::commit_error::CommitError;

/// Why the pieces a manifest lists do not make the Snapshot it promises
/// (spec: FM-16).
///
/// Evidence about that one candidate and not about the Library: a manifest
/// whose pieces are not all there and valid is stepped over by the walk down
/// the checkpoint candidates, and an older one is taken (spec: CK-9).
#[derive(Debug)]
pub(crate) enum PieceDefect {
    /// Storage lists no object under a piece's name, or the one it lists is
    /// gone by the time it is read.
    Missing {
        /// The piece's name.
        piece: ControlObjectName,
    },
    /// No object under a piece's name opens as the piece the manifest names:
    /// its tag does not verify, its declared length is past a piece's
    /// ceiling, its content does not digest to the digest the manifest names
    /// it by, or it does not hold the range the manifest gives it.
    Refused {
        /// The piece's name.
        piece: ControlObjectName,
        /// What the last copy tried was refused for.
        cause: CommitError,
    },
    /// The pieces each read, and together do not make one Snapshot: two of
    /// them record one Container differently, or two Entries across them name
    /// one Entry.
    Disagreeing(coffret_format::Error),
}

impl Redacted for PieceDefect {
    fn redacted(&self) -> String {
        match self {
            Self::Missing { piece } => format!("Piece::Missing(piece={piece})"),
            Self::Refused { piece, cause } => {
                format!("Piece::Refused(piece={piece}): {}", cause.redacted())
            }
            Self::Disagreeing(cause) => format!("Piece::Disagreeing: {}", cause.redacted()),
        }
    }
}

impl fmt::Display for PieceDefect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.redacted())
    }
}
