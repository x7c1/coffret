//! How long a control object of each kind may be.
//!
//! That each kind carries a ceiling, what the three are, and why a reader holds
//! a declared length against one before the tag is checked, is the register's
//! (spec: FM-11). What is here is why each number is the one it is.
//!
//! They are format decisions and live beside the payload schemas they bound:
//! what a Keyring costs per Container and what a Snapshot costs per Entry are
//! FM-17's and FM-16's answers, not a transport's.
//!
//! Being format decisions, they are also not this implementation's to choose:
//! the TypeScript implementation of FM-11 states the same numbers, and
//! its `controlObject.test.ts` reads the constants below out of this file to
//! hold the two in agreement. Keep each spelled as a product of plain integer
//! literals; renaming one, or writing a value as anything else — `1 << 28`,
//! say — fails that case rather than passing silently.

use coffret_model::{ControlObjectKind, ControlObjectName};

use crate::error::{Error, Result};

/// The longest Journal record this build reads or writes (spec: FM-11, FM-15).
///
/// A record carries one commit's additions, and an addition carries the whole
/// entry table of the Container it adds — which is what lets a device replay a
/// record without opening a Container (spec: CP-11). So a record is sized by the
/// batch and not by the Library, and the largest batch is an initial import: one
/// `freeze` invocation over a whole folder tree.
///
/// At the ~120 bytes an Entry costs in a catalog payload (the design budget
/// FM-16's schema is measured against, and FM-15 spells the same entry map),
/// 256 MiB is a single commit of roughly two million Entries. A batch that size
/// is already a run of many hours; one past it is not a batch this format was
/// shaped for.
pub(super) const MAX_JOURNAL_RECORD_LEN: u64 = 256 * 1024 * 1024;

/// The longest Index Snapshot this build reads or writes, ordinary or
/// activation (spec: FM-11, FM-16).
///
/// The Snapshot is the one payload that grows with the whole Library rather than
/// with a batch, and a device whose Index is older than the newest checkpoint
/// fetches one entire (spec: CK-9). At the schema's 120-byte design budget per
/// Entry, 512 MiB is a Library of some four million Entries — for a photo and
/// book collection, a decade of it several times over.
///
/// The ceiling is where the whole form's shape gives out rather than where a
/// number looked round, and a Library past it needs a checkpoint read in
/// pieces: the manifest and its pieces (spec: FM-16), whose own ceilings are
/// [`MAX_INDEX_SNAPSHOT_MANIFEST_LEN`] and [`MAX_INDEX_SNAPSHOT_PIECE_LEN`].
///
/// It stays the kind's ceiling while a reader still takes a whole Snapshot,
/// which the kind's `idx-` and `head-` names lead to beside a manifest: the
/// kind byte does not say which of the two forms an object is, so a reader
/// holds an object of the kind to the larger of their ceilings until the whole
/// form is no longer read.
pub(super) const MAX_INDEX_SNAPSHOT_LEN: u64 = 512 * 1024 * 1024;

/// The longest Index Snapshot manifest this build writes, ordinary or
/// activation (spec: FM-11, FM-16).
///
/// A manifest lists one element per piece and one per live Keyring segment, a
/// hundred-odd bytes each, so it grows with the Library divided by the size a
/// writer cuts its pieces at. At the ~2,000 Entries a piece is cut at, 16 MiB
/// lists some hundred thousand pieces: a Library of two hundred million
/// Entries, fifty times what the whole form's ceiling allows.
///
/// A writer holds every manifest to this. A reader holds an object of the kind
/// to [`MAX_INDEX_SNAPSHOT_LEN`] while it still reads the whole form, for the
/// reason given there.
pub(super) const MAX_INDEX_SNAPSHOT_MANIFEST_LEN: u64 = 16 * 1024 * 1024;

/// The longest piece of an Index Snapshot this build reads or writes
/// (spec: FM-11, FM-16).
///
/// A piece holds a contiguous range of Entries and the Containers they belong
/// to, and how many Entries a writer puts in one is the writer's parameter, not
/// the format's (~2,000, some 240 KB). 16 MiB is some hundred and forty
/// thousand Entries at the 120-byte design budget per Entry: seventy times the
/// size a writer aims at, and room for a range whose Containers are many.
pub(super) const MAX_INDEX_SNAPSHOT_PIECE_LEN: u64 = 16 * 1024 * 1024;

/// The longest Keyring replica this build reads or writes (spec: FM-11, FM-17).
///
/// A Keyring maps every current Container to an envelope or a key-lost marker,
/// so it grows with the Container count — Containers, not Entries, which is why
/// its ceiling is the lowest of the three. At the ~110 bytes per Container the
/// schema is measured against, 64 MiB maps some six hundred thousand
/// Containers; at the gigabyte-scale Pack the size target aims for (spec: PK-5),
/// that is a Library measured in hundreds of terabytes.
///
/// Every generation is stored R times over and rewritten whole at each rotation
/// (spec: KL-8, MR-1), so this is also the one ceiling that bounds what a
/// rotation reads and writes repeatedly.
pub(super) const MAX_KEYRING_LEN: u64 = 64 * 1024 * 1024;

/// The longest object of one kind, header and tag included.
pub const fn max_control_object_len(kind: ControlObjectKind) -> u64 {
    match kind {
        ControlObjectKind::Journal => MAX_JOURNAL_RECORD_LEN,
        ControlObjectKind::Keyring => MAX_KEYRING_LEN,
        // An activation Snapshot is a Snapshot with two fields more (spec:
        // FM-16), so one envelope covers both kinds.
        ControlObjectKind::IndexSnapshot | ControlObjectKind::ActivationSnapshot => {
            MAX_INDEX_SNAPSHOT_LEN
        }
        ControlObjectKind::IndexSnapshotPiece => MAX_INDEX_SNAPSHOT_PIECE_LEN,
    }
}

/// The longest object a name may lead to, before its kind is known.
///
/// A reader asks this of the *name*, because that is all it has when it decides
/// how many bytes it is willing to take in: the kind rides in the header, and
/// the header is inside the answer. A name admits one kind or two (spec: FM-12),
/// and the answer is the larger of what it admits — refusing on the name alone
/// would refuse a legitimate object of the other kind.
pub fn max_control_object_len_at(name: &ControlObjectName) -> u64 {
    ControlObjectKind::ALL
        .iter()
        .filter(|kind| name.admits(**kind))
        .map(|kind| max_control_object_len(*kind))
        .max()
        // Every name in FM-12's table admits at least one kind. A name that
        // admitted none could lead to no object this build would open, so
        // nothing is worth reading for it.
        .unwrap_or(0)
}

/// Refuses a control-object length past its kind's ceiling.
///
/// Called with a length that has been *declared* — by Storage, or by the bytes
/// in hand — and never with one that has been authenticated, which is the whole
/// point: it is what a reader consults before spending memory on the claim, and
/// what a writer consults before laying out an object no reader would take.
pub(super) fn check_control_object_len(kind: ControlObjectKind, len: u64) -> Result<()> {
    let ceiling = max_control_object_len(kind);
    if len > ceiling {
        return Err(Error::ControlObjectTooLong { kind, len, ceiling });
    }
    Ok(())
}
