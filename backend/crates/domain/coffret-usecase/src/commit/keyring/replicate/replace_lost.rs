use std::collections::{BTreeMap, BTreeSet};

use coffret_model::{ContainerId, Generation, KeyringElement};
use tracing::warn;

use crate::commit::commit_error::{CommitError, CommitResult};
use crate::commit::keyring::Examined;
use crate::index::Index;

/// Gathers into `elements` the current elements of every segment
/// `examined` found lost, from the envelopes this device keeps
/// (spec: FM-15, KL-16, KL-19).
///
/// Refused where some current Container is mapped neither by a row this device
/// keeps of a live segment nor by a segment the check read: what that
/// Container's key was is then nothing this device can say.
pub(super) async fn replace_lost(
    index: &dyn Index,
    examined: &Examined,
    removals: &BTreeSet<ContainerId>,
    elements: &mut BTreeMap<ContainerId, KeyringElement>,
) -> CommitResult<()> {
    let Some(checkpoint) = index.checkpoint().await? else {
        return Ok(());
    };
    let current: BTreeSet<ContainerId> = index
        .containers()
        .await?
        .into_iter()
        .map(|container| container.id)
        .collect();
    let kept = index.kept_envelopes(&current).await?;
    let read: BTreeSet<ContainerId> = examined
        .read
        .values()
        .flat_map(|table| table.elements().iter().map(|element| element.container_id))
        .collect();
    let lost: BTreeSet<Generation> = examined
        .lost
        .iter()
        .map(|lost| lost.segment.generation())
        .collect();
    let unaccounted = current
        .iter()
        .filter(|id| {
            !read.contains(id) && !kept.get(id).is_some_and(|row| row.taken_at(&checkpoint))
        })
        .count();
    if unaccounted > 0 {
        let first = &examined.lost[0];
        warn!(
            generation = first.segment.generation().get(),
            unaccounted,
            "a live Keyring segment lost every replica and this device keeps no envelope for \
             some current Containers, so it cannot replace the segment",
        );
        return Err(CommitError::KeyringUnreadable {
            generation: first.segment.generation(),
            replica: first.replica,
            cause: first.cause.clone(),
        });
    }
    for (id, row) in &kept {
        if lost.contains(&row.generation) && !read.contains(id) && !removals.contains(id) {
            elements.insert(
                *id,
                KeyringElement {
                    container_id: *id,
                    key: row.key,
                },
            );
        }
    }
    Ok(())
}
