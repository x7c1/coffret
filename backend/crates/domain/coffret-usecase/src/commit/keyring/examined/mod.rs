use std::collections::BTreeMap;

use walked::Found;

use tracing::{debug, warn};

use coffret_model::{Generation, KeyTable, KeyringCommitment, LiveKeyringSegments};

use crate::commit::commit_error::{CommitError, CommitResult, UnusableReplica};
use crate::commit::commit_policy::CommitPolicy;
use crate::commit::control_keys::ControlKeys;
use crate::commit::control_listing::ControlListing;
use crate::commit::keyring_repair::KeyringRepair;
use crate::device_state::VerifiedReplica;
use crate::index::Index;
use crate::object_store::ObjectStore;
use crate::retry::RetryPolicy;

use super::ShortKeyring;

// The check of one live segment, and the repair of its positions in need.
mod check_segment;
use check_segment::{check_segment, walk, Checked};

mod repair;

mod walked;

/// The live Keyring segments as this commit found them, once they had been
/// repaired.
///
/// What the rest of the flow needs out of that one check, kept together
/// because they come from it together: the live segments the commit builds on,
/// the number the first segment it adds takes (spec: FM-13, KL-10), the key
/// tables the check read and the element counts it knows, the segments it found
/// lost and the commit replaces, and what the repair did, for the caller KL-15
/// obliges to hear about it.
pub(in crate::commit) struct Examined {
    /// The live segments the head this commit builds on stands on
    /// (spec: KL-20).
    pub(super) live: LiveKeyringSegments,
    /// The generation the first segment this commit adds takes: past every
    /// live one (spec: FM-15).
    pub(super) next: Generation,
    /// The key table of each live segment the check read, by generation
    /// (spec: KL-6).
    pub(super) read: BTreeMap<Generation, KeyTable>,
    /// How many elements each live segment holds, by generation, where the
    /// check read it or this device recorded it when it last did.
    pub(super) elements: BTreeMap<Generation, u64>,
    /// The live segments no replica of which is valid, in generation order: the
    /// commit replaces each with a segment of its current elements
    /// (spec: FM-15, KL-16).
    pub(super) lost: Vec<LostSegment>,
    /// The repairs this check performed, one per segment it put positions
    /// back in.
    repairs: Vec<KeyringRepair>,
}

impl Examined {
    /// What a Library that has committed nothing starts from (spec: FM-13).
    ///
    /// No committed head means no live segment, so the first segment is built
    /// from the batch alone — and there is nothing to examine, nothing to
    /// repair, and nothing for the outcome to report.
    pub(in crate::commit) fn first() -> Self {
        Self {
            live: LiveKeyringSegments::default(),
            next: Generation::FIRST,
            read: BTreeMap::new(),
            elements: BTreeMap::new(),
            lost: Vec::new(),
            repairs: Vec::new(),
        }
    }

    /// The repairs this check performed, taken out for the run to carry on
    /// [`CommitOutcome`] or [`CommitFailure`], whichever it ends in.
    ///
    /// Taken rather than read at the end of the attempt because the run keeps
    /// every repair it performs and not only the last one: an attempt that put
    /// a position back and then lost the commit slot did that work all the
    /// same, and the rebase behind it examines whatever set the winner
    /// committed (spec: CP-4, KL-15).
    ///
    /// [`CommitOutcome`]: crate::commit::CommitOutcome
    /// [`CommitFailure`]: crate::commit::CommitFailure
    pub(in crate::commit) fn take_repairs(&mut self) -> Vec<KeyringRepair> {
        std::mem::take(&mut self.repairs)
    }
}

/// Confirms that every replica of every live Keyring segment is present and
/// valid, and repairs the ones that are not, before this commit writes a
/// segment of its own (spec: KL-11, KL-13, KL-14, KL-16).
///
/// This is KL-11's "before another write", and it is made from the
/// control-object listing the catch-up already took, never a listing of the
/// Containers. A position is shown valid in one of two ways:
///
/// - **By its listed digest.** This device records, for each replica whose
///   content it read and verified, the digest Storage reported for it in the
///   listing it was read through ([`Index::verified_replicas`]). A position
///   whose name the listing holds under that same digest still holds the bytes
///   that read back valid, so it is not read again.
/// - **By reading it.** Every other position is read and held to KL-1: one
///   seen for the first time, one whose listed digest changed, one listed with
///   no digest at all — a provider that reports none has every position read on
///   every commit — and one the repair below needs a key table from.
///
/// A position is in need of repair when the listing does not hold its name or
/// no object listed under it reads back valid (spec: KL-1). A name listed more
/// than once is read through every copy, and one valid copy makes the position
/// valid however the provider ordered them (spec: KL-14). One Storage merely
/// failed to hand over is not among them: nothing about its content is known,
/// so it is not known to be lost, and rewriting it on that evidence would be
/// inventing a verdict. It still keeps the set from being complete, so it holds
/// the gate closed like any other short position (spec: KL-16).
///
/// The repair re-materializes the segment and nothing else (spec: KL-13): the
/// key table comes from a valid replica of it, is encoded exactly as a segment
/// is, and goes to the name the segment's own `(generation, set_digest, index)`
/// gives it. A segment no replica of which reads back valid cannot be
/// re-materialized under its name, since nothing else holds the content its
/// digest binds; it is handed back in [`Examined::lost`] for the commit to
/// replace with a segment of its current elements (spec: FM-15). One that
/// lost every replica but one Storage would not hand over is not known lost,
/// and refuses the commit as
/// [`CommitError::KeyringUnreadable`](crate::commit::commit_error::CommitError::KeyringUnreadable).
///
/// The positions this check showed valid by reading them, under a digest the
/// listing reported, are kept as the replicas this device has verified, with
/// the ones it carried over unread; a replica of a segment no longer live, or
/// one this check rewrote, is dropped, so the next check reads it.
pub(in crate::commit) async fn examine(
    store: &dyn ObjectStore,
    index: &dyn Index,
    keys: &ControlKeys,
    policy: &CommitPolicy,
    listing: &ControlListing,
    live: &LiveKeyringSegments,
) -> CommitResult<Examined> {
    let recorded = index.verified_replicas().await?;
    let mut verified: BTreeMap<String, VerifiedReplica> = BTreeMap::new();
    let mut examined = Examined {
        live: live.clone(),
        next: match live.newest() {
            Some(newest) => newest.next()?,
            None => Generation::FIRST,
        },
        read: BTreeMap::new(),
        elements: BTreeMap::new(),
        lost: Vec::new(),
        repairs: Vec::new(),
    };
    let mut unread = 0usize;
    let mut reads = 0usize;
    for segment in live.segments() {
        let checked = check_segment(store, keys, policy, listing, segment, &recorded).await?;
        unread += checked.unread;
        reads += checked.reads;
        match checked.outcome {
            Checked::Complete {
                table,
                elements,
                repair,
            } => {
                examined.elements.insert(segment.generation(), elements);
                if let Some(table) = table {
                    examined.read.insert(segment.generation(), table);
                }
                examined.repairs.extend(repair);
                verified.extend(checked.verified);
            }
            Checked::Lost { replica, cause } => examined.lost.push(LostSegment {
                segment: segment.clone(),
                replica,
                cause,
            }),
        }
    }
    debug!(
        segments = live.segments().len(),
        unread,
        reads,
        lost = examined.lost.len(),
        "the live Keyring segments were checked before the commit",
    );
    if let Err(error) = index.keep_verified_replicas(verified).await {
        // A cache's bookkeeping: losing it costs the next check a read of each
        // replica and nothing else.
        warn!(
            operation = "keep_verified_replicas",
            %error,
            "the Keyring replicas this commit verified could not be recorded, so the next \
             commit reads them again",
        );
    }
    Ok(examined)
}

/// A live segment no replica of which is valid (spec: KL-16), with what the
/// walk found at its last position: what a commit that cannot replace it
/// reports as
/// [`CommitError::KeyringUnreadable`](crate::commit::commit_error::CommitError::KeyringUnreadable).
pub(super) struct LostSegment {
    /// The segment, as the live set names it.
    pub(super) segment: KeyringCommitment,
    /// The last position the walk found lost.
    pub(super) replica: u16,
    /// What that position was refused for: absent, unreadable, or not the
    /// replica its name promises.
    pub(super) cause: UnusableReplica,
}

/// What [`inspect`] found of the live Keyring segments.
pub(crate) struct Inspected {
    /// The key table of each live segment the check read, by generation
    /// (spec: KL-6). A segment every position of which was shown valid by its
    /// listed digest was not read, and is absent.
    pub(crate) read: BTreeMap<Generation, KeyTable>,
    /// One finding per segment the check found short, in generation order
    /// (spec: KL-5, KL-15).
    pub(crate) shorts: Vec<ShortKeyring>,
}

/// The check [`examine`] makes, without its repair: every position of every
/// live segment shown valid by its listed digest or by reading it (spec:
/// KL-1, KL-11, KL-15). A freeze makes it before it scans.
///
/// The positions it shows valid are kept as the replicas this device has
/// verified, as the commit's check keeps them, so a set this device has
/// already verified costs no read of a segment, however many Containers it
/// maps; and the commit that follows finds them verified rather than reading
/// them again.
///
/// A position in need is said in a [`ShortKeyring`] and handed back for the
/// run to report unless its commit's examination, which does repair, speaks
/// for it (see [`ShortReport`](super::ShortReport)). A segment no position of
/// which is valid is refused as [`CommitError::KeyringUnreadable`], as a read
/// of it would be: nothing of its key table is known to this check.
pub(crate) async fn inspect(
    store: &dyn ObjectStore,
    index: &dyn Index,
    keys: &ControlKeys,
    retry: &RetryPolicy,
    listing: &ControlListing,
    live: &LiveKeyringSegments,
) -> CommitResult<Inspected> {
    let recorded = index.verified_replicas().await?;
    let mut verified: BTreeMap<String, VerifiedReplica> = BTreeMap::new();
    let mut inspected = Inspected {
        read: BTreeMap::new(),
        shorts: Vec::new(),
    };
    let mut unread = 0usize;
    let mut reads = 0usize;
    for segment in live.segments() {
        let mut walk = walk(store, keys, retry, listing, segment, &recorded).await?;
        unread += walk.unread;
        reads += walk.reads;
        if walk.valid() == 0 {
            // A segment declares at least one replica (spec: KL-2), so the
            // walk always leaves a verdict behind; the fallback is what keeps
            // that invariant from having to be unwrapped.
            let (replica, cause) = walk
                .walked
                .pop()
                .and_then(|last| last.found.unusable().map(|cause| (last.index_of, cause)))
                .unwrap_or((0, UnusableReplica::Absent));
            return Err(CommitError::KeyringUnreadable {
                generation: segment.generation(),
                replica,
                cause,
            });
        }
        if walk.in_need() {
            let mut lost = 0u16;
            let mut unfetched = 0u16;
            for position in &walk.walked {
                match position.found {
                    Found::Valid => {}
                    Found::Lost(_) => lost += 1,
                    Found::Unfetchable(_) => unfetched += 1,
                }
            }
            inspected.shorts.push(ShortKeyring::new(
                segment.generation(),
                segment.replica_count(),
                lost,
                unfetched,
            ));
        }
        if let Some(table) = walk.table {
            inspected.read.insert(segment.generation(), table);
        }
        verified.extend(walk.verified);
    }
    debug!(
        segments = live.segments().len(),
        unread,
        reads,
        short = inspected.shorts.len(),
        "the live Keyring segments were checked before the scan",
    );
    if let Err(error) = index.keep_verified_replicas(verified).await {
        // A cache's bookkeeping, as in the commit's check.
        warn!(
            operation = "keep_verified_replicas",
            %error,
            "the Keyring replicas this check verified could not be recorded, so the next \
             check reads them again",
        );
    }
    Ok(inspected)
}
