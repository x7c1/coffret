use coffret_model::ControlObjectName;

use crate::commit::commit_error::{CommitError, UnusableReplica};

/// One position the segment declares, as the walk left it.
///
/// The name is kept rather than derived again where the repair needs it: it was
/// built to read the position and it is the same name the rewrite goes to —
/// deriving it twice would leave two places that have to agree about where a
/// replica lives (spec: FM-12).
pub(super) struct Walked {
    pub(super) index_of: u16,
    pub(super) name: ControlObjectName,
    pub(super) found: Found,
}

impl Walked {
    pub(super) fn at(index_of: u16, name: ControlObjectName, found: Found) -> Self {
        Self {
            index_of,
            name,
            found,
        }
    }
}

/// What the walk found at one position the segment declares.
pub(super) enum Found {
    /// A valid replica (spec: KL-1), read back or listed unchanged since this
    /// device read it.
    Valid,
    /// Nothing, or something that is definitively not a replica of this
    /// segment: a position the set has lost, and one a repair may rewrite
    /// (spec: KL-5, KL-13).
    Lost(UnusableReplica),
    /// Storage would not hand the object over, so nothing about it is known.
    Unfetchable(Box<CommitError>),
}

impl Found {
    /// The verdict as a read of the set would report it, or `None` where the
    /// replica was valid.
    pub(super) fn unusable(self) -> Option<UnusableReplica> {
        match self {
            Self::Valid => None,
            Self::Lost(cause) => Some(cause),
            Self::Unfetchable(error) => Some(UnusableReplica::Unfetchable(error)),
        }
    }
}
