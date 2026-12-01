use std::error;
use std::fmt;

use coffret_model::{ControlObjectName, LiveKeyringSegments, MasterKeyEpoch, Redacted};

use crate::commit::ShortKeyring;
use crate::prune::refused_piece::RefusedPiece;

/// Why a prune deleted nothing (spec: CK-5).
///
/// Each is a state of the Library a person can see, and none of them removed
/// anything. The Snapshot a refusal names stays on Storage: it was written, or
/// found, before the gate was asked (spec: CK-8), and it is a valid checkpoint
/// whatever the gate decided — a catch-up starts from it as from any other.
///
/// Nothing here is an Entry Path or a local path, so the message and the
/// redacted form say the same thing (spec: EL-1): a piece's name is its
/// generation and its keyed digest (spec: FM-12), and why pieces disagree is
/// said in its redacted form.
#[derive(Debug, Clone)]
pub enum PruneRefusal {
    /// The Library has committed nothing — not even its first head — so there
    /// is no head to checkpoint and no record to remove (spec: FM-13).
    NothingCommitted,
    /// The Snapshot does not record the live Keyring segments the head stands
    /// on (spec: CK-3, CK-5, KL-3, KL-20).
    ///
    /// A Snapshot of the head is meant to carry exactly what the head selected,
    /// so this is a Snapshot another writer got wrong; once the records were
    /// gone it would be the only proof of which replica set the Library
    /// selected, and it proves the wrong one.
    KeyringNotCommitted {
        /// The Snapshot that records the other tuple.
        snapshot: ControlObjectName,
        /// The epoch the Snapshot records.
        recorded_epoch: MasterKeyEpoch,
        /// The live Keyring segments the Snapshot records.
        recorded: LiveKeyringSegments,
        /// The epoch the head committed under.
        committed_epoch: MasterKeyEpoch,
        /// The live Keyring segments the head stands on.
        committed: LiveKeyringSegments,
    },
    /// The committed Keyring set is not complete on Storage: a position its
    /// count declares is lost, or Storage would not hand it over (spec: KL-2,
    /// CK-5).
    ///
    /// Once the records were gone the replicas would be the envelopes' only
    /// carriers, so the set has to be whole first. The next commit's
    /// examination puts a lost position back (spec: KL-13); a prune after it
    /// goes ahead.
    KeyringIncomplete {
        /// The Snapshot the run rested on.
        snapshot: ControlObjectName,
        /// What the read of every position found.
        short: ShortKeyring,
    },
    /// The checkpoint is a manifest whose pieces do not make the Snapshot it
    /// promises: a piece it lists is not on Storage, a piece Storage holds is
    /// not the one the manifest names, or the pieces, each the one named,
    /// together make no Snapshot (spec: CK-5, FM-16).
    ///
    /// A reader would step over such a manifest (spec: CK-9), so once the
    /// records were gone the Library would have no checkpoint to restore from.
    /// A checkpoint this run writes itself has already written again every
    /// missing piece it can reproduce (spec: CK-8), so what is left is a
    /// checkpoint of the head another device wrote, or a piece Storage lost
    /// or damaged after it was written. The prune after the next sync, freeze
    /// or rename that commits a change writes a checkpoint of the later head
    /// and rests on that one instead.
    PiecesUnusable {
        /// The manifest the run would have rested on.
        snapshot: ControlObjectName,
        /// The pieces it lists that Storage does not hold, in the manifest's
        /// order.
        missing: Vec<ControlObjectName>,
        /// The pieces it lists of which no object Storage holds is the piece
        /// named — one that does not open under the piece purpose key, or
        /// whose content has another digest or holds another range — each
        /// with what it was refused for, in the manifest's order.
        mismatching: Vec<RefusedPiece>,
        /// Why the pieces, each the one named, make no Snapshot together:
        /// two of them record one Container differently, or two Entries
        /// across them name one Entry. Checked only where no piece is missing
        /// or mismatching.
        disagreeing: Option<coffret_format::Error>,
    },
}

impl fmt::Display for PruneRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NothingCommitted => {
                f.write_str("the Library has committed nothing, so there is nothing to prune")
            }
            Self::KeyringNotCommitted {
                snapshot,
                recorded_epoch,
                recorded,
                committed_epoch,
                committed,
            } => write!(
                f,
                "the checkpoint {snapshot} records the live Keyring segments [{}] of epoch \
                 {recorded_epoch}, but the head stands on [{}] of epoch {committed_epoch}",
                generations(recorded),
                generations(committed),
            ),
            Self::KeyringIncomplete { short, .. } if short.established() => write!(
                f,
                "the live Keyring segment {} is missing {} of its {} replicas; the \
                 next sync, freeze or rename that commits a change repairs it",
                short.generation(),
                short.lost(),
                short.replicas(),
            ),
            Self::KeyringIncomplete { short, .. } => write!(
                f,
                "Storage did not hand over {} of the {} replicas of the live Keyring segment \
                 {}, so the set is not known to be complete",
                short.unfetched(),
                short.replicas(),
                short.generation(),
            ),
            Self::PiecesUnusable {
                snapshot,
                missing,
                mismatching,
                disagreeing,
            } => {
                write!(f, "the checkpoint {snapshot} ")?;
                match (missing.is_empty(), mismatching.is_empty()) {
                    (false, false) => write!(
                        f,
                        "lists pieces Storage does not hold ({}) and pieces Storage holds \
                         that are not the ones it names ({})",
                        listed(missing),
                        listed(mismatching.iter().map(|refused| &refused.piece)),
                    )?,
                    (false, true) => write!(
                        f,
                        "lists pieces Storage does not hold ({})",
                        listed(missing)
                    )?,
                    (true, false) => write!(
                        f,
                        "lists pieces Storage holds that are not the ones it names ({})",
                        listed(mismatching.iter().map(|refused| &refused.piece))
                    )?,
                    (true, true) => match disagreeing {
                        Some(cause) => write!(
                            f,
                            "lists pieces that do not make one Snapshot together ({})",
                            cause.redacted()
                        )?,
                        None => f.write_str("lists pieces that do not make its Snapshot")?,
                    },
                }
                f.write_str(
                    "; the prune after the next sync, freeze or rename that commits a change \
                     writes a checkpoint of its own",
                )
            }
        }
    }
}

/// Piece names, comma-separated, for a message.
fn listed<'a>(pieces: impl IntoIterator<Item = &'a ControlObjectName>) -> String {
    pieces
        .into_iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

impl error::Error for PruneRefusal {}

impl Redacted for PruneRefusal {
    /// Generations, counts, object names, and the errors a piece was refused
    /// or the pieces disagreed for in their own redacted form, which is all
    /// any variant holds.
    fn redacted(&self) -> String {
        match self {
            Self::NothingCommitted => "PruneRefusal::NothingCommitted".to_owned(),
            Self::KeyringNotCommitted {
                snapshot,
                recorded,
                committed,
                ..
            } => format!(
                "PruneRefusal::KeyringNotCommitted(snapshot={snapshot}, recorded=[{}], \
                 committed=[{}])",
                generations(recorded),
                generations(committed),
            ),
            Self::KeyringIncomplete { snapshot, short } => format!(
                "PruneRefusal::KeyringIncomplete(snapshot={snapshot}, generation={}, \
                 replicas={}, lost={}, unfetched={})",
                short.generation(),
                short.replicas(),
                short.lost(),
                short.unfetched(),
            ),
            Self::PiecesUnusable {
                snapshot,
                missing,
                mismatching,
                disagreeing,
            } => format!(
                "PruneRefusal::PiecesUnusable(snapshot={snapshot}, missing=[{}], \
                 mismatching=[{}], disagreeing={})",
                listed(missing),
                mismatching
                    .iter()
                    .map(|refused| format!("{}: {}", refused.piece, refused.cause.redacted()))
                    .collect::<Vec<_>>()
                    .join(", "),
                disagreeing
                    .as_ref()
                    .map_or_else(|| "none".to_owned(), Redacted::redacted),
            ),
        }
    }
}

/// The generations of `live`, spelled as a list: what a refusal names a set
/// of live Keyring segments by.
fn generations(live: &LiveKeyringSegments) -> String {
    live.segments()
        .iter()
        .map(|segment| segment.generation().to_string())
        .collect::<Vec<_>>()
        .join(", ")
}
