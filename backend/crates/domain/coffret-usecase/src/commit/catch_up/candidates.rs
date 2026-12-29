//! Walking down the checkpoint candidates for the newest one a catch-up can
//! start from, and telling a candidate to step over from a failure to report
//! (spec: CK-9).

use coffret_format::decode_checkpoint;
use coffret_model::{ControlObjectKind, ControlObjectName, Generation, Redacted};
use tracing::warn;

use super::adopt::Adoptable;
use super::ahead::Ahead;
use super::held::Held;
use super::tally::Tally;
use super::Reading;
use crate::commit::commit_error::{CommitError, CommitResult, ControlObjectFault};
use crate::commit::manifest_pieces::{kept_pieces, read_pieces};
use crate::commit::piece_listing::PieceListing;
use crate::error::Error;

/// The checkpoint at one generation, if there is a valid one there.
///
/// Both name forms are tried, because both kinds of object can be a checkpoint:
/// `idx-<generation>` always, `head-<generation>` when its header says
/// activation Snapshot (spec: CK-9, FM-12). A Journal record found at the head
/// name is not a checkpoint — it is kept for the replay and the walk carries on
/// downwards.
///
/// A candidate is a manifest (spec: FM-16), and is valid only with its pieces:
/// each is read and held to the digest and the range the manifest gives it, and
/// together they have to make one Snapshot ([`read_pieces`]). One whose pieces
/// do not is stepped over like any candidate that does not open. A manifest may
/// name several live Keyring segments, and is adopted with all of them
/// (spec: FM-16, KL-20).
///
/// A candidate that does not open is skipped rather than reported: CK-9 takes
/// the newest *valid* checkpoint, so one that is corrupt leaves an older one
/// still usable. A Storage failure is not a verdict about validity and is
/// reported. Which of the two a refusal is, is [`skippable`]'s to say.
///
/// A Snapshot of a schema below the manifest's — a whole-Library Snapshot, or
/// one older still — opens and is not passed over: it is a form this build no
/// longer reads, so the catch-up stops there, adopting nothing, and says the
/// Library predates this build's format ([`refused_checkpoint`];
/// spec: CK-9, FM-16).
///
/// That skipping covers a candidate this device could not open at all. One that
/// opens and then carries a payload no writer could have written — a Snapshot
/// checkpointing a head other than the one its name is for, say — is reported
/// instead: the object arrived whole and is still not the control object the
/// Library names, which is a verdict about this Library rather than something
/// an older checkpoint answers. A manifest's pieces are objects of their own,
/// which the manifest names and does not carry, so what is wrong with them is
/// about them and is stepped over.
pub(super) async fn adoptable(
    reading: &Reading<'_>,
    generation: Generation,
    (ahead, fetched): (&mut Ahead<'_>, &mut Held),
    pieces: &mut Option<PieceListing>,
    tally: &mut Tally<'_>,
) -> CommitResult<Option<Adoptable>> {
    let mut names = Vec::with_capacity(2);
    if reading.listing.has_snapshot(generation) {
        names.push(ControlObjectName::index_snapshot(generation));
    }
    if reading.listing.has_head(generation) {
        names.push(ControlObjectName::head(generation));
    }

    for name in names {
        let spelling = name.to_string();
        let opened = match ahead.take(&name).await {
            Some(opened) => {
                tally.read_one();
                opened
            }
            None => reading.open(&name).await,
        };
        let decoded = match opened {
            Ok(Some(decoded)) => decoded,
            // Gone between the listing and the fetch: an object that is not
            // there is not a checkpoint this device can start from.
            Ok(None) => continue,
            Err(error) if skippable(&error) => {
                warn!(
                    object = %spelling,
                    reason = %error.redacted(),
                    "skipping a checkpoint candidate that is not one to start from",
                );
                continue;
            }
            Err(error) => return Err(error),
        };
        match decoded.kind {
            ControlObjectKind::IndexSnapshot | ControlObjectKind::ActivationSnapshot => {
                // The name's own generation goes to the decoder, which is where
                // the rule that a Snapshot checkpoints the head it is named for
                // is held (spec: CK-10): a candidate that checkpoints another
                // head is not one this device may start from.
                let manifest = decode_checkpoint(&decoded.payload, decoded.kind, generation)
                    .map_err(|error| refused_checkpoint(&name, error))?;
                if pieces.is_none() {
                    *pieces = Some(PieceListing::read(reading.store, reading.retry).await?);
                }
                let pieces = pieces.as_ref().expect("the pieces were just listed");
                tally.expects(manifest.pieces().len());
                let payload = match read_pieces(
                    reading.store,
                    reading.retry,
                    reading.keys,
                    pieces,
                    &manifest,
                    || tally.read_one(),
                )
                .await?
                {
                    Ok(payload) => payload,
                    Err(defect) => {
                        warn!(
                            object = %spelling,
                            reason = %defect.redacted(),
                            "skipping a checkpoint whose pieces do not make its Snapshot",
                        );
                        continue;
                    }
                };
                return Ok(Some(Adoptable {
                    object: name,
                    content: payload.content,
                    pieces: kept_pieces(&manifest),
                }));
            }
            // A head that is an ordinary commit: not a checkpoint, but exactly
            // what the replay is about to want.
            ControlObjectKind::Journal => {
                fetched.keep(generation, decoded);
            }
            // The framing admits neither under a checkpoint's or a head's name
            // (spec: FM-12).
            ControlObjectKind::Keyring | ControlObjectKind::IndexSnapshotPiece => {
                return Err(CommitError::CorruptControlObject {
                    object: name.clone(),
                    fault: ControlObjectFault::KindNotAdmitted {
                        found: decoded.kind,
                    },
                })
            }
        }
    }
    Ok(None)
}

/// What a checkpoint candidate that opened and then would not decode is
/// answered with.
///
/// A Snapshot of a schema older than this build reads — a whole-Library
/// Snapshot, written before manifests — is not a corrupt object: it is a
/// Library written before this format, the same finding a Journal record of an
/// older schema is (spec: FM-15, FM-16). So it is handed on as the format
/// layer's own refusal, which is what every shell answers as a Library
/// that predates this build's format, rather than wrapped as a control object
/// that is not what the Library names. Any other refusal of the payload is
/// that: an object that arrived whole and is still not the checkpoint its name
/// is for (spec: CK-9, CK-10).
fn refused_checkpoint(name: &ControlObjectName, error: coffret_format::Error) -> CommitError {
    match error {
        coffret_format::Error::UnsupportedIndexSnapshotSchema { .. } => CommitError::Format(error),
        error => CommitError::CorruptControlObject {
            object: name.clone(),
            fault: ControlObjectFault::Unopenable(error),
        },
    }
}

/// Whether a refusal is evidence about one candidate rather than about the
/// Library or Storage.
///
/// The walk down the candidates only gets to try an older checkpoint if the
/// refusals it steps over are ones that say "not this object". Two do:
///
/// - the format layer refusing what arrived — it decrypted to nothing, its
///   header disagrees with its name, its payload is not the schema it claims;
/// - a declared length past the ceiling an object of that kind may be
///   ([`Error::ObjectTooLong`]). It is the same finding one step earlier: a
///   size no Library produces is a lie about that object, told before the tag
///   that would have caught it could be reached. Refusing to read it is the
///   whole point of the ceiling, and reporting the refusal instead of stepping
///   over it would let one object anybody with write access can create leave
///   this device permanently unable to catch up — which the ceiling would then
///   have turned a bounded allocation into (spec: CK-9, RV-1).
///
/// Everything else is Storage having a bad minute, a catalog that would not
/// take the content, or a Library state no commit could have produced, and
/// none of those is answered by trying an older checkpoint.
///
/// One refusal of the format layer's is among the everything else: a length
/// this build cannot address. It is this build refusing, not the object being
/// wrong — a 64-bit build reads what a 32-bit one declines — so stepping over
/// it would be walking back past a head the Library really holds, on the
/// strength of a limit that is this device's own.
pub(in crate::commit) fn skippable(error: &CommitError) -> bool {
    match error {
        CommitError::Format(coffret_format::Error::UnaddressableOnThisBuild { .. }) => false,
        CommitError::Format(_) | CommitError::Storage(Error::ObjectTooLong { .. }) => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // CK-9: the walk steps back past an object that is not what it claims,
    // and never past a length this build cannot address. That one says
    // nothing about the object — a 64-bit build reads it — so it is reported
    // rather than stepped over.
    #[test]
    fn a_length_this_build_cannot_address_is_not_stepped_over() {
        let unaddressable = CommitError::Format(coffret_format::Error::UnaddressableOnThisBuild {
            what: "control object",
            declared: u64::MAX,
        });
        assert!(!skippable(&unaddressable));

        let corrupt = CommitError::Format(coffret_format::Error::AuthenticationFailed);
        assert!(skippable(&corrupt));
    }
}
