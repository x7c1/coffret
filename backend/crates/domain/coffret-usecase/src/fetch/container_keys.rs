use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::sync::Arc;

use coffret_model::{ContainerId, ContainerKeyStatus, IndexCheckpoint, KeyEnvelope};
use tracing::debug;

use crate::commit::{keep_envelopes, LiveTables, ShortKeyring};
use crate::device_state::KeptEnvelope;
use crate::fetch::fetch_error::{FetchError, FetchResult};
use crate::fetch::run::envelope;
use crate::fetch::storage_reads::Origin;
use crate::index::Index;

/// What a fetch opens its Containers with: the envelopes this device keeps of
/// the live Keyring segments its checkpoint names, or the key table it read of
/// those segments where it keeps none of some of them (spec: KL-19, KL-20).
pub(super) enum ContainerKeys {
    /// Every Container the run wants, as this device keeps it.
    Kept(BTreeMap<ContainerId, KeptEnvelope>),
    /// The committed key table, read.
    Read(Arc<LiveTables>),
}

impl ContainerKeys {
    /// The envelope the committed Keyring maps one Container to, or `None`
    /// where it records the key as lost (spec: KL-7, KL-17) — the same answer
    /// whether this device kept it or read it.
    pub(super) fn envelope(&self, container_id: ContainerId) -> FetchResult<Option<KeyEnvelope>> {
        match self {
            Self::Kept(kept) => match kept.get(&container_id) {
                Some(kept) => Ok(match kept.key {
                    ContainerKeyStatus::Envelope(envelope) => Some(envelope),
                    ContainerKeyStatus::KeyLost => None,
                }),
                // Every Container the run asked for has a row, or the key
                // table would have been read instead: one it did not ask for is
                // one these rows say nothing about.
                None => Err(FetchError::UnmappedContainer { container_id }),
            },
            Self::Read(read) => envelope(&read.key_table, container_id),
        }
    }
}

/// The keys `wanted` are opened with, out of what this device keeps where it
/// keeps every one of them from the live Keyring segments `checkpoint` names,
/// and otherwise out of `read` — which reads the live segments as a fetch
/// always has, and whose tables the device then keeps (spec: KL-19).
///
/// Nothing kept reads the Keyring, so nothing is found of its set and the
/// finding is `None` (spec: KL-15). A row taken from a segment no longer live,
/// or under another epoch, is not used: the live segments the checkpoint names
/// are the ones a fetch answers to (spec: KL-3, KL-20). An Index an upgrade
/// left without rows, or a catch-up that could not read the Keyring, is met
/// here, and the fetch reads what it would have read anyway, so a device is
/// never left unable to fetch.
pub(super) async fn container_keys<Read>(
    index: &dyn Index,
    checkpoint: &IndexCheckpoint,
    wanted: &BTreeSet<ContainerId>,
    read: impl FnOnce() -> Read,
) -> FetchResult<(ContainerKeys, Option<ShortKeyring>, Origin)>
where
    Read: Future<Output = FetchResult<(Arc<LiveTables>, Option<ShortKeyring>, Origin)>>,
{
    let kept = index.kept_envelopes(wanted).await?;
    let unkept = wanted
        .iter()
        .filter(|id| !kept.get(id).is_some_and(|kept| kept.taken_at(checkpoint)))
        .count();
    if unkept == 0 {
        return Ok((ContainerKeys::Kept(kept), None, Origin::Device));
    }
    debug!(
        wanted = wanted.len(),
        unkept,
        segments = checkpoint.keyring().segments().len(),
        "this device keeps no envelope of the live Keyring segments for some of the Containers, \
         so the fetch reads the Keyring",
    );
    let (read, short, origin) = read().await?;
    keep_envelopes(
        index,
        checkpoint.master_key_epoch(),
        checkpoint.keyring().clone(),
        read.tables.clone(),
    )
    .await;
    Ok((ContainerKeys::Read(read), short, origin))
}

/// The one of the run's two findings about the committed Keyring that says the
/// most: `caught`, what the catch-up's read found, and `read`, what the fetch's
/// own read found (spec: KL-15).
///
/// Both reads happen only where the catch-up read the set and this device
/// could not keep what it read, and they walk one generation through one
/// listing, so the two are about one set and adding them up would count one
/// loss twice. A position established as lost outranks a replica Storage
/// merely did not hand over, which the next read may fetch. Between two of the
/// same weight the catch-up's stands.
pub(super) fn graver(
    caught: Option<ShortKeyring>,
    read: Option<ShortKeyring>,
) -> Option<ShortKeyring> {
    match (caught, read) {
        (Some(caught), Some(read)) if read.established() && !caught.established() => Some(read),
        (Some(caught), _) => Some(caught),
        (None, read) => read,
    }
}

#[cfg(test)]
mod tests {
    use coffret_model::Generation;

    use super::*;

    fn finding(lost: u16, unfetched: u16) -> ShortKeyring {
        ShortKeyring::new(
            Generation::new(2).expect("2 is a generation"),
            3,
            lost,
            unfetched,
        )
    }

    #[test]
    fn a_loss_the_catch_up_established_is_not_dropped_by_the_fetchs_own_read() {
        assert_eq!(
            graver(Some(finding(1, 0)), Some(finding(0, 1))),
            Some(finding(1, 0)),
        );
    }

    #[test]
    fn a_loss_the_fetchs_own_read_established_outranks_a_withheld_replica() {
        assert_eq!(
            graver(Some(finding(0, 1)), Some(finding(1, 0))),
            Some(finding(1, 0)),
        );
    }

    #[test]
    fn between_two_of_one_weight_the_catch_ups_stands() {
        assert_eq!(
            graver(Some(finding(1, 0)), Some(finding(2, 0))),
            Some(finding(1, 0)),
        );
        assert_eq!(
            graver(Some(finding(0, 1)), Some(finding(0, 2))),
            Some(finding(0, 1)),
        );
    }

    #[test]
    fn a_finding_of_either_read_alone_is_the_runs() {
        assert_eq!(graver(Some(finding(1, 0)), None), Some(finding(1, 0)));
        assert_eq!(graver(None, Some(finding(0, 1))), Some(finding(0, 1)));
        assert_eq!(graver(None, None), None);
    }
}
