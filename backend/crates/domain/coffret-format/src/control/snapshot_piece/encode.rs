use coffret_model::MasterKeyEpoch;

use super::{SnapshotPiece, SCHEMA};
use crate::control::cbor::{write_body, MapBuilder, SCHEMA_FIELD};
use crate::control::snapshot_parts::write_catalog;
use crate::control::ControlPayload;
use crate::error::Result;
use crate::field_numbers;

/// Serializes a piece of an Index Snapshot to the payload a control object of
/// kind `0x05` carries, written under `master_key_epoch` (spec: FM-16).
///
/// `containers` and `entries` are written in the order the piece holds them,
/// which is the order [`SnapshotPiece::new`] held them to. The piece carries no
/// range and no checkpoint: where its range lies is its manifest's to say, and
/// one piece may stand in the manifests of many checkpoints.
pub fn encode(piece: &SnapshotPiece, master_key_epoch: MasterKeyEpoch) -> Result<ControlPayload> {
    let mut map = MapBuilder::new();
    map.uint(SCHEMA_FIELD, SCHEMA);
    write_catalog(&mut map, piece.containers(), piece.entries())?;
    Ok(ControlPayload::new(
        master_key_epoch,
        write_body(map.build(), &field_numbers::INDEX_SNAPSHOT_PIECE)?,
    ))
}
