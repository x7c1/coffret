use std::sync::atomic::{AtomicUsize, Ordering};

use coffret_format::{encode_keyring, keyring_set_digest};
use coffret_model::{ControlObjectName, Generation, KeyTable, KeyringCommitment, ReplicaPosition};
use futures_util::future::join_all;
use tracing::debug;

use crate::commit::commit_error::{CommitError, CommitResult};
use crate::commit::commit_policy::CommitPolicy;
use crate::commit::committing::Committing;
use crate::commit::control_keys::ControlKeys;
use crate::commit::keyring::{read_replica, write_replica};
use crate::object_store::ObjectStore;

/// Writes every replica of one Keyring segment and reads every one of them
/// back, returning the tuple a head adds it by (spec: CP-8, KL-2, KL-14).
///
/// [`replicate`](super::replicate)'s writing half, apart because writing a
/// Library's first head writes a segment too — the empty key table a Library
/// that holds nothing maps — and has no Index to compute one from
/// (spec: CP-2, FM-13, FM-15).
///
/// The replicas are written all at once and read back all at once, because no
/// rule orders them. What CP-8 asks is that a complete set be written and
/// verified before the Journal commit, and completeness is which positions are
/// present rather than the order they arrived in (spec: KL-2). A replica's name
/// fixes its content, so a write made unconditionally, or twice, is harmless
/// (spec: KL-14). Where several positions fail, the error names the lowest of
/// them.
///
/// Each replica is reported to `committing` as it lands, in the order they
/// land (see [`Phase::Committing`](crate::Phase::Committing)).
pub(in crate::commit) async fn write_generation(
    store: &dyn ObjectStore,
    keys: &ControlKeys,
    policy: &CommitPolicy,
    generation: Generation,
    key_table: &KeyTable,
    committing: Committing<'_>,
) -> CommitResult<KeyringCommitment> {
    let digest = keyring_set_digest(key_table)?;
    let payload = encode_keyring(key_table, keys.master_key_epoch())?;

    let names = (0..policy.replica_count)
        .map(|index_of| {
            let replica = ReplicaPosition::new(index_of, policy.replica_count)?;
            Ok(ControlObjectName::keyring_replica(
                generation, &digest, replica,
            )?)
        })
        .collect::<CommitResult<Vec<_>>>()?;

    // Every write is made, even past one that fails: the futures are driven to
    // the end together, and what is reported is the lowest position that
    // failed, so the error does not depend on which write Storage answered
    // first.
    let stored = AtomicUsize::new(0);
    let writes = join_all(names.iter().map(|name| async {
        let object = write_replica(store, keys, &policy.retry, name, &payload).await?;
        committing.replicas_stored(stored.fetch_add(1, Ordering::Relaxed) + 1);
        Ok::<_, CommitError>(object)
    }))
    .await;
    let written = writes.into_iter().collect::<CommitResult<Vec<_>>>()?;

    let reads = join_all(
        names
            .iter()
            .zip(&written)
            .map(|(name, object)| read_replica(store, keys, &policy.retry, name, object, &digest)),
    )
    .await;
    for (index_of, read) in (0u16..).zip(reads) {
        read.map_err(|cause| CommitError::IncompleteKeyring {
            generation,
            replica: index_of,
            cause,
        })?;
    }

    debug!(
        generation = generation.get(),
        replicas = policy.replica_count,
        containers = key_table.elements().len(),
        "the new Keyring segment is complete",
    );
    Ok(KeyringCommitment::new(
        generation,
        policy.replica_count,
        &digest,
    )?)
}
