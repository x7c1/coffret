//! Helpers shared by the Index Snapshot manifest's tests.

use coffret_model::{
    ContainerKind, ContainerSummary, ControlObjectKind, EntryLocation, EntryNumber,
    IndexCheckpoint, KeyringCommitment, LibraryName, LiveKeyringSegments,
};

use super::{decode_checkpoint, DecodedCheckpoint, IndexSnapshotManifest};
use crate::control::snapshot_piece::{digest, encode as encode_piece, SnapshotPiece};
use crate::control::testing::{container_id, deposited_at, entry, epoch, master_key, summary};
use crate::control::{ControlPayload, PieceReference, SnapshotActivation};
use crate::generations::generation;
use crate::purpose::Purpose;
use crate::purpose_key::PurposeKey;

/// The head the manifests here stand at.
pub(super) const HEAD: u64 = 7;

/// The generation the first piece was first written at, by an earlier
/// checkpoint than the one listing it.
pub(super) const EARLIER: u64 = 4;

pub(super) fn name_key() -> PurposeKey {
    PurposeKey::derive(&master_key(), Purpose::IndexSnapshotPieceName)
}

pub(super) fn located(seed: u8, number: u32, path: &str, offset: u64, size: u64) -> EntryLocation {
    EntryLocation {
        container_id: container_id(seed),
        entry_number: EntryNumber::new(u64::from(number)).expect("every u32 is an entry number"),
        entry: entry(path, offset, size),
        deposited_at: deposited_at(seed, number),
    }
}

/// The first of two pieces: an Entry of the Pack `0x40` and the one-file
/// Container `0x21`.
pub(super) fn first_piece() -> SnapshotPiece {
    SnapshotPiece::new(
        vec![
            summary(0x21, ContainerKind::OneFile),
            summary(0x40, ContainerKind::Pack),
        ],
        vec![
            located(0x40, 0, "albums/spring/a.jpg", 0, 100),
            located(0x21, 0, "books/atlas/page-001.png", 0, 200),
        ],
    )
    .expect("a fixture holds a piece")
}

/// The second piece: the other Entry of the Pack `0x40`, whose Entries span
/// both pieces, and an Entry of `0x33`.
pub(super) fn second_piece() -> SnapshotPiece {
    second_piece_with(summary(0x40, ContainerKind::Pack))
}

pub(super) fn second_piece_with(pack: ContainerSummary) -> SnapshotPiece {
    SnapshotPiece::new(
        vec![summary(0x33, ContainerKind::Pack), pack],
        vec![
            located(0x40, 1, "photos/2019/a.jpg", 100, 80),
            located(0x33, 0, "photos/2019/b.jpg", 0, 90),
        ],
    )
    .expect("a fixture holds a piece")
}

/// The reference a manifest names `piece` by, first written at `generation`.
pub(super) fn reference(
    piece: &SnapshotPiece,
    payload: &ControlPayload,
    generation: u64,
) -> PieceReference {
    PieceReference::new(
        piece.entries()[0].path().clone(),
        self::generation(generation),
        &digest(&name_key(), payload).expect("a piece digests"),
        piece.entries().len() as u64,
    )
    .expect("a fixture names a piece")
}

pub(super) fn piece_payload(piece: &SnapshotPiece) -> ControlPayload {
    encode_piece(piece, epoch(2)).expect("a piece encodes")
}

pub(super) fn segments() -> LiveKeyringSegments {
    LiveKeyringSegments::new(vec![segment(3), segment(5)])
        .expect("a fixture lists its segments in generation order")
}

pub(super) fn segment(number: u64) -> KeyringCommitment {
    KeyringCommitment::new(generation(number), 3, "beef").expect("a fixture holds a tuple")
}

pub(super) fn checkpoint(segments: LiveKeyringSegments) -> IndexCheckpoint<LiveKeyringSegments> {
    IndexCheckpoint::at_head(
        epoch(2),
        generation(HEAD),
        Some(format!("minted-{HEAD}")),
        segments,
    )
}

/// The manifest listing the two pieces, the first written by an earlier
/// checkpoint and the second by this one.
pub(super) fn manifest_with(segments: LiveKeyringSegments) -> IndexSnapshotManifest {
    IndexSnapshotManifest::new(
        checkpoint(segments),
        vec![
            reference(&first_piece(), &piece_payload(&first_piece()), EARLIER),
            reference(&second_piece(), &piece_payload(&second_piece()), HEAD),
        ],
        None,
    )
    .expect("a fixture lists its pieces in path order")
    .with_library_name(Some(
        LibraryName::parse("Photos").expect("a fixture names the Library"),
    ))
}

pub(super) fn manifest() -> IndexSnapshotManifest {
    manifest_with(segments())
}

pub(super) fn decoded_manifest(
    payload: &ControlPayload,
    kind: ControlObjectKind,
) -> IndexSnapshotManifest {
    match decode_checkpoint(payload, kind, generation(HEAD)).expect("the manifest reads back") {
        DecodedCheckpoint::Manifest(manifest) => manifest,
        other => panic!("a manifest reads back as one, got {other:?}"),
    }
}

/// The activation fields of a fixture activation Snapshot.
pub(super) fn activation() -> Option<SnapshotActivation> {
    Some(SnapshotActivation {
        base_head_generation: generation(HEAD - 1),
        activation_slot: None,
    })
}

/// The two pieces, both written for the checkpoint at `HEAD`.
pub(super) fn pieces_written_at_head() -> Vec<PieceReference> {
    vec![
        reference(&first_piece(), &piece_payload(&first_piece()), HEAD),
        reference(&second_piece(), &piece_payload(&second_piece()), HEAD),
    ]
}

/// The live segments a Library of one whole Keyring generation stands on.
fn single_segment(number: u64) -> LiveKeyringSegments {
    LiveKeyringSegments::single(segment(number))
}

/// The manifest of [`first_piece`] and [`second_piece`] at one whole Keyring
/// generation, for the case in the whole form's tests that holds the two forms
/// against each other.
pub(in crate::control) fn manifest_and_pieces_at_one_segment(
    number: u64,
) -> (IndexSnapshotManifest, Vec<SnapshotPiece>) {
    (
        manifest_with(single_segment(number)),
        vec![first_piece(), second_piece()],
    )
}
