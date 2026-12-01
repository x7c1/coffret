use std::collections::{BTreeMap, BTreeSet};

use coffret_model::{ContainerId, Generation, KeyTable, KeyringCommitment, KeyringElement};
use tracing::debug;

use crate::commit::commit_error::CommitResult;
use crate::commit::commit_policy::CommitPolicy;
use crate::commit::control_keys::ControlKeys;
use crate::commit::control_listing::ControlListing;
use crate::commit::keyring::read_keyring::read_segments;
use crate::commit::keyring::Examined;
use crate::index::Index;
use crate::object_store::ObjectStore;

/// Adds to `removed` the live segments this commit rebuilds or merges, and
/// to `elements` the current elements they carry (see [`replicate`](super::replicate)).
///
/// What one commit carries over from existing segments is bounded, so that its
/// Keyring upload stays about one segment's worth however much is waiting
/// (spec: FM-17): the current elements of the segments it rebuilds and merges,
/// together, are at most the policy's cap. The batch's own elements, and those
/// [`replace_lost`](fn@super::replace_lost) gathered before this, are not counted.
/// Mostly stale segments are taken first, oldest first, and one whose current
/// elements do not fit what is left is passed over; then the small segments,
/// smallest first (ties by generation), until the next would not fit. A small
/// segment is counted at every element it holds, current or not, since that is
/// known without reading it. What is not taken stays live, and the next commit
/// that adds a Container considers it again.
// What `plan` reads, and the three parts of the plan it updates; grouping
// them would be a type no other step shares.
#[allow(clippy::too_many_arguments)]
pub(super) async fn rebuild_and_merge(
    store: &dyn ObjectStore,
    index: &dyn Index,
    keys: &ControlKeys,
    policy: &CommitPolicy,
    listing: &ControlListing,
    examined: &Examined,
    removals: &BTreeSet<ContainerId>,
    removed: &mut BTreeSet<Generation>,
    elements: &mut BTreeMap<ContainerId, KeyringElement>,
    tables: &mut BTreeMap<Generation, KeyTable>,
) -> CommitResult<()> {
    // How many current elements this commit may still carry over from the
    // segments it rebuilds and merges.
    let mut budget = policy.segments.cap();

    // How many current Containers each segment maps once this batch is
    // committed, as the rows this device keeps count them.
    let mut current = index.kept_envelope_counts().await?;
    if !removals.is_empty() {
        for kept in index.kept_envelopes(removals).await?.values() {
            if let Some(count) = current.get_mut(&kept.generation) {
                *count = count.saturating_sub(1);
            }
        }
    }
    let standing: Vec<&KeyringCommitment> = examined
        .live
        .segments()
        .iter()
        .filter(|segment| !removed.contains(&segment.generation()))
        .collect();

    // A mostly stale segment, by the rows' count; the count is confirmed
    // against the segment's own table before it is rebuilt, since an Index
    // migrated without rows undercounts. Rows never overcount, so a segment
    // whose rows alone exceed the budget is not read.
    let mut rebuild = Vec::new();
    for segment in &standing {
        let Some(&count) = examined.elements.get(&segment.generation()) else {
            continue;
        };
        let rows = current.get(&segment.generation()).copied().unwrap_or(0);
        if count > 0 && policy.segments.is_stale(count, rows) && rows <= budget as u64 {
            rebuild.push((*segment).clone());
        }
    }
    read_missing(store, keys, policy, listing, &rebuild, tables).await?;
    for segment in &rebuild {
        let table = &tables[&segment.generation()];
        let kept = current_elements(index, table, removals).await?;
        if !policy
            .segments
            .is_stale(table.elements().len() as u64, kept.len() as u64)
        {
            continue;
        }
        if kept.len() > budget {
            debug!(
                generation = segment.generation().get(),
                current = kept.len(),
                budget,
                "leaving a mostly stale Keyring segment for a later commit: its current \
                 elements exceed what this commit may still carry over",
            );
            continue;
        }
        debug!(
            generation = segment.generation().get(),
            elements = table.elements().len(),
            current = kept.len(),
            "rebuilding a mostly stale Keyring segment out of its current elements",
        );
        budget -= kept.len();
        removed.insert(segment.generation());
        elements.extend(
            kept.into_iter()
                .map(|element| (element.container_id, element)),
        );
    }

    // The small segments left standing, smallest first, and the ones this
    // commit would add.
    let mut small: Vec<(u64, &KeyringCommitment)> = standing
        .iter()
        .copied()
        .filter(|segment| !removed.contains(&segment.generation()))
        .filter_map(|segment| {
            examined
                .elements
                .get(&segment.generation())
                .filter(|&&count| policy.segments.is_small(count))
                .map(|&count| (count, segment))
        })
        .collect();
    small.sort_by_key(|(count, segment)| (*count, segment.generation()));
    let cap = policy.segments.cap();
    let adding = elements.len().div_ceil(cap);
    let last = elements.len() - adding.saturating_sub(1) * cap;
    let adding_small = usize::from(adding > 0 && policy.segments.is_small(last as u64));
    if small.len() + adding_small <= policy.segments.small_segment_limit {
        return Ok(());
    }
    let mut merging = Vec::new();
    for (count, segment) in &small {
        let Some(left) = budget.checked_sub(*count as usize) else {
            break;
        };
        budget = left;
        merging.push((*segment).clone());
    }
    // A merge has to leave fewer segments live than it takes: one segment
    // alone is merged only into a segment the batch adds anyway.
    if adding + merging.len() <= 1 {
        return Ok(());
    }
    read_missing(store, keys, policy, listing, &merging, tables).await?;
    debug!(
        segments = merging.len(),
        left = small.len() - merging.len(),
        "merging the smallest small live Keyring segments",
    );
    for segment in &merging {
        let kept = current_elements(index, &tables[&segment.generation()], removals).await?;
        removed.insert(segment.generation());
        elements.extend(
            kept.into_iter()
                .map(|element| (element.container_id, element)),
        );
    }

    Ok(())
}

/// Reads into `tables` the key table of each of `segments` the check did not
/// read (spec: KL-6).
async fn read_missing(
    store: &dyn ObjectStore,
    keys: &ControlKeys,
    policy: &CommitPolicy,
    listing: &ControlListing,
    segments: &[KeyringCommitment],
    tables: &mut BTreeMap<Generation, KeyTable>,
) -> CommitResult<()> {
    let unread: Vec<KeyringCommitment> = segments
        .iter()
        .filter(|segment| !tables.contains_key(&segment.generation()))
        .cloned()
        .collect();
    if unread.is_empty() {
        return Ok(());
    }
    let (read, shorts) = read_segments(store, keys, &policy.retry, listing, &unread).await?;
    for short in shorts {
        short.report();
    }
    tables.extend(read);
    Ok(())
}

/// The elements of `table` whose Containers are current and stay so after
/// this batch: what a segment rebuilt or merged out of it carries.
async fn current_elements(
    index: &dyn Index,
    table: &KeyTable,
    removals: &BTreeSet<ContainerId>,
) -> CommitResult<Vec<KeyringElement>> {
    let ids: BTreeSet<ContainerId> = table
        .elements()
        .iter()
        .map(|element| element.container_id)
        .filter(|id| !removals.contains(id))
        .collect();
    let current: BTreeSet<ContainerId> = index
        .containers_among(&ids)
        .await?
        .into_iter()
        .map(|container| container.id)
        .collect();
    Ok(table
        .elements()
        .iter()
        .filter(|element| current.contains(&element.container_id))
        .copied()
        .collect())
}
