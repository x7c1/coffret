use std::num::NonZeroU64;

use coffret_format::PieceReference;
use coffret_model::{ControlObjectName, EntryPath, Generation};

/// One piece of the Index Snapshot this device last wrote or adopted, as its
/// manifest lists it (spec: FM-12, FM-16).
///
/// Device state: what this device knows of the checkpoint it stands on, never
/// uploaded as such and never part of a Snapshot's catalog (spec: CK-7). It
/// says where the piece's range starts, which object holds it, and how many
/// Entries it holds, which is what a later checkpoint needs to list the piece
/// again without opening it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptPiece {
    first_path: EntryPath,
    name: ControlObjectName,
    entry_count: NonZeroU64,
}

impl KeptPiece {
    /// The piece first written at `generation`, whose content digests to
    /// `digest`, holding `entry_count` Entries from `first_path` on.
    ///
    /// # Errors
    ///
    /// The model's
    /// [`InvalidPieceDigest`](coffret_model::Error::InvalidPieceDigest) where
    /// `digest` is not 64 lowercase hex characters.
    pub fn new(
        first_path: EntryPath,
        generation: Generation,
        digest: &str,
        entry_count: NonZeroU64,
    ) -> coffret_model::Result<Self> {
        Ok(Self {
            first_path,
            name: ControlObjectName::index_snapshot_piece(generation, digest)?,
            entry_count,
        })
    }

    /// The piece a manifest's element names (spec: FM-16).
    pub fn listed(reference: &PieceReference) -> Self {
        Self {
            first_path: reference.first_path().clone(),
            name: reference.object_name().clone(),
            entry_count: NonZeroU64::new(reference.entry_count())
                .expect("a manifest's element names a piece of at least one Entry"),
        }
    }

    /// The manifest's element that lists this piece again (spec: FM-16).
    pub fn reference(&self) -> PieceReference {
        PieceReference::new(
            self.first_path.clone(),
            self.generation(),
            self.digest(),
            self.entry_count.get(),
        )
        .expect("a kept piece names a piece of at least one Entry, by a valid digest")
    }

    /// The Entry Path the piece's range starts at: the path of its first Entry.
    pub fn first_path(&self) -> &EntryPath {
        &self.first_path
    }

    /// The generation of the checkpoint that first wrote the piece
    /// (spec: FM-12).
    pub fn generation(&self) -> Generation {
        self.name.generation()
    }

    /// The keyed digest of the piece's content, 64 lowercase hex characters
    /// (spec: FM-16).
    pub fn digest(&self) -> &str {
        self.name
            .piece_digest()
            .expect("a kept piece holds a piece's name")
    }

    /// The name the piece is stored under (spec: FM-12).
    pub fn object_name(&self) -> &ControlObjectName {
        &self.name
    }

    /// How many Entries the piece holds.
    pub fn entry_count(&self) -> NonZeroU64 {
        self.entry_count
    }
}
