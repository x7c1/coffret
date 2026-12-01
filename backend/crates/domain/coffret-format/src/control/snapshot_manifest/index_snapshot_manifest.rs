use coffret_model::{
    ControlObjectKind, EntryPath, IndexCheckpoint, LibraryName, LiveKeyringSegments,
};

use super::{PieceReference, PIECES};
use crate::control::SnapshotActivation;
use crate::error::{Error, Result};

/// An Index Snapshot manifest: the checkpoint, the Library name, and the pieces
/// that hold the catalog (spec: FM-16).
///
/// What makes the list of pieces one Snapshot's is held here: the pieces are
/// in the order of the Entry Path their range starts at, strictly — so their
/// ranges do not overlap — none was first written by a checkpoint after this
/// one, and an activation's were all written for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexSnapshotManifest {
    checkpoint: IndexCheckpoint<LiveKeyringSegments>,
    library_name: Option<LibraryName>,
    pieces: Vec<PieceReference>,
    activation: Option<SnapshotActivation>,
}

impl IndexSnapshotManifest {
    /// The manifest of the checkpoint `checkpoint`, listing `pieces`, and
    /// activating an epoch where `activation` is set (spec: FM-16, MR-2).
    ///
    /// # Errors
    ///
    /// - [`Error::ControlPayloadOutOfOrder`] where `pieces` is not strictly
    ///   increasing by the Entry Path each starts at.
    /// - [`Error::PieceNewerThanCheckpoint`] where a piece names a generation
    ///   past the head the checkpoint stands at: a piece is written by the
    ///   checkpoint that first lists it, or an earlier one.
    /// - [`Error::ActivationListsEarlierPiece`] where `activation` is set and a
    ///   piece names a generation before the head: a rotation writes every
    ///   piece the activation lists (spec: FM-13).
    pub fn new(
        checkpoint: IndexCheckpoint<LiveKeyringSegments>,
        pieces: Vec<PieceReference>,
        activation: Option<SnapshotActivation>,
    ) -> Result<Self> {
        if let Some(index) = (1..pieces.len()).find(|index| {
            pieces[index - 1].first_path().as_str() >= pieces[*index].first_path().as_str()
        }) {
            return Err(Error::ControlPayloadOutOfOrder {
                array: PIECES,
                index,
            });
        }
        let head_generation = checkpoint.head_generation();
        if let Some(piece) = pieces
            .iter()
            .position(|piece| piece.generation() > head_generation)
        {
            return Err(Error::PieceNewerThanCheckpoint {
                piece,
                generation: pieces[piece].generation(),
                head_generation,
            });
        }
        if activation.is_some() {
            if let Some(piece) = pieces
                .iter()
                .position(|piece| piece.generation() < head_generation)
            {
                return Err(Error::ActivationListsEarlierPiece {
                    piece,
                    generation: pieces[piece].generation(),
                    head_generation,
                });
            }
        }
        Ok(Self {
            checkpoint,
            library_name: None,
            pieces,
            activation,
        })
    }

    /// The same manifest, carrying the Library name `name`, or none
    /// (spec: FM-15, FM-16).
    #[must_use]
    pub fn with_library_name(mut self, name: Option<LibraryName>) -> Self {
        self.library_name = name;
        self
    }

    /// The checkpoint the Snapshot stands at, with the live Keyring segments
    /// (spec: CK-1, CK-2, CK-3).
    pub fn checkpoint(&self) -> &IndexCheckpoint<LiveKeyringSegments> {
        &self.checkpoint
    }

    /// The Library's name, as the records the checkpoint stands on left it.
    pub fn library_name(&self) -> Option<&LibraryName> {
        self.library_name.as_ref()
    }

    /// The pieces, in the order of the Entry Path each starts at.
    pub fn pieces(&self) -> &[PieceReference] {
        &self.pieces
    }

    /// The path the piece after the one at `index` starts at, which the range
    /// of the one at `index` ends before, and `None` for the last piece.
    pub fn range_end(&self, index: usize) -> Option<&EntryPath> {
        self.pieces.get(index + 1).map(PieceReference::first_path)
    }

    /// Set on an activation Snapshot, absent on an ordinary one (spec: MR-2).
    pub fn activation(&self) -> Option<&SnapshotActivation> {
        self.activation.as_ref()
    }

    /// Which control-object kind this manifest has to be framed as
    /// (spec: FM-11).
    pub fn control_object_kind(&self) -> ControlObjectKind {
        match self.activation {
            Some(_) => ControlObjectKind::ActivationSnapshot,
            None => ControlObjectKind::IndexSnapshot,
        }
    }
}
