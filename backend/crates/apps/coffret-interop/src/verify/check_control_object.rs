use coffret_format::{
    assemble_snapshot, decode_checkpoint, decode_control_object, decode_index_snapshot,
    decode_journal_record, decode_keyring, decode_segmented_journal_record, decode_snapshot_piece,
    keyring_set_digest, snapshot_piece_digest, DecodedCheckpoint, DecodedControlObject,
    IndexSnapshotManifest, Purpose, PurposeKey,
};
use coffret_model::{ControlObjectKind, ControlObjectName, KeyTable, KeyringSelection, MasterKey};

use crate::fixture_set::FixtureReader;
use crate::manifest::{check_cbor_map, ControlObjectFixture};
use crate::{Error, Result, Step};

use super::same;

/// Opens one control object and checks it against what the manifest states,
/// returning the manifest of an Index Snapshot it held, for the check across
/// fixtures that reads its pieces ([`check_pieces`]).
pub(super) fn check_control_object(
    reader: &FixtureReader,
    master_key: &MasterKey,
    fixture: &ControlObjectFixture,
) -> Result<Option<IndexSnapshotManifest>> {
    let kind = ControlObjectKind::from(fixture.kind);
    let key = PurposeKey::derive(master_key, Purpose::of_control_object(kind));

    let bytes = reader.read(&fixture.file)?;
    // Opening is where FM-11's payload padding is checked too: the plaintext
    // has to be the CBOR map carried to its Padmé bucket with zeros. A set
    // written by an implementation that skipped the padding stops the exchange
    // here rather than travelling on with the size it leaks.
    //
    // The manifest states no length for the payload, and could not usefully:
    // the two implementations spell and order a map's entries as they please
    // (`check_cbor_map`), so the map length a writer landed on is the writer's
    // own and not something this side derives from the fields the manifest
    // states.
    let opened = decode_control_object(&bytes, &fixture.object_name, &key)
        .map_err(Error::format(Step::OpeningControlObject))?;

    same("kind", &opened.kind, &kind)?;
    same("generation", &opened.generation, &fixture.generation()?)?;
    same("replica", &opened.replica, &fixture.replica()?)?;
    same(
        "master_key_epoch",
        &opened.payload.master_key_epoch,
        &fixture.master_key_epoch()?,
    )?;
    check_cbor_map(
        &opened.payload.body,
        &fixture.body,
        coffret_format::field_numbers::payload_map(kind),
    )?;
    check_payload_schema(master_key, &opened, &fixture.object_name)
}

/// Reads the payload again through the schema its kind owns.
///
/// The field-by-field check above proves the two implementations agree on the
/// map. This proves the map is one this side can actually make its kind's
/// content out of: the canonical orders hold, every `container` index names a
/// Container the payload lists, a Snapshot checkpoints the head its own name is
/// for (spec: CK-10), the activation fields agree with the kind in the
/// authenticated header, and every Keyring element maps its Container to
/// exactly one thing (spec: FM-15, FM-16, FM-17). A body that matched the
/// manifest field for field but arrived in the wrong order would pass the check
/// above and fail here, which is exactly the disagreement those orders exist to
/// prevent.
///
/// A Keyring is checked once further, because one of its values is not in its
/// payload at all: the `set_digest` its name carries is recomputed from the
/// key table this side decoded and held against that name
/// (spec: FM-17, FM-12, KL-1). That is the only expectation in the exchange the
/// manifest states outside the body — and it has to be, since a payload
/// carrying its own digest would have the digest cover itself.
///
/// A record and a Snapshot are read through the reader of both their forms,
/// and one of the whole form through that form's own reader as well, so the exchange
/// holds both readers to the forms each takes (spec: FM-15, FM-16). A piece's
/// digest is not in its payload either: it is recomputed under the piece-name
/// key and held against the name, as a replica's `set_digest` is
/// (spec: FM-12, FM-16). What a piece holds against the range its manifest
/// gives it is [`check_pieces`]'s, since that needs the manifest.
fn check_payload_schema(
    master_key: &MasterKey,
    opened: &DecodedControlObject,
    object_name: &str,
) -> Result<Option<IndexSnapshotManifest>> {
    match opened.kind {
        ControlObjectKind::Journal => {
            let record = decode_segmented_journal_record(&opened.payload, opened.generation)
                .map_err(Error::format(Step::ReadingJournalRecord))?;
            if let KeyringSelection::Whole(_) = record.keyring() {
                decode_journal_record(&opened.payload, opened.generation)
                    .map_err(Error::format(Step::ReadingJournalRecord))?;
            }
        }
        ControlObjectKind::IndexSnapshot | ControlObjectKind::ActivationSnapshot => {
            match decode_checkpoint(&opened.payload, opened.kind, opened.generation)
                .map_err(Error::format(Step::ReadingIndexSnapshot))?
            {
                DecodedCheckpoint::Whole(_) => {
                    decode_index_snapshot(&opened.payload, opened.kind, opened.generation)
                        .map_err(Error::format(Step::ReadingIndexSnapshot))?;
                }
                DecodedCheckpoint::Manifest(manifest) => return Ok(Some(manifest)),
            }
        }
        ControlObjectKind::Keyring => {
            let key_table =
                decode_keyring(&opened.payload).map_err(Error::format(Step::ReadingKeyring))?;
            check_set_digest(&key_table, object_name)?;
        }
        ControlObjectKind::IndexSnapshotPiece => {
            let stated = ControlObjectName::parse(object_name)
                .map_err(Error::model(Step::ParsingPieceName))?
                .piece_digest()
                .map(str::to_owned)
                .ok_or(Error::NoPieceDigest)?;
            let computed = snapshot_piece_digest(&name_key(master_key), &opened.payload)
                .map_err(Error::format(Step::DigestingSnapshotPiece))?;
            if computed != stated {
                return Err(Error::Format {
                    step: Step::DigestingSnapshotPiece,
                    cause: coffret_format::Error::PieceDigestMismatch {
                        stated: stated.into(),
                        computed: computed.into(),
                    },
                });
            }
        }
    }
    Ok(None)
}

/// Reads the pieces a manifest lists out of the set, each against the range
/// the manifest gives it, and assembles them into the Snapshot they hold
/// (spec: FM-16).
///
/// This is where a piece is held to its range, its Entry count, and its
/// agreement with the other pieces on the Containers they share — none of
/// which one piece's payload says alone.
pub(super) fn check_pieces(
    reader: &FixtureReader,
    master_key: &MasterKey,
    fixtures: &[ControlObjectFixture],
    manifest: &IndexSnapshotManifest,
) -> Result<()> {
    let key = PurposeKey::derive(
        master_key,
        Purpose::of_control_object(ControlObjectKind::IndexSnapshotPiece),
    );
    let name_key = name_key(master_key);
    let mut pieces = Vec::new();
    for (index, reference) in manifest.pieces().iter().enumerate() {
        let name = reference.object_name().to_string();
        let fixture = fixtures
            .iter()
            .find(|fixture| fixture.object_name == name)
            .ok_or_else(|| Error::PieceUnlisted { name: name.clone() })?;
        let bytes = reader.read(&fixture.file)?;
        let opened = decode_control_object(&bytes, &name, &key)
            .map_err(Error::format(Step::OpeningControlObject))?;
        pieces.push(
            decode_snapshot_piece(
                &opened.payload,
                &name_key,
                reference,
                manifest.range_end(index),
            )
            .map_err(Error::format(Step::ReadingSnapshotPiece))?,
        );
    }
    assemble_snapshot(manifest, pieces).map_err(Error::format(Step::AssemblingSnapshot))?;
    Ok(())
}

/// The key a piece's digest is taken under (spec: KD-4).
fn name_key(master_key: &MasterKey) -> PurposeKey {
    PurposeKey::derive(master_key, Purpose::IndexSnapshotPieceName)
}

/// Holds the digest of a decoded key table against the one its name states.
fn check_set_digest(key_table: &KeyTable, object_name: &str) -> Result<()> {
    let stated = ControlObjectName::parse(object_name)
        .map_err(Error::model(Step::ParsingReplicaName))?
        .set_digest()
        .map(str::to_owned)
        .ok_or(Error::NoSetDigest)?;
    let computed = keyring_set_digest(key_table).map_err(Error::format(Step::DigestingKeyTable))?;
    if computed != stated {
        return Err(Error::SetDigestDiffers { computed, stated });
    }
    Ok(())
}
