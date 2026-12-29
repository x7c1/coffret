use coffret_format::{decode_journal_record, DecodedControlObject};
use coffret_model::{
    ControlObjectKind, ControlObjectName, Generation, JournalRecord, LiveKeyringSegments,
};
use tracing::debug;

use crate::commit::commit_error::{CommitError, CommitResult, ControlObjectFault};
use crate::commit::control_keys::ControlKeys;
use crate::commit::control_listing::ControlListing;
use crate::commit::control_object;
use crate::control_head::ControlHead;
use crate::error::Error;
use crate::index::Index;
use crate::object_store::ObjectStore;
use crate::progress::{Progress, UNWATCHED};
use crate::retry::RetryPolicy;

mod adopt;
use adopt::adopt;

mod ahead;
use ahead::Ahead;

mod candidates;
use candidates::adoptable;
pub(super) use candidates::skippable;

mod held;
use held::Held;
#[cfg(test)]
pub(super) use held::MAX_HELD_RECORDS;

mod replay;
use replay::replay;

mod tally;
use tally::Tally;

/// What reading the Library's control state takes.
///
/// Four things travel together through every step of a catch-up — the store,
/// the keys to open what it holds, how long a call is worth retrying, and the
/// walk that says what is there — and none of them changes while it runs. They
/// are bundled rather than passed one by one because the two steps — the walk
/// down the candidates ([`adoptable`]) and the replay ([`replay()`]) — take
/// the same four and would otherwise both be a list of arguments a reader has
/// to check against each other.
struct Reading<'a> {
    store: &'a dyn ObjectStore,
    keys: &'a ControlKeys,
    retry: &'a RetryPolicy,
    listing: &'a ControlListing,
}

impl Reading<'_> {
    /// Opens one control object the listing named.
    async fn open(&self, name: &ControlObjectName) -> CommitResult<Option<DecodedControlObject>> {
        let Some(object) = self.listing.handle(&name.to_string()) else {
            return Ok(None);
        };
        match control_object::read(self.store, self.retry, self.keys, name, object).await {
            Ok(decoded) => Ok(Some(decoded)),
            // Listed a moment ago and gone now: another device is running
            // `prune` or a rotation.
            Err(CommitError::Storage(Error::NotFound { .. })) => Ok(None),
            Err(error) => Err(error),
        }
    }
}

/// A Library read up to its head, and the Index standing there.
///
/// Visible to the crate because the catch-up is, and what it carries is the
/// commit flow's: a caller outside this module wants the Index at the head and
/// nothing else, so every field stays where the steps that use it are.
pub(crate) struct CaughtUp {
    /// The walk of Storage the catch-up read, kept for the steps that follow:
    /// the handles are how a removal is trashed, how the head is re-read before
    /// the commit slot is consumed, and how a fetch reaches a Keyring replica or a
    /// Container this device never uploaded and so holds no handle for
    /// (spec: FM-3, FM-12).
    pub(crate) listing: ControlListing,
    /// The head the commit will succeed, or `None` in a Library that has
    /// committed nothing (spec: FM-13).
    pub(super) head: Option<ControlHead>,
    /// The newest checkpoint the Library holds, which is what the checkpoint
    /// policy counts the Journal from (spec: CK-8).
    pub(super) newest_checkpoint: Option<Generation>,
    /// Whether the catalog stands at another head than it did when the
    /// catch-up began, whoever brought it there: what says the envelopes this
    /// device keeps may be of a generation it has moved past (spec: KL-19).
    pub(super) moved: bool,
    /// The live Keyring segments the catalog stood on when the catch-up began,
    /// or `None` where it stood at no committed state: what says which live
    /// segments the catch-up brought in (spec: KL-19, KL-20).
    pub(super) live_before: Option<LiveKeyringSegments>,
}

impl CaughtUp {
    /// The generation of the head the catch-up reached, or `None` in a Library
    /// that has committed nothing (spec: FM-13).
    ///
    /// What a flow that reads the catalog after its catch-up prepares its
    /// batch against, and so where the batch's rebase starts from
    /// (spec: CP-4, EP-7).
    pub(crate) fn head_generation(&self) -> Option<Generation> {
        self.head.map(|head| head.generation())
    }
}

/// Brings the Index to the Library's current head (spec: CK-9).
///
/// The starting point is the newer of two: this Index, or the newest valid
/// checkpoint on Storage. When the checkpoint is newer its Library-wide content
/// is adopted and this device's own state is left alone; when the Index is
/// newer, as it usually is between Snapshots, it is kept. Either way the Journal
/// records after that point are replayed, and none of it opens a Container,
/// because a record carries what the Containers it adds hold (spec: CP-11).
///
/// This is also what a writer that lost the commit race runs before trying
/// again (spec: CP-4, EP-7), which is why it is one routine and not a preamble
/// to the happy path — and what every use case runs before it reads the catalog
/// at all, a sync included: what the Index says about an Entry Path is an answer
/// about the Library only where it stands at the head, and a sync reads it both
/// to settle the pending rows an interrupted run left it (spec: OC-3, OC-7) and
/// to decide which local files are new. Nothing here writes to the Library, so a
/// caller that only wants the head read may stop here.
pub(crate) async fn catch_up(
    store: &dyn ObjectStore,
    index: &dyn Index,
    keys: &ControlKeys,
    retry: &RetryPolicy,
) -> CommitResult<CaughtUp> {
    catch_up_watched(store, index, keys, retry, &UNWATCHED).await
}

/// [`catch_up`], reporting to `progress` how many of the control objects it is to
/// read it has read.
///
/// The count is complete once everything was read, and says no more while the
/// Index takes it in.
pub(crate) async fn catch_up_watched(
    store: &dyn ObjectStore,
    index: &dyn Index,
    keys: &ControlKeys,
    retry: &RetryPolicy,
    progress: &dyn Progress,
) -> CommitResult<CaughtUp> {
    let listing = ControlListing::read(store, retry).await?;
    let newest_head = listing.newest_head();
    let mut newest_checkpoint = listing.newest_snapshot();
    let before = index.checkpoint().await?;
    let held = before.as_ref().map(|at| at.head_generation());
    let reading = Reading {
        store,
        keys,
        retry,
        listing: &listing,
    };

    // Heads fetched while looking for a starting point are exactly the ones the
    // replay below needs, so they are kept rather than fetched twice, up to what
    // one catch-up holds (spec: CK-12).
    let mut fetched = Held::default();
    let mut start = held;
    // Walked only once a manifest is met, so that a catch-up whose walk meets
    // none — one that keeps its own Index — never lists the pieces.
    let mut pieces = None;

    let candidates = listing.checkpoint_candidates();
    let past_the_newest = |generation: &&Generation| {
        Some(**generation) > held && Some(**generation) > listing.newest_snapshot()
    };
    let certain: Vec<Generation> = candidates
        .iter()
        .take_while(past_the_newest)
        .copied()
        .collect();
    let then_a_snapshot = listing.newest_snapshot() > held;
    let mut tally = Tally::of(progress, certain.len(), then_a_snapshot);
    let mut ahead = Ahead::of(&reading, &certain);

    for generation in candidates {
        if held.is_some_and(|held| generation <= held) {
            // Everything below here is older than what this Index already
            // stands at, and the older of the two starting points is not the
            // one CK-9 takes.
            break;
        }
        let Some(adoptable) = adoptable(
            &reading,
            generation,
            (&mut ahead, &mut fetched),
            &mut pieces,
            &mut tally,
        )
        .await?
        else {
            continue;
        };
        debug!(
            object = %adoptable.object,
            generation = generation.get(),
            "adopting the newest checkpoint as the starting point",
        );
        adopt(index, generation, adoptable).await?;
        start = Some(generation);
        newest_checkpoint = newest_checkpoint.max(Some(generation));
        break;
    }

    drop(ahead);

    if fetched.passed_over() > 0 {
        debug!(
            held = fetched.kept(),
            fetched_again = fetched.passed_over(),
            "the walk passed more records than one catch-up holds, and the replay \
             reads the rest again",
        );
    }

    replay(&reading, index, start, newest_head, fetched).await?;
    // Read afresh rather than taken from what this run applied: another
    // process over the same catalog may have applied the records first.
    let reached = index.checkpoint().await?.map(|at| at.head_generation());

    Ok(CaughtUp {
        listing,
        head: newest_head.map(ControlHead::at),
        newest_checkpoint,
        moved: reached != held,
        live_before: before.map(|at| at.keyring().clone()),
    })
}

/// Reads the Journal records of every generation in `generations`, in order,
/// off the listing a catch-up took.
///
/// What a rebase examines: the records committed after the head a batch was
/// prepared against, up to the head the catch-up reached (spec: CP-4, EP-7).
/// They are read here rather than taken from the replay, because the replay
/// does not see every one of them — another process may have applied them to
/// the shared catalog first, or a Snapshot covering them may have been
/// adopted (spec: CK-9).
///
/// Every generation has to hold a Journal record: a gap is the
/// [`CommitError::MissingHead`] a replay meets, and an activation is the
/// [`CommitError::EpochActivated`] it stops at (spec: CP-5).
pub(crate) async fn read_records(
    store: &dyn ObjectStore,
    keys: &ControlKeys,
    retry: &RetryPolicy,
    listing: &ControlListing,
    generations: impl IntoIterator<Item = Generation>,
) -> CommitResult<Vec<JournalRecord>> {
    let reading = Reading {
        store,
        keys,
        retry,
        listing,
    };
    let mut records = Vec::new();
    for generation in generations {
        let name = ControlObjectName::head(generation);
        let decoded = reading
            .open(&name)
            .await?
            .ok_or(CommitError::MissingHead { generation })?;
        match decoded.kind {
            ControlObjectKind::Journal => {
                records.push(decode_journal_record(&decoded.payload, generation)?);
            }
            ControlObjectKind::ActivationSnapshot => {
                return Err(CommitError::EpochActivated { generation })
            }
            ControlObjectKind::IndexSnapshot
            | ControlObjectKind::Keyring
            | ControlObjectKind::IndexSnapshotPiece => {
                return Err(CommitError::CorruptControlObject {
                    object: name,
                    fault: ControlObjectFault::KindNotAdmitted {
                        found: decoded.kind,
                    },
                })
            }
        }
    }
    Ok(records)
}
