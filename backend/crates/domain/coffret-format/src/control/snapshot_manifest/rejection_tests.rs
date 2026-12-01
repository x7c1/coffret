//! What a reader refuses of an Index Snapshot manifest and its pieces
//! (spec: FM-11, FM-12, FM-16).

use ciborium::Value;
use coffret_model::{ContainerKind, ControlObjectKind, ControlObjectName};

use super::testing::{
    activation, checkpoint, first_piece, located, manifest, name_key, piece_payload,
    pieces_written_at_head, reference, second_piece, second_piece_with, segments, EARLIER, HEAD,
};
use super::{assemble, decode_checkpoint, encode, IndexSnapshotManifest};
use crate::control::snapshot_piece::{decode as decode_piece, digest, SnapshotPiece};
use crate::control::testing::{
    array, body_map, container_id, epoch, field, master_key, summary, with_body_map,
};
use crate::control::{
    decode_control_object, encode_control_object, ControlEncodeRequest, PieceReference,
};
use crate::entry_paths::entry_path;
use crate::error::Error;
use crate::field_numbers;
use crate::generations::generation;
use crate::purpose::Purpose;
use crate::purpose_key::PurposeKey;

// FM-13, FM-16: a rotation writes every piece of the new epoch for the
// activation Snapshot, so an activation listing a piece an earlier checkpoint
// wrote is refused, written or read; an ordinary manifest lists one freely.
#[test]
fn an_activation_manifest_listing_an_earlier_piece_is_refused() {
    let earlier = manifest().pieces().to_vec();
    assert_eq!(earlier[0].generation(), generation(EARLIER));
    assert!(matches!(
        IndexSnapshotManifest::new(checkpoint(segments()), earlier.clone(), activation()),
        Err(Error::ActivationListsEarlierPiece { piece: 0, .. })
    ));

    // The same list in an activation's payload, as a writer that skipped the
    // check would spell it, is refused by the reader too.
    let ordinary = IndexSnapshotManifest::new(checkpoint(segments()), earlier, None)
        .expect("an ordinary manifest lists an earlier piece");
    let activating = IndexSnapshotManifest::new(
        checkpoint(segments()),
        pieces_written_at_head(),
        activation(),
    )
    .expect("an activation lists the pieces written for it");
    let mut fields = body_map(
        &encode(&activating).expect("the manifest encodes"),
        &field_numbers::INDEX_SNAPSHOT,
    );
    let mut ordinary_fields = body_map(
        &encode(&ordinary).expect("the manifest encodes"),
        &field_numbers::INDEX_SNAPSHOT,
    );
    *array(&mut fields, "pieces") = array(&mut ordinary_fields, "pieces").clone();
    let payload = with_body_map(epoch(2), fields, &field_numbers::INDEX_SNAPSHOT);
    assert!(matches!(
        decode_checkpoint(
            &payload,
            ControlObjectKind::ActivationSnapshot,
            generation(HEAD)
        ),
        Err(Error::ActivationListsEarlierPiece { piece: 0, .. })
    ));
}

// FM-16: a Container whose Entries span two pieces appears in each with
// identical content, so two pieces recording it differently are refused.
#[test]
fn two_pieces_disagreeing_on_a_shared_container_are_refused() {
    let mut pack = summary(0x40, ContainerKind::Pack);
    pack.object_ref = None;
    let result = assemble(&manifest(), vec![first_piece(), second_piece_with(pack)]);
    assert!(
        matches!(
            result,
            Err(Error::PiecesDisagreeOnContainer { container_id: id }) if id == container_id(0x40)
        ),
        "{result:?}"
    );
}

#[test]
fn a_manifest_is_assembled_from_one_piece_per_element() {
    let result = assemble(&manifest(), vec![first_piece()]);
    assert!(
        matches!(
            result,
            Err(Error::PiecesDoNotMatchManifest {
                listed: 2,
                given: 1
            })
        ),
        "{result:?}"
    );
}

// FM-16: a piece's Entries are in path order, and a reader verifies that
// rather than sorting them.
#[test]
fn a_piece_whose_entries_are_out_of_path_order_is_refused() {
    let mut fields = body_map(
        &piece_payload(&first_piece()),
        &field_numbers::INDEX_SNAPSHOT_PIECE,
    );
    array(&mut fields, "entries").reverse();
    let payload = with_body_map(epoch(2), fields, &field_numbers::INDEX_SNAPSHOT_PIECE);
    // Named by its own digest, so that the order is what is refused.
    let reference = PieceReference::new(
        entry_path("books/atlas/page-001.png"),
        generation(HEAD),
        &digest(&name_key(), &payload).expect("a piece digests"),
        2,
    )
    .expect("a fixture names a piece");
    let result = decode_piece(&payload, &name_key(), &reference, None);
    assert!(
        matches!(
            result,
            Err(Error::ControlPayloadOutOfOrder {
                array: "entries",
                index: 1
            })
        ),
        "{result:?}"
    );
}

// FM-16: a piece holds the range its manifest gives it — from the path it
// starts at to the path the next piece starts at.
#[test]
fn a_piece_whose_entries_fall_outside_its_range_is_refused() {
    let piece = second_piece();
    let payload = piece_payload(&piece);
    let reference = reference(&piece, &payload, HEAD);

    // The next piece starts at this piece's last Entry.
    let result = decode_piece(
        &payload,
        &name_key(),
        &reference,
        Some(&entry_path("photos/2019/b.jpg")),
    );
    assert!(
        matches!(result, Err(Error::PieceEntryOutsideRange { entry: 1 })),
        "{result:?}"
    );

    // The range starts before this piece's first Entry.
    let elsewhere = PieceReference::new(
        entry_path("photos/2019"),
        generation(HEAD),
        reference.digest(),
        2,
    )
    .expect("a fixture names a piece");
    let result = decode_piece(&payload, &name_key(), &elsewhere, None);
    assert!(
        matches!(result, Err(Error::PieceEntryOutsideRange { entry: 0 })),
        "{result:?}"
    );

    // And it holds as many Entries as the manifest says.
    let miscounted = PieceReference::new(
        piece.entries()[0].path().clone(),
        generation(HEAD),
        reference.digest(),
        3,
    )
    .expect("a fixture names a piece");
    let result = decode_piece(&payload, &name_key(), &miscounted, None);
    assert!(
        matches!(
            result,
            Err(Error::PieceEntryCountMismatch {
                stated: 3,
                found: 2
            })
        ),
        "{result:?}"
    );
}

// FM-12, FM-16: the digest a manifest names a piece by is the digest of its
// content, so a piece presented for another's reference is refused.
#[test]
fn a_piece_that_is_not_the_one_its_manifest_names_is_refused() {
    let first = piece_payload(&first_piece());
    let reference = reference(&second_piece(), &piece_payload(&second_piece()), HEAD);
    let result = decode_piece(&first, &name_key(), &reference, None);
    assert!(
        matches!(result, Err(Error::PieceDigestMismatch { ref stated, .. }) if &**stated == reference.digest()),
        "{result:?}"
    );
}

// FM-16: a piece lists the Containers its Entries belong to and no others.
#[test]
fn a_piece_listing_a_container_none_of_its_entries_belongs_to_is_refused() {
    let mut fields = body_map(
        &piece_payload(&first_piece()),
        &field_numbers::INDEX_SNAPSHOT_PIECE,
    );
    let extra = body_map(
        &piece_payload(
            &SnapshotPiece::new(
                vec![summary(0x99, ContainerKind::OneFile)],
                vec![located(0x99, 0, "zz", 0, 1)],
            )
            .expect("a fixture holds a piece"),
        ),
        &field_numbers::INDEX_SNAPSHOT_PIECE,
    );
    let mut extra = extra;
    let unreferenced = array(&mut extra, "containers")[0].clone();
    array(&mut fields, "containers").push(unreferenced);
    let payload = with_body_map(epoch(2), fields, &field_numbers::INDEX_SNAPSHOT_PIECE);
    let reference = PieceReference::new(
        entry_path("albums/spring/a.jpg"),
        generation(HEAD),
        &digest(&name_key(), &payload).expect("a piece digests"),
        2,
    )
    .expect("a fixture names a piece");
    let result = decode_piece(&payload, &name_key(), &reference, None);
    assert!(
        matches!(
            result,
            Err(Error::PieceContainerUnreferenced { container: 2 })
        ),
        "{result:?}"
    );
}

// FM-16: the pieces are in the order of the path each starts at, strictly, so
// no two ranges overlap — whoever builds the list, and whatever the payload
// carries.
#[test]
fn a_manifest_whose_pieces_are_out_of_order_or_overlap_is_refused() {
    let pieces = manifest().pieces().to_vec();
    let reversed = vec![pieces[1].clone(), pieces[0].clone()];
    assert!(matches!(
        IndexSnapshotManifest::new(checkpoint(segments()), reversed, None),
        Err(Error::ControlPayloadOutOfOrder {
            array: "pieces",
            index: 1
        })
    ));
    let overlapping = vec![pieces[0].clone(), pieces[0].clone()];
    assert!(matches!(
        IndexSnapshotManifest::new(checkpoint(segments()), overlapping, None),
        Err(Error::ControlPayloadOutOfOrder {
            array: "pieces",
            index: 1
        })
    ));

    let payload = encode(&manifest()).expect("the manifest encodes");
    let mut fields = body_map(&payload, &field_numbers::INDEX_SNAPSHOT);
    array(&mut fields, "pieces").reverse();
    let reordered = with_body_map(epoch(2), fields, &field_numbers::INDEX_SNAPSHOT);
    let result = decode_checkpoint(
        &reordered,
        ControlObjectKind::IndexSnapshot,
        generation(HEAD),
    );
    assert!(
        matches!(
            result,
            Err(Error::ControlPayloadOutOfOrder {
                array: "pieces",
                index: 1
            })
        ),
        "{result:?}"
    );
}

// FM-13, FM-16: a checkpoint lists the pieces it or an earlier one wrote.
#[test]
fn a_manifest_listing_a_piece_written_after_it_is_refused() {
    let piece = first_piece();
    let later = reference(&piece, &piece_payload(&piece), HEAD + 1);
    let result = IndexSnapshotManifest::new(checkpoint(segments()), vec![later], None);
    assert!(
        matches!(
            result,
            Err(Error::PieceNewerThanCheckpoint { piece: 0, .. })
        ),
        "{result:?}"
    );
}

// FM-16: the live Keyring segments are in generation order.
#[test]
fn a_manifest_whose_segments_are_out_of_order_is_refused() {
    let payload = encode(&manifest()).expect("the manifest encodes");
    let mut fields = body_map(&payload, &field_numbers::INDEX_SNAPSHOT);
    array(&mut fields, "keyring_segments").reverse();
    let reordered = with_body_map(epoch(2), fields, &field_numbers::INDEX_SNAPSHOT);
    let result = decode_checkpoint(
        &reordered,
        ControlObjectKind::IndexSnapshot,
        generation(HEAD),
    );
    assert!(
        matches!(
            result,
            Err(Error::ControlPayloadOutOfOrder {
                array: "keyring_segments",
                index: 1
            })
        ),
        "{result:?}"
    );
}

// FM-9, FM-16: the pieces and the segments are must-understand, so every
// manifest names 6 in `required_schema`; one naming more needs a newer build,
// and one naming less, or none, is malformed.
#[test]
fn a_manifest_names_the_schema_its_reader_needs() {
    let payload = encode(&manifest()).expect("the manifest encodes");
    let mut fields = body_map(&payload, &field_numbers::INDEX_SNAPSHOT);
    assert_eq!(*field(&mut fields, "required_schema"), Value::from(6u64));

    *field(&mut fields, "required_schema") = Value::from(7u64);
    let newer = with_body_map(epoch(2), fields.clone(), &field_numbers::INDEX_SNAPSHOT);
    assert!(matches!(
        decode_checkpoint(&newer, ControlObjectKind::IndexSnapshot, generation(HEAD)),
        Err(Error::IndexSnapshotNeedsNewerBuild {
            required: 7,
            implemented: 6,
            ..
        })
    ));

    fields.retain(|(key, _)| key.as_text() != Some("required_schema"));
    let unnamed = with_body_map(epoch(2), fields, &field_numbers::INDEX_SNAPSHOT);
    assert!(matches!(
        decode_checkpoint(&unnamed, ControlObjectKind::IndexSnapshot, generation(HEAD)),
        Err(Error::MalformedIndexSnapshot { .. })
    ));
}

// FM-16, CK-10: a manifest checkpoints the head its name is for.
#[test]
fn a_manifest_presented_for_another_head_is_refused() {
    let payload = encode(&manifest()).expect("the manifest encodes");
    let result = decode_checkpoint(
        &payload,
        ControlObjectKind::IndexSnapshot,
        generation(HEAD + 1),
    );
    assert!(
        matches!(result, Err(Error::SnapshotCheckpointsAnotherHead { .. })),
        "{result:?}"
    );
}

// FM-11, FM-12: a piece is its own kind under its own name, so a piece
// presented under the name of another role, and an object of another kind
// presented under a piece's name, are refused before the payload is opened.
#[test]
fn a_piece_and_a_checkpoint_are_not_taken_for_each_other() {
    let piece = first_piece();
    let payload = piece_payload(&piece);
    let piece_name = reference(&piece, &payload, HEAD).object_name().clone();
    let piece_key = PurposeKey::derive(
        &master_key(),
        Purpose::of_control_object(ControlObjectKind::IndexSnapshotPiece),
    );
    let object = encode_control_object(&ControlEncodeRequest::new(
        &piece_name,
        ControlObjectKind::IndexSnapshotPiece,
        &piece_key,
        &payload,
    ))
    .expect("a piece is framed under its own name");
    let opened = decode_control_object(object.bytes(), &piece_name.to_string(), &piece_key)
        .expect("a piece opens under its own name");
    assert_eq!(opened.kind, ControlObjectKind::IndexSnapshotPiece);
    assert_eq!(opened.generation, generation(HEAD));

    let checkpoint_name = ControlObjectName::index_snapshot(generation(HEAD));
    let result = decode_control_object(object.bytes(), &checkpoint_name.to_string(), &piece_key);
    assert!(
        matches!(
            result,
            Err(Error::ControlObjectKindNotAdmitted {
                kind: ControlObjectKind::IndexSnapshotPiece,
                ..
            })
        ),
        "{result:?}"
    );

    let manifest_key = PurposeKey::derive(
        &master_key(),
        Purpose::of_control_object(ControlObjectKind::IndexSnapshot),
    );
    let manifest = encode_control_object(&ControlEncodeRequest::new(
        &checkpoint_name,
        ControlObjectKind::IndexSnapshot,
        &manifest_key,
        &encode(&manifest()).expect("the manifest encodes"),
    ))
    .expect("a manifest is framed under its checkpoint's name");
    let result = decode_control_object(manifest.bytes(), &piece_name.to_string(), &manifest_key);
    assert!(
        matches!(
            result,
            Err(Error::ControlObjectKindNotAdmitted {
                kind: ControlObjectKind::IndexSnapshot,
                ..
            })
        ),
        "{result:?}"
    );
}

// FM-16: a Snapshot of schema 4 or 5 is a whole-Library Snapshot — one object
// carrying every Entry and one Keyring tuple — which is a form this build no
// longer reads. It is refused as a schema below the lowest one read, under
// either Snapshot kind, never read as a manifest with its pieces missing.
#[test]
fn a_whole_library_snapshot_is_refused() {
    for schema in [4u64, 5] {
        let whole = with_body_map(
            epoch(2),
            vec![
                (Value::Text("schema".to_owned()), Value::from(schema)),
                (Value::Text("head_generation".to_owned()), Value::from(HEAD)),
                (
                    Value::Text("journal_generation".to_owned()),
                    Value::from(HEAD),
                ),
                (
                    Value::Text("keyring_generation".to_owned()),
                    Value::from(3u64),
                ),
                (
                    Value::Text("keyring_replica_count".to_owned()),
                    Value::from(3u64),
                ),
                (
                    Value::Text("keyring_set_digest".to_owned()),
                    Value::Text("beef".to_owned()),
                ),
                (
                    Value::Text("containers".to_owned()),
                    Value::Array(Vec::new()),
                ),
                (Value::Text("entries".to_owned()), Value::Array(Vec::new())),
            ],
            &field_numbers::INDEX_SNAPSHOT,
        );
        for kind in [
            ControlObjectKind::IndexSnapshot,
            ControlObjectKind::ActivationSnapshot,
        ] {
            let result = decode_checkpoint(&whole, kind, generation(HEAD));
            assert!(
                matches!(
                    result,
                    Err(Error::UnsupportedIndexSnapshotSchema { schema: found }) if found == schema
                ),
                "schema {schema}, {kind:?}: {result:?}"
            );
            let said = result.expect_err("refused").to_string();
            assert!(said.contains("no longer reads"), "{said}");
        }
    }
}
