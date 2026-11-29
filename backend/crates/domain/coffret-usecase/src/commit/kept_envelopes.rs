use coffret_model::{KeyTable, KeyringCommitment, MasterKeyEpoch};
use tracing::{debug, warn};

use super::catch_up::CaughtUp;
use super::commit_error::CommitResult;
use super::control_keys::ControlKeys;
use super::keyring::{read_committed, ShortKeyring};
use crate::device_state::CommittedEnvelopes;
use crate::index::Index;
use crate::object_store::ObjectStore;
use crate::retry::RetryPolicy;

/// Has the device keep the envelopes of the committed Keyring generation a
/// catch-up brought its catalog to, so that a fetch opens a Container with the
/// one it keeps rather than reading the Keyring (spec: KL-19).
///
/// Only where the catch-up moved the catalog: a catalog standing where it
/// stood names the generation its rows were kept from already, or is one an
/// upgrade left without rows, which the first fetch fills. The read is the
/// read a fetch would otherwise make (spec: KL-1, KL-6), and its finding is
/// said here and handed back, for a caller that tells a person what its run
/// met (spec: KL-15).
///
/// A read that fails keeps nothing and fails nothing: the catch-up has done
/// what it is for, and a fetch that finds no row it may use reads the Keyring
/// itself and meets, and reports, whatever this read met (spec: RV-2, RV-7).
/// It is said at warning level all the same. A catalog that moved again under
/// the read keeps nothing either ([`Index::keep_envelopes`]).
pub(crate) async fn keep_caught_up(
    store: &dyn ObjectStore,
    index: &dyn Index,
    keys: &ControlKeys,
    retry: &RetryPolicy,
    caught: &CaughtUp,
) -> CommitResult<Option<ShortKeyring>> {
    if !caught.moved {
        return Ok(None);
    }
    let Some(checkpoint) = index.checkpoint().await? else {
        return Ok(None);
    };
    match read_committed(store, keys, retry, &caught.listing, checkpoint.keyring()).await {
        Ok(read) => {
            let (key_table, short) = read.reported();
            keep(
                index,
                checkpoint.master_key_epoch(),
                checkpoint.keyring().clone(),
                key_table,
            )
            .await;
            Ok(short)
        }
        Err(error) => {
            warn!(
                operation = "keep_envelopes",
                generation = checkpoint.keyring().generation().get(),
                %error,
                "the committed Keyring could not be read after the catch-up, so this device keeps \
                 no envelope of it and the next fetch reads the Keyring itself",
            );
            Ok(None)
        }
    }
}

/// Has the device keep the envelopes `key_table` maps the current Containers
/// to, taken from the committed generation `keyring` of `master_key_epoch`
/// (spec: KL-19).
///
/// A cache's bookkeeping, done after whatever the caller is for has been done:
/// a catch-up, a commit, or a fetch that read the Keyring. So a refusal is said
/// at warning level and fails nothing — the caller holds the key table it was
/// handed and goes on — and a catalog that has moved past `keyring` keeps
/// nothing, which is said at debug level: the catch-up that moved it is the one
/// that keeps the next generation's.
pub(crate) async fn keep(
    index: &dyn Index,
    master_key_epoch: MasterKeyEpoch,
    keyring: KeyringCommitment,
    key_table: KeyTable,
) {
    let generation = keyring.generation().get();
    let containers = key_table.elements().len();
    match index
        .keep_envelopes(CommittedEnvelopes {
            master_key_epoch,
            keyring,
            key_table,
        })
        .await
    {
        Ok(true) => debug!(
            generation,
            containers, "this device keeps the envelopes of the committed Keyring",
        ),
        Ok(false) => debug!(
            generation,
            "the catalog no longer stands at the Keyring generation read, so its envelopes are \
             not kept",
        ),
        Err(error) => warn!(
            operation = "keep_envelopes",
            generation,
            %error,
            "the envelopes of the committed Keyring could not be kept, so the next fetch reads \
             the Keyring",
        ),
    }
}
