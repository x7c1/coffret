use coffret_model::{ControlObjectName, EntryPath, Generation};

use crate::error::{Error, Result};

/// One element of a manifest's `pieces`: which piece holds the range starting
/// at [`first_path`](Self::first_path), and how many Entries it holds
/// (spec: FM-16).
///
/// The piece's object name is spelled from the generation and the digest
/// ([`object_name`](Self::object_name)), so the manifest carries the name's two
/// variable parts rather than the name beside them, and the two cannot
/// disagree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PieceReference {
    first_path: EntryPath,
    name: ControlObjectName,
    entry_count: u64,
}

impl PieceReference {
    /// The piece first written at `generation`, whose content digests to
    /// `digest`, holding `entry_count` Entries from `first_path` on.
    ///
    /// # Errors
    ///
    /// - [`Error::PieceWithoutEntries`] where `entry_count` is 0.
    /// - The model's [`InvalidPieceDigest`](coffret_model::Error::InvalidPieceDigest)
    ///   where `digest` is not 64 lowercase hex characters.
    pub fn new(
        first_path: EntryPath,
        generation: Generation,
        digest: &str,
        entry_count: u64,
    ) -> Result<Self> {
        if entry_count == 0 {
            return Err(Error::PieceWithoutEntries);
        }
        Ok(Self {
            first_path,
            name: ControlObjectName::index_snapshot_piece(generation, digest)?,
            entry_count,
        })
    }

    /// The Entry Path the piece's range starts at: the path of its first Entry.
    pub fn first_path(&self) -> &EntryPath {
        &self.first_path
    }

    /// The generation of the checkpoint that first wrote the piece
    /// (spec: FM-13).
    pub fn generation(&self) -> Generation {
        self.name.generation()
    }

    /// The keyed digest of the piece's content (spec: FM-16).
    pub fn digest(&self) -> &str {
        self.name
            .piece_digest()
            .expect("a piece reference holds a piece's name")
    }

    /// How many Entries the piece holds; never 0.
    pub fn entry_count(&self) -> u64 {
        self.entry_count
    }

    /// The name the piece is stored under (spec: FM-12).
    pub fn object_name(&self) -> &ControlObjectName {
        &self.name
    }
}
