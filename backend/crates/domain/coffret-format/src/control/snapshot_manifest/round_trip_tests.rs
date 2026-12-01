//! What an Index Snapshot manifest and its pieces carry, and what they
//! assemble into (spec: FM-16).

use coffret_model::{ControlObjectKind, LiveKeyringSegments};

use super::testing::{
    activation, checkpoint, decoded_manifest, first_piece, manifest, name_key, piece_payload,
    pieces_written_at_head, reference, second_piece, segment, segments, EARLIER, HEAD,
};
use super::{assemble, decode_checkpoint, encode, IndexSnapshotManifest};
use crate::control::snapshot_piece::decode as decode_piece;
use crate::control::testing::body_map;
use crate::error::Error;
use crate::field_numbers;
use crate::generations::generation;

// FM-16: a piece comes back as it went in, read against the reference its
// manifest names it by.
#[test]
fn a_piece_round_trips() {
    let piece = second_piece();
    let payload = piece_payload(&piece);
    let decoded = decode_piece(
        &payload,
        &name_key(),
        &reference(&piece, &payload, HEAD),
        None,
    )
    .expect("the piece reads back");
    assert_eq!(decoded, piece);
}

// FM-16: a manifest comes back as it went in — the checkpoint with its live
// Keyring segments, the Library name, and each piece's first path, name and
// Entry count — and carries no Container and no Entry of its own.
#[test]
fn a_manifest_round_trips() {
    let manifest = manifest();
    let payload = encode(&manifest).expect("the manifest encodes");
    assert_eq!(
        decoded_manifest(&payload, ControlObjectKind::IndexSnapshot),
        manifest
    );

    let fields = body_map(&payload, &field_numbers::INDEX_SNAPSHOT);
    let keys: Vec<&str> = fields
        .iter()
        .map(|(key, _)| key.as_text().expect("keys are names"))
        .collect();
    for absent in [
        "containers",
        "entries",
        "keyring_generation",
        "keyring_replica_count",
        "keyring_set_digest",
    ] {
        assert!(!keys.contains(&absent), "a manifest carries {absent}");
    }
    assert_eq!(
        manifest.pieces()[0].object_name().to_string(),
        format!("piece-{EARLIER}-{}.cfrt", manifest.pieces()[0].digest()),
    );
}

// FM-16, MR-2: the activation Snapshot is a manifest too, carrying the two
// activation fields beside it.
#[test]
fn an_activation_manifest_round_trips() {
    let manifest = IndexSnapshotManifest::new(
        checkpoint(segments()),
        pieces_written_at_head(),
        activation(),
    )
    .expect("a fixture lists its pieces in path order");
    assert_eq!(
        manifest.control_object_kind(),
        ControlObjectKind::ActivationSnapshot
    );
    let payload = encode(&manifest).expect("the manifest encodes");
    assert_eq!(
        decoded_manifest(&payload, ControlObjectKind::ActivationSnapshot),
        manifest
    );
    // And an ordinary kind carrying the activation fields is refused.
    assert!(matches!(
        decode_checkpoint(&payload, ControlObjectKind::IndexSnapshot, generation(HEAD)),
        Err(Error::ActivationFieldOnOrdinarySnapshot { .. })
    ));
}

// FM-16: a manifest and its pieces assemble into the whole Library, the Pack
// whose Entries span the two pieces listed once.
#[test]
fn a_manifest_and_its_pieces_assemble_into_the_library() {
    let manifest = manifest();
    let snapshot =
        assemble(&manifest, vec![first_piece(), second_piece()]).expect("the pieces assemble");
    let ids: Vec<u8> = snapshot
        .content
        .containers()
        .iter()
        .map(|container| container.id.as_bytes()[0])
        .collect();
    assert_eq!(ids, [0x21, 0x33, 0x40]);
    assert_eq!(snapshot.content.entries().len(), 4);
    assert_eq!(snapshot.content.checkpoint(), manifest.checkpoint());
    assert_eq!(snapshot.content.library_name(), manifest.library_name());
    assert_eq!(snapshot.activation, None);
}

// FM-16: a Library of no Entries has a manifest of no pieces.
#[test]
fn a_library_of_no_entries_has_a_manifest_of_no_pieces() {
    let manifest = IndexSnapshotManifest::new(
        checkpoint(LiveKeyringSegments::new(vec![segment(0)]).expect("one segment is in order")),
        Vec::new(),
        None,
    )
    .expect("an empty list is in order");
    let payload = encode(&manifest).expect("the manifest encodes");
    let decoded = decoded_manifest(&payload, ControlObjectKind::IndexSnapshot);
    let snapshot = assemble(&decoded, Vec::new()).expect("no pieces assemble");
    assert!(snapshot.content.entries().is_empty());
    assert!(snapshot.content.containers().is_empty());
}
