use std::collections::{BTreeMap, BTreeSet};

use coffret_model::{ContainerId, Generation, KeyTable, KeyringElement, KeyringSegmentChange};

use super::Examined;
use crate::commit::commit_error::{CommitError, CommitResult};
use crate::commit::commit_policy::CommitPolicy;
use crate::commit::committing::Committing;
use crate::commit::control_keys::ControlKeys;
use crate::commit::control_listing::ControlListing;
use crate::commit::kept_envelopes::keep;
use crate::commit::prepared_batch::PreparedBatch;
use crate::index::Index;
use crate::object_store::ObjectStore;

// The two ways a commit takes live segments away besides adding its own:
// rebuilding and merging them, and replacing the ones it found lost
// (spec: FM-15, KL-16).
mod rebuild_and_merge;
use rebuild_and_merge::rebuild_and_merge;

mod replace_lost;
use replace_lost::replace_lost;

// Writing and proving one segment, which a Library's first head does too.
mod write_generation;
pub(in crate::commit) use write_generation::write_generation;

/// What this commit does to the live Keyring segments, with the key table of
/// each segment it added.
pub(in crate::commit) struct Replicated {
    /// The segments the commit adds and removes, as its record carries them
    /// (spec: FM-15).
    pub(in crate::commit) change: KeyringSegmentChange,
    /// The key table of each segment it adds, with its generation: what this
    /// device keeps the envelopes of once the head is committed (spec: KL-19).
    pub(in crate::commit) tables: Vec<(Generation, KeyTable)>,
}

/// Writes the Keyring segments this commit adds, and proves each complete
/// (spec: CP-8, CP-9, KL-2, KL-14, KL-20).
///
/// A commit writes only what changes: one segment holding the elements of the
/// Containers it adds — split into several where they are more than a segment
/// holds — and nothing for the Containers the committed Keyring already maps.
/// It may also replace live segments, which the same record carries by adding
/// the replacement and removing what it replaces (spec: FM-15). A lost segment
/// is replaced by any commit, since it has nothing to be repaired from and a
/// commit is admitted only by replacing it (spec: KL-16); a mostly stale
/// segment is rebuilt, and the small segments merged, only by a commit whose
/// batch adds Containers, so a commit that adds none writes no Keyring object
/// beyond the replacement of a lost segment and the replicas
/// [`examine`](super::examine) repaired before it (spec: FM-15, KL-13). The
/// segments a commit replaces:
///
/// - **A lost segment** — one [`examine`](super::examine) found no valid replica
///   of — is replaced by a segment of its current elements, taken from the
///   envelopes this device keeps (spec: KL-16, KL-19). The device is at the
///   head after the catch-up, so its rows are the committed ones; where some
///   current Container is mapped neither by a row it keeps nor by a segment
///   the check read, it cannot say what the lost segment held, and the commit
///   is refused as [`CommitError::KeyringUnreadable`]. A lost newest segment
///   with no current element left is replaced by a segment mapping nothing,
///   since the newest live segment is removed only by a record that adds one
///   (see below).
/// - **A mostly stale segment** — more than half of whose elements are of
///   Containers no longer current, counting the ones this batch removes — is
///   rebuilt out of its current elements, where the policy says so and the
///   batch adds Containers.
/// - **The small segments** — each holding fewer than half of the policy's
///   cap — are merged, smallest first, once more of them than the policy
///   allows would be live after a commit whose batch adds Containers.
///
/// A commit carries over at most the policy's cap of elements from the
/// segments it rebuilds and merges together; the rest stay live for a later
/// commit that adds Containers (spec: FM-17). A lost segment is replaced
/// even where nothing of the cap is left, and what its replacement carries is
/// not counted against it.
///
/// The elements gathered are written in Container ID order, cut into segments
/// of at most the policy's cap, at consecutive generations past the newest
/// live one (spec: FM-13, FM-15). Every replica of each is written
/// unconditionally, for the reason [`write_replica`](super::write_replica)
/// gives, and every one is read back and checked (spec: KL-1). One that does
/// not read back valid stops the flow — a segment that is not complete is not
/// one a commit may select (spec: KL-2, CP-8) — and what has already been
/// written stays an uncommitted candidate, which selects nothing (spec: KL-3).
///
/// The previously committed segments stay authoritative throughout, so the
/// pre-commit state stays readable whatever this writes (spec: CP-9). The
/// newest live segment is never removed by a record that adds none, so the
/// newest live generation never goes back and every segment a later commit
/// adds takes a number no set has had (spec: FM-13, KL-10).
// What the step reads and writes: Storage and the listing it was walked
// through, the catalog, the keys, the policy, the check that came before it,
// the batch, and the progress it reports to. Grouping any of them would be a
// type no other step shares.
#[allow(clippy::too_many_arguments)]
pub(in crate::commit) async fn replicate(
    store: &dyn ObjectStore,
    index: &dyn Index,
    keys: &ControlKeys,
    policy: &CommitPolicy,
    listing: &ControlListing,
    examined: &Examined,
    batch: &PreparedBatch,
    committing: Committing<'_>,
) -> CommitResult<Replicated> {
    let plan = plan(store, index, keys, policy, listing, examined, batch).await?;
    let mut added = Vec::new();
    let mut tables = Vec::new();
    let mut generation = examined.next;
    let mut chunks: Vec<&[KeyringElement]> = plan.elements.chunks(policy.segments.cap()).collect();
    // A lost newest segment holding no current element still has to go, and
    // the newest live segment goes only in a record that adds one, so its
    // replacement is a segment mapping nothing. Kept live instead, it would be
    // found lost by every later commit and refuse every read of the live
    // segments (spec: FM-13, KL-16).
    let newest_lost = examined.live.newest().is_some_and(|newest| {
        examined
            .lost
            .iter()
            .any(|lost| lost.segment.generation() == newest)
    });
    if chunks.is_empty() && newest_lost {
        chunks.push(&[]);
    }
    for chunk in chunks {
        let table = KeyTable::canonical(chunk.to_vec())
            .map_err(|cause| CommitError::UnwritableControlValue { cause })?;
        added.push(write_generation(store, keys, policy, generation, &table, committing).await?);
        tables.push((generation, table));
        generation = generation.next()?;
    }
    let mut removed = plan.removed;
    if added.is_empty() {
        if let Some(newest) = examined.live.newest() {
            removed.remove(&newest);
        }
    }
    let change = KeyringSegmentChange::new(added, removed.into_iter().collect())
        .map_err(|cause| CommitError::UnwritableControlValue { cause })?;
    Ok(Replicated { change, tables })
}

/// The elements the segments this commit adds hold, in Container ID order,
/// and the live segments it removes.
struct Plan {
    elements: Vec<KeyringElement>,
    removed: BTreeSet<Generation>,
}

/// Decides what this commit writes to the Keyring (see [`replicate`]).
async fn plan(
    store: &dyn ObjectStore,
    index: &dyn Index,
    keys: &ControlKeys,
    policy: &CommitPolicy,
    listing: &ControlListing,
    examined: &Examined,
    batch: &PreparedBatch,
) -> CommitResult<Plan> {
    let removals: BTreeSet<ContainerId> = batch.removals.iter().copied().collect();
    let mut elements: BTreeMap<ContainerId, KeyringElement> = BTreeMap::new();
    for prepared in &batch.additions {
        let id = prepared.addition.container().id;
        elements.insert(id, KeyringElement::envelope(id, prepared.envelope));
    }
    let mut removed = BTreeSet::new();
    let mut tables = examined.read.clone();

    if !examined.lost.is_empty() {
        replace_lost(index, examined, &removals, &mut elements).await?;
        removed.extend(examined.lost.iter().map(|lost| lost.segment.generation()));
    }

    // Merging and rebuilding ride on a batch that adds Containers: one that
    // adds none writes no Keyring object beyond the replacement above
    // (spec: FM-15).
    if !batch.additions.is_empty() {
        rebuild_and_merge(
            store,
            index,
            keys,
            policy,
            listing,
            examined,
            &removals,
            &mut removed,
            &mut elements,
            &mut tables,
        )
        .await?;
    }

    // Every live segment this commit read is kept, so that the rows this
    // device keeps count those segments right at the next commit, and a fetch
    // opens their Containers without a read (spec: KL-19).
    if !tables.is_empty() {
        keep(
            index,
            keys.master_key_epoch(),
            examined.live.clone(),
            tables.into_iter().collect(),
        )
        .await;
    }

    Ok(Plan {
        elements: elements.into_values().collect(),
        removed,
    })
}
