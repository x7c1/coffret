use coffret_model::EntryPath;

use super::{digest, SnapshotPiece, SCHEMA};
use crate::control::cbor::{read_body, Fields, SCHEMA_FIELD};
use crate::control::snapshot_parts::read_catalog;
use crate::control::{ControlPayload, PieceReference};
use crate::error::{Error, MalformedDetail, Result};
use crate::field_numbers;
use crate::purpose_key::PurposeKey;

/// Parses a piece of an Index Snapshot out of the payload a control object of
/// kind `0x05` carried, as the piece `reference` names in its manifest
/// (spec: FM-16).
///
/// `next` is the path the manifest's next piece starts at, and `None` for its
/// last piece. The piece is refused unless it is the one `reference` names and
/// holds the range the manifest gives it:
///
/// - its content digests under `name_key` to the digest `reference` names it
///   by ([`Error::PieceDigestMismatch`]), which is what makes the name and the
///   manifest's list a commitment to the content;
/// - it is a piece at all: Containers in ID order, each holding one of its
///   Entries, Entries in Entry Path order, none naming a Container it does not
///   list, none naming one Entry twice ([`SnapshotPiece::new`]);
/// - it holds as many Entries as `reference` says
///   ([`Error::PieceEntryCountMismatch`]), its first Entry is at the path the
///   range starts at, and none is at or past `next`
///   ([`Error::PieceEntryOutsideRange`]).
///
/// That the piece's generation is the one its name carries is the framing's to
/// check, as for every control object (spec: FM-12).
pub fn decode(
    payload: &ControlPayload,
    name_key: &PurposeKey,
    reference: &PieceReference,
    next: Option<&EntryPath>,
) -> Result<SnapshotPiece> {
    let computed = digest(name_key, payload)?;
    if computed != reference.digest() {
        return Err(Error::PieceDigestMismatch {
            stated: reference.digest().into(),
            computed: computed.into(),
        });
    }

    let value = read_body(
        &payload.body,
        malformed_detail,
        &field_numbers::INDEX_SNAPSHOT_PIECE,
    )?;
    let fields = Fields::of(&value, malformed)?;
    let schema = fields.uint(SCHEMA_FIELD)?;
    if schema < SCHEMA {
        return Err(Error::UnsupportedSnapshotPieceSchema { schema });
    }
    let (containers, entries) = read_catalog(&fields, malformed, malformed_detail)?;
    let piece = SnapshotPiece::new(containers, entries)?;
    check_range(&piece, reference, next)?;
    Ok(piece)
}

/// Holds `piece` to the range its manifest gives it: `reference`'s Entry count,
/// its first Entry at the path the range starts at, and every Entry before
/// `next` (spec: FM-16).
///
/// The Entries are in path order already ([`SnapshotPiece::new`]), so the
/// first and the last are all that need comparing.
pub(in crate::control) fn check_range(
    piece: &SnapshotPiece,
    reference: &PieceReference,
    next: Option<&EntryPath>,
) -> Result<()> {
    let entries = piece.entries();
    let found = entries.len() as u64;
    if found != reference.entry_count() {
        return Err(Error::PieceEntryCountMismatch {
            stated: reference.entry_count(),
            found,
        });
    }
    if entries[0].path() != reference.first_path() {
        return Err(Error::PieceEntryOutsideRange { entry: 0 });
    }
    if let Some(next) = next {
        let last = entries.len() - 1;
        if entries[last].path().as_str() >= next.as_str() {
            return Err(Error::PieceEntryOutsideRange { entry: last });
        }
    }
    Ok(())
}

/// What a field of the wrong shape in this schema is reported as.
fn malformed(detail: String) -> Error {
    malformed_detail(MalformedDetail::Written(detail))
}

/// The same variant over either provenance of its detail.
fn malformed_detail(detail: MalformedDetail) -> Error {
    Error::MalformedSnapshotPiece { detail }
}
