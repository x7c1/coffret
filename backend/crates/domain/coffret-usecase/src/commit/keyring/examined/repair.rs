use futures_util::future::join_all;
use tracing::warn;

use coffret_format::{encode_keyring, ControlPayload};
use coffret_model::{ControlObjectName, KeyTable, KeyringCommitment};

use super::walked::{Found, Walked};
use crate::commit::commit_error::{CommitError, CommitResult, UnrepairedReplica};
use crate::commit::control_keys::ControlKeys;
use crate::commit::keyring::{read_replica, write_replica};
use crate::commit::keyring_repair::KeyringRepair;
use crate::commit::rewritten_replicas::RewrittenReplicas;
use crate::object_store::ObjectStore;
use crate::retry::RetryPolicy;

/// Rewrites every position of `segment` in need from `held`, and confirms
/// each (spec: KL-13, KL-14).
///
/// Every position in need is attempted, rather than stopping at the first that
/// fails. A provider that refuses one write will likely refuse the next, but a
/// set left one replica short is strictly better for the next run than one left
/// two short. What the refusal carries is the first position that could not be
/// completed — the rest are in `needed` beside it, and the positions this walk
/// did put back are in `rewritten`, because a repair that stopped is still a
/// repair performed and there is no outcome left to report it on
/// (spec: KL-15).
pub(super) async fn repair(
    store: &dyn ObjectStore,
    keys: &ControlKeys,
    retry: &RetryPolicy,
    segment: &KeyringCommitment,
    held: &KeyTable,
    walked: Vec<Walked>,
) -> CommitResult<Option<KeyringRepair>> {
    let generation = segment.generation();
    let payload = encode_keyring(held, keys.master_key_epoch())?;
    let payload = &payload;
    let mut rewritten = Vec::new();
    let mut needed = Vec::new();
    let mut stopped: Option<(u16, UnrepairedReplica)> = None;

    // The outcomes are taken in position order, so the refusal names the same
    // position however the writes interleaved.
    let repairs = join_all(walked.into_iter().map(|position| async move {
        let refusal = match position.found {
            Found::Valid => return None,
            Found::Unfetchable(error) => Some(UnrepairedReplica::Unfetchable(error)),
            Found::Lost(_) => rewrite(
                store,
                keys,
                retry,
                &position.name,
                segment.set_digest(),
                payload,
            )
            .await
            .err(),
        };
        Some((position.index_of, refusal))
    }))
    .await;

    for (index_of, refusal) in repairs.into_iter().flatten() {
        match refusal {
            Some(cause) => {
                needed.push(index_of);
                stopped.get_or_insert((index_of, cause));
            }
            None => rewritten.push(index_of),
        }
    }

    if let Some((replica, cause)) = stopped {
        // The event the refusal cannot be: what reaches the person who asked
        // for the run is a sentence on their terminal, which nothing writes
        // down. Counts, positions and a generation, and nothing else
        // (spec: EL-1, EL-3, KL-15).
        warn!(
            generation = generation.get(),
            replicas = segment.replica_count(),
            needed = needed.len(),
            rewritten = rewritten.len(),
            replica,
            "a live Keyring segment is short and the repair did not complete",
        );
        return Err(CommitError::UnrepairedKeyring {
            generation,
            needed,
            rewritten,
            replica,
            cause,
        });
    }
    if !rewritten.is_empty() {
        warn!(
            generation = generation.get(),
            replicas = segment.replica_count(),
            rewritten = rewritten.len(),
            positions = ?rewritten,
            "replicas of a live Keyring segment were missing or unreadable and were rewritten",
        );
    }
    // A walk that put nothing back performed no repair, and a repair naming no
    // position is not what a set found complete leaves behind: the run's
    // outcome says nothing about the Keyring instead (spec: KL-15).
    Ok(
        RewrittenReplicas::new(rewritten).map(|rewritten| KeyringRepair {
            generation,
            rewritten,
        }),
    )
}

/// Re-materializes one position of a live segment, and confirms it
/// (spec: KL-13, KL-14).
///
/// The write is the unconditional one every replica write is, for the reason
/// [`write_replica`] gives, and the read-back after it is the same KL-1 check
/// a new segment's read-back makes. What the two failures say apart is what
/// the caller reports: Storage refusing the write leaves the position exactly as
/// it was, while a read-back that refuses what came back says the position is
/// still not one a key table may be read from.
async fn rewrite(
    store: &dyn ObjectStore,
    keys: &ControlKeys,
    retry: &RetryPolicy,
    name: &ControlObjectName,
    expected: &str,
    payload: &ControlPayload,
) -> std::result::Result<(), UnrepairedReplica> {
    let object = write_replica(store, keys, retry, name, payload)
        .await
        .map_err(|error| UnrepairedReplica::Unwritten(Box::new(error)))?;
    read_replica(store, keys, retry, name, &object, expected)
        .await
        .map(|_| ())
        .map_err(UnrepairedReplica::Unconfirmed)
}
