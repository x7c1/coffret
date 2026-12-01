//! Index Snapshots a case puts on Storage as a writer other than the flow under
//! test would: a manifest and the pieces it lists (spec: FM-16).

use coffret_format::{
    encode_control_object, encode_index_snapshot_manifest, encode_snapshot_piece,
    snapshot_piece_digest, ControlEncodeRequest, IndexSnapshotManifest, PieceReference, Purpose,
    PurposeKey, SnapshotPiece,
};
use coffret_model::{ControlObjectKind, ControlObjectName, MasterKey, SnapshotContent};

use crate::byte_stream::ByteStream;
use crate::object_store::ObjectStore;

/// Seals `content` as the ordinary Snapshot of the head it stands at and puts
/// it at `name`: one piece holding every Entry, written at that head, and the
/// manifest listing it — or no piece, for a Library of no Entries.
///
/// The objects are put rather than created into a slot, as a writer other than
/// the flow under test would leave them.
pub(crate) async fn store_snapshot(
    store: &dyn ObjectStore,
    master_key: &MasterKey,
    name: &ControlObjectName,
    content: SnapshotContent,
) {
    let checkpoint = content.checkpoint().clone();
    let epoch = checkpoint.master_key_epoch();
    let library_name = content.library_name().cloned();
    let (_, _, containers, entries) = content.into_parts();
    let mut references = Vec::new();
    if let Some(first) = entries.first() {
        let first_path = first.path().clone();
        let count = entries.len() as u64;
        let piece =
            SnapshotPiece::new(containers, entries).expect("a Snapshot's content is a piece");
        let payload = encode_snapshot_piece(&piece, epoch).expect("a piece encodes");
        let digest = snapshot_piece_digest(
            &PurposeKey::derive(master_key, Purpose::IndexSnapshotPieceName),
            &payload,
        )
        .expect("a piece digests");
        let reference =
            PieceReference::new(first_path, checkpoint.head_generation(), &digest, count)
                .expect("a digest of 64 hex digits names a piece");
        put(
            store,
            reference.object_name(),
            ControlObjectKind::IndexSnapshotPiece,
            &PurposeKey::derive(master_key, Purpose::ControlIndexSnapshotPiece),
            &payload,
        )
        .await;
        references.push(reference);
    }
    let manifest = IndexSnapshotManifest::new(checkpoint, references, None)
        .expect("one piece is in path order")
        .with_library_name(library_name);
    put(
        store,
        name,
        ControlObjectKind::IndexSnapshot,
        &PurposeKey::derive(master_key, Purpose::ControlIndexSnapshot),
        &encode_index_snapshot_manifest(&manifest).expect("a manifest encodes"),
    )
    .await;
}

async fn put(
    store: &dyn ObjectStore,
    name: &ControlObjectName,
    kind: ControlObjectKind,
    key: &PurposeKey,
    payload: &coffret_format::ControlPayload,
) {
    let object = encode_control_object(&ControlEncodeRequest::new(name, kind, key, payload))
        .expect("sealing under a real key must succeed");
    store
        .put(&name.to_string(), ByteStream::from(object.bytes().to_vec()))
        .await
        .expect("storing a control object must succeed");
}
