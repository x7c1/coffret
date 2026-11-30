use std::collections::BTreeMap;

use coffret_model::{ControlObjectName, ObjectRef};

use crate::commit::commit_error::CommitResult;
use crate::commit::control_listing::walk_prefix;
use crate::object_store::ObjectStore;
use crate::retry::RetryPolicy;

/// The pieces of Index Snapshots on Storage, by name, with every object listed
/// under each (spec: FM-12, FM-16).
///
/// A piece is not discovered by listing the way a head or a checkpoint is: it
/// is read by the name a manifest gives it. What the listing is for is the
/// handle, which a store that mints identifiers names an object by instead of
/// its name, and whether the piece is there at all — which is what a
/// checkpoint asks before it writes a manifest naming it.
///
/// It is also what `prune` reads to find the pieces of a generation at or
/// below the head that the checkpoint it rests on does not list (spec: CK-6).
///
/// Walked under the pieces' own prefix
/// ([`ControlObjectName::INDEX_SNAPSHOT_PIECE_NAME_PREFIX`]), so the
/// Containers cost the walk nothing, and only by the flows that read or write
/// a manifest: a commit that writes no checkpoint, and a catch-up whose walk
/// down the checkpoint candidates meets no manifest, never walk it; `prune`
/// walks it once a run.
///
/// A piece listed twice is kept twice. Its name fixes its content, so either
/// copy that reads back valid is the piece (spec: FM-12), and which of them
/// that is only a read can say.
#[derive(Debug, Default)]
pub(crate) struct PieceListing {
    pieces: BTreeMap<String, ListedPiece>,
}

/// One piece name as the listing gave it.
#[derive(Debug)]
struct ListedPiece {
    /// The name, as parsed: its generation and digest.
    name: ControlObjectName,
    /// Every object listed under the name, in listing order.
    copies: Vec<ObjectRef>,
}

impl PieceListing {
    /// Walks the pieces, page by page to the end.
    ///
    /// A name under the prefix that parses as no piece is kept out: it is
    /// nothing a manifest can name.
    pub(crate) async fn read(store: &dyn ObjectStore, retry: &RetryPolicy) -> CommitResult<Self> {
        let mut listing = Self::default();
        walk_prefix(
            store,
            retry,
            ControlObjectName::INDEX_SNAPSHOT_PIECE_NAME_PREFIX,
            |name, object_ref, _| {
                if let Ok(piece @ ControlObjectName::IndexSnapshotPiece { .. }) =
                    ControlObjectName::parse(&name)
                {
                    listing.note(&piece, object_ref);
                }
                Ok(())
            },
        )
        .await?;
        Ok(listing)
    }

    /// Every object listed under one piece's name, in listing order, or none
    /// where the piece is not on Storage.
    pub(crate) fn copies(&self, name: &ControlObjectName) -> &[ObjectRef] {
        self.pieces
            .get(&name.to_string())
            .map_or(&[], |listed| listed.copies.as_slice())
    }

    /// Every piece name the walk saw, with every object listed under it, in
    /// name order.
    pub(crate) fn pieces(&self) -> impl Iterator<Item = (&ControlObjectName, &[ObjectRef])> {
        self.pieces
            .values()
            .map(|listed| (&listed.name, listed.copies.as_slice()))
    }

    /// Whether Storage lists an object under one piece's name.
    pub(crate) fn holds(&self, name: &ControlObjectName) -> bool {
        !self.copies(name).is_empty()
    }

    /// Notes one piece this run has just written, so that a later look-up in
    /// the same run finds it without listing again.
    pub(crate) fn note_written(&mut self, name: &ControlObjectName, object_ref: ObjectRef) {
        self.note(name, object_ref);
    }

    /// Files one object under a piece's name.
    fn note(&mut self, name: &ControlObjectName, object_ref: ObjectRef) {
        self.pieces
            .entry(name.to_string())
            .or_insert_with(|| ListedPiece {
                name: name.clone(),
                copies: Vec::new(),
            })
            .copies
            .push(object_ref);
    }
}
