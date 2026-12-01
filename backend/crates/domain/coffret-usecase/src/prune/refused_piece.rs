use coffret_model::ControlObjectName;

use crate::commit::CommitError;

/// A piece the checkpoint a prune would rest on lists, of which no object
/// Storage holds is the piece named (spec: CK-5, FM-16).
///
/// The reason is kept as the value it was — the tag that did not verify, the
/// digest or the range that did not match — so that a caller or a log can
/// tell which, as [`UnremovedRecord`]'s is.
///
/// No `PartialEq`, for the reason the errors have none.
///
/// [`UnremovedRecord`]: super::UnremovedRecord
#[derive(Debug, Clone)]
pub struct RefusedPiece {
    /// The piece's name, as the manifest lists it.
    pub piece: ControlObjectName,
    /// What the last object tried under that name was refused for.
    pub cause: CommitError,
}
