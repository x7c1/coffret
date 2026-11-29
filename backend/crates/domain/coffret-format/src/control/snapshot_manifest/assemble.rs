use std::collections::btree_map::{BTreeMap, Entry};

use coffret_model::{ContainerId, ContainerSummary, LiveKeyringSegments, SnapshotContent};

use super::IndexSnapshotManifest;
use crate::control::snapshot_parts::refused_content;
use crate::control::snapshot_piece::{check_range, SnapshotPiece};
use crate::control::IndexSnapshotPayload;
use crate::error::{Error, Result};

/// Puts a manifest and its pieces back together into the Snapshot they hold
/// (spec: FM-16): the same value a whole Snapshot reads as
/// ([`DecodedCheckpoint::Whole`](crate::DecodedCheckpoint::Whole)).
///
/// `pieces` is one piece per element of the manifest's `pieces`, in the same
/// order, each read with [`decode_snapshot_piece`](crate::decode_snapshot_piece)
/// against its element. Each is held to its range again here, which costs two
/// comparisons a piece and keeps this from trusting how its caller read them.
///
/// A Container whose Entries span two pieces is listed in each, and the two
/// listings have to be identical: they are two statements about one
/// Container, and neither is chosen over the other
/// ([`Error::PiecesDisagreeOnContainer`]). What is left — that no two Entries
/// across the pieces name one Container and entry number — is the catalog's own
/// rule, held as the content is built.
pub fn assemble(
    manifest: &IndexSnapshotManifest,
    pieces: Vec<SnapshotPiece>,
) -> Result<IndexSnapshotPayload<LiveKeyringSegments>> {
    if pieces.len() != manifest.pieces().len() {
        return Err(Error::PiecesDoNotMatchManifest {
            listed: manifest.pieces().len(),
            given: pieces.len(),
        });
    }
    let mut containers: BTreeMap<ContainerId, ContainerSummary> = BTreeMap::new();
    let mut entries = Vec::new();
    for (index, piece) in pieces.into_iter().enumerate() {
        check_range(&piece, &manifest.pieces()[index], manifest.range_end(index))?;
        let (piece_containers, piece_entries) = piece.into_parts();
        for container in piece_containers {
            match containers.entry(container.id) {
                Entry::Vacant(vacant) => {
                    vacant.insert(container);
                }
                Entry::Occupied(occupied) => {
                    if *occupied.get() != container {
                        return Err(Error::PiecesDisagreeOnContainer {
                            container_id: container.id,
                        });
                    }
                }
            }
        }
        entries.extend(piece_entries);
    }

    // A Snapshot carries no device state, so the content says nothing about
    // which checkpoint an Index adopted (spec: CK-7).
    let content = SnapshotContent::new(
        manifest.checkpoint().clone(),
        None,
        containers.into_values().collect(),
        entries,
    )
    .map_err(refused_content)?
    .with_library_name(manifest.library_name().cloned());
    Ok(IndexSnapshotPayload {
        content,
        activation: manifest.activation().cloned(),
    })
}
