use coffret_model::{Generation, KeyTable, KeyringCommitment, LiveKeyringSegments, MasterKeyEpoch};
use tracing::{debug, warn};

use super::catch_up::CaughtUp;
use super::commit_error::CommitResult;
use super::control_keys::ControlKeys;
use super::keyring::{read_segments, ShortKeyring};
use crate::commit::keyring::gravest;
use crate::device_state::CommittedEnvelopes;
use crate::index::Index;
use crate::object_store::ObjectStore;
use crate::retry::RetryPolicy;

/// Has the device keep the envelopes of the live Keyring segments that became
/// live while a catch-up brought its catalog forward, so that a fetch opens a
/// Container with the one it keeps rather than reading the Keyring
/// (spec: KL-19, KL-20).
///
/// Only the segments that were not live where the catalog stood before: the
/// rows of the others are kept already, or are missing from an Index an
/// upgrade left without them, which the first fetch fills. A catalog with no
/// committed state before has every live segment read. The read is the read a
/// fetch would otherwise make (spec: KL-1, KL-6), and its finding is said here
/// and handed back, for a caller that tells a person what its run met
/// (spec: KL-15).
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
    let before = caught.live_before.as_ref();
    let new: Vec<KeyringCommitment> = checkpoint
        .keyring()
        .segments()
        .iter()
        .filter(|segment| before.is_none_or(|before| !before.segments().contains(segment)))
        .cloned()
        .collect();
    if new.is_empty() && before.is_some_and(|before| before == checkpoint.keyring()) {
        return Ok(None);
    }
    match read_segments(store, keys, retry, &caught.listing, &new).await {
        Ok((tables, shorts)) => {
            for short in &shorts {
                short.report();
            }
            keep(
                index,
                checkpoint.master_key_epoch(),
                checkpoint.keyring().clone(),
                tables,
            )
            .await;
            Ok(gravest(shorts))
        }
        Err(error) => {
            warn!(
                operation = "keep_envelopes",
                segments = new.len(),
                %error,
                "the live Keyring segments could not be read after the catch-up, so this device \
                 keeps no envelope of them and the next fetch reads the Keyring itself",
            );
            Ok(None)
        }
    }
}

/// Has the device keep the envelopes `tables` map the current Containers to,
/// each taken from the live segment whose generation it is paired with, under
/// the live segments `live` of `master_key_epoch` (spec: KL-19, KL-20).
///
/// A cache's bookkeeping, done after whatever the caller is for has been done:
/// a catch-up, a commit, or a fetch that read the Keyring. So a refusal is said
/// at warning level and fails nothing — the caller holds the key tables it was
/// handed and goes on — and a catalog that has moved past `live` keeps
/// nothing, which is said at debug level: the catch-up that moved it is the one
/// that keeps the next segments'.
pub(crate) async fn keep(
    index: &dyn Index,
    master_key_epoch: MasterKeyEpoch,
    live: LiveKeyringSegments,
    tables: Vec<(Generation, KeyTable)>,
) {
    let segments = tables.len();
    let containers: usize = tables.iter().map(|(_, table)| table.elements().len()).sum();
    match index
        .keep_envelopes(CommittedEnvelopes {
            master_key_epoch,
            live,
            tables,
        })
        .await
    {
        Ok(true) => debug!(
            segments,
            containers, "this device keeps the envelopes of the live Keyring segments",
        ),
        Ok(false) => debug!(
            segments,
            "the catalog no longer stands on the live Keyring segments read, so their envelopes \
             are not kept",
        ),
        Err(error) => warn!(
            operation = "keep_envelopes",
            segments,
            %error,
            "the envelopes of the live Keyring segments could not be kept, so the next fetch \
             reads the Keyring",
        ),
    }
}
