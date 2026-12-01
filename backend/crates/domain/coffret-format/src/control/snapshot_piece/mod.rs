//! One piece of an Index Snapshot (spec: FM-11, FM-16): a contiguous range of
//! the Library's current Entries, in Entry Path order, with the Containers they
//! belong to.
//!
//! A piece is its own control-object kind (`0x05`) under a purpose key of its
//! own (spec: KD-4), stored at `piece-<generation>-<digest>.cfrt`
//! (spec: FM-12): the generation of the checkpoint that first wrote it, and the
//! keyed digest of its content ([`digest()`]). Its content never changes once made,
//! so a checkpoint that changes nothing in a range lists the piece an earlier
//! one wrote, and its upload pays only for the ranges that changed.
//!
//! It is self-contained. Its payload carries `containers`, the Containers its
//! Entries belong to and no others, in Container ID order, and `entries`, its
//! Entries in Entry Path order, each element a whole Snapshot's entry map with
//! `container` indexing this piece's own `containers` — so a piece is read
//! without any table but its own, and a Container whose Entries span two pieces
//! is listed in each, identically ([`assemble_snapshot`](crate::assemble_snapshot)
//! refuses a disagreement).
//!
//! Where a piece's range begins and ends is the manifest's to say: the range
//! starts at the path of its first Entry and ends before the path the next piece
//! starts at. How a writer cuts the Library into pieces, and how large it makes
//! them, are the writer's parameters and no part of the format; a reader checks
//! only that each piece holds the range its manifest gives it.

use coffret_model::{ContainerSummary, EntryLocation};

use crate::error::{Error, Result};

mod decode;
pub(in crate::control) use decode::check_range;
pub use decode::decode;

mod digest;
pub use digest::digest;

mod encode;
pub use encode::encode;

#[cfg(test)]
mod tests;

/// The schema this crate writes for a piece's payload, and the lowest a reader
/// accepts: 1, the first (spec: FM-16).
const SCHEMA: u64 = 1;

/// One piece of an Index Snapshot: a range of Entries and the Containers they
/// belong to (spec: FM-16).
///
/// What makes the two lists one piece is held here rather than at each reader:
/// the Containers are in ID order and each holds at least one of the Entries;
/// the Entries are in the canonical order of their Entry Path bytes (spec: EP-3),
/// there is at least one, each names a Container the piece lists, and no two
/// name one Container and entry number (spec: FM-9). A piece built through
/// [`new`](Self::new) therefore has one encoding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotPiece {
    containers: Vec<ContainerSummary>,
    entries: Vec<EntryLocation>,
}

impl SnapshotPiece {
    /// The piece `containers` and `entries` make, or a refusal where they are
    /// not one.
    ///
    /// # Errors
    ///
    /// - [`Error::PieceWithoutEntries`] where `entries` is empty.
    /// - [`Error::ControlPayloadOutOfOrder`] where `containers` is not strictly
    ///   increasing by Container ID, or `entries` by Entry Path.
    /// - [`Error::SnapshotEntryWithoutContainer`] where an Entry names a
    ///   Container the piece does not list.
    /// - [`Error::SnapshotNamesOneEntryTwice`] where two Entries name one
    ///   Container and entry number.
    /// - [`Error::PieceContainerUnreferenced`] where a Container holds none of
    ///   the piece's Entries.
    pub fn new(containers: Vec<ContainerSummary>, entries: Vec<EntryLocation>) -> Result<Self> {
        if entries.is_empty() {
            return Err(Error::PieceWithoutEntries);
        }
        if let Some(index) = first_out_of_order(&containers, |left, right| left.id < right.id) {
            return Err(Error::ControlPayloadOutOfOrder {
                array: "containers",
                index,
            });
        }
        if let Some(index) = first_out_of_order(&entries, |left, right| {
            left.path().as_str() < right.path().as_str()
        }) {
            return Err(Error::ControlPayloadOutOfOrder {
                array: "entries",
                index,
            });
        }
        let mut referenced = vec![false; containers.len()];
        let mut named = std::collections::BTreeSet::new();
        for (entry, location) in entries.iter().enumerate() {
            let Ok(position) =
                containers.binary_search_by_key(&location.container_id, |container| container.id)
            else {
                return Err(Error::SnapshotEntryWithoutContainer {
                    entry,
                    container_id: location.container_id,
                });
            };
            referenced[position] = true;
            if !named.insert((location.container_id, location.entry_number)) {
                return Err(Error::SnapshotNamesOneEntryTwice {
                    entry,
                    container_id: location.container_id,
                    entry_number: location.entry_number,
                });
            }
        }
        if let Some(container) = referenced.iter().position(|referenced| !referenced) {
            return Err(Error::PieceContainerUnreferenced { container });
        }
        Ok(Self {
            containers,
            entries,
        })
    }

    /// The Containers the piece's Entries belong to, in Container ID order.
    pub fn containers(&self) -> &[ContainerSummary] {
        &self.containers
    }

    /// The piece's Entries, in Entry Path order; never empty.
    pub fn entries(&self) -> &[EntryLocation] {
        &self.entries
    }

    /// The two halves, for the assembly that consumes both.
    pub fn into_parts(self) -> (Vec<ContainerSummary>, Vec<EntryLocation>) {
        (self.containers, self.entries)
    }
}

/// The position of the first element that does not strictly follow its
/// predecessor under `before`.
fn first_out_of_order<T>(items: &[T], before: impl Fn(&T, &T) -> bool) -> Option<usize> {
    (1..items.len()).find(|index| !before(&items[index - 1], &items[*index]))
}
