use std::collections::BTreeMap;

use futures_util::future::join_all;
use tracing::warn;

use coffret_model::{ControlObjectName, KeyTable, KeyringCommitment};

use super::repair::repair;
use super::walked::{Found, Walked};
use crate::commit::commit_error::{CommitError, CommitResult, UnusableReplica};
use crate::commit::commit_policy::CommitPolicy;
use crate::commit::control_keys::ControlKeys;
use crate::commit::control_listing::ControlListing;
use crate::commit::keyring::{read_position, replica_name};
use crate::commit::keyring_repair::KeyringRepair;
use crate::device_state::VerifiedReplica;
use crate::object_store::ObjectStore;
use crate::provider_hash::ProviderHash;
use crate::retry::RetryPolicy;

/// What the check of one live segment found.
pub(super) struct SegmentCheck {
    /// Whether the segment is complete or lost, and what it holds.
    pub(super) outcome: Checked,
    /// The positions shown valid by reading them, or carried over unread, with
    /// the digest each was listed under.
    pub(super) verified: BTreeMap<String, VerifiedReplica>,
    /// How many positions were shown valid by their listed digest alone.
    pub(super) unread: usize,
    /// How many positions were read.
    pub(super) reads: usize,
}

/// The verdict about one live segment.
pub(super) enum Checked {
    /// Every position is valid, now that the repair put back the ones that
    /// were not.
    Complete {
        /// The key table, where a position was read.
        table: Option<KeyTable>,
        /// How many elements it holds.
        elements: u64,
        /// The repair performed, where one was.
        repair: Option<KeyringRepair>,
    },
    /// No position is valid, and none is merely unfetched.
    Lost {
        /// The last position the walk found lost.
        replica: u16,
        /// What that position was refused for.
        cause: UnusableReplica,
    },
}

/// What the walk of one live segment found, before anything is decided about
/// it: each position as the walk left it, and what reading some of them yielded.
pub(super) struct Walk {
    /// Every position the segment declares, in position order.
    pub(super) walked: Vec<Walked>,
    /// The key table, where a position was read.
    pub(super) table: Option<KeyTable>,
    /// How many elements the segment holds, where a position was read or this
    /// device recorded it when it verified one.
    pub(super) elements: Option<u64>,
    /// The positions shown valid by reading them, or carried over unread, with
    /// the digest each was listed under.
    pub(super) verified: BTreeMap<String, VerifiedReplica>,
    /// How many positions were shown valid by their listed digest alone.
    pub(super) unread: usize,
    /// How many positions were read.
    pub(super) reads: usize,
}

impl Walk {
    /// How many positions the walk found valid.
    pub(super) fn valid(&self) -> usize {
        self.walked
            .iter()
            .filter(|position| matches!(position.found, Found::Valid))
            .count()
    }

    /// Whether any position is not valid.
    pub(super) fn in_need(&self) -> bool {
        self.walked
            .iter()
            .any(|position| !matches!(position.found, Found::Valid))
    }
}

/// Walks every position of one live segment, showing each valid by its listed
/// digest where the listing holds it unchanged since this device verified it,
/// and by reading it otherwise (see [`examine`](super::examine)).
///
/// It decides nothing and repairs nothing: what the walk found is the caller's
/// to act on — the check before a commit repairs it, and the check a freeze
/// makes before it scans reports it (spec: KL-11, KL-15).
pub(super) async fn walk(
    store: &dyn ObjectStore,
    keys: &ControlKeys,
    retry: &RetryPolicy,
    listing: &ControlListing,
    segment: &KeyringCommitment,
    recorded: &BTreeMap<String, VerifiedReplica>,
) -> CommitResult<Walk> {
    let names = (0..segment.replica_count())
        .map(|index_of| replica_name(segment, index_of))
        .collect::<CommitResult<Vec<_>>>()?;

    let mut verified = BTreeMap::new();
    let mut elements = None;
    // Which positions the listing shows unchanged since this device verified
    // them: those are valid without a read.
    let unchanged: Vec<Option<&VerifiedReplica>> = names
        .iter()
        .map(|name| listed_unchanged(listing, name, recorded))
        .collect();
    for (name, unchanged) in names.iter().zip(&unchanged) {
        if let Some(replica) = unchanged {
            elements.get_or_insert(replica.elements);
            verified.insert(name.to_string(), (*replica).clone());
        }
    }
    let unread = unchanged.iter().flatten().count();

    // Every other position is read at once: the walk is a full one whatever
    // answers, so nothing a read finds decides whether the next is made.
    let reads = join_all(
        names
            .iter()
            .zip(&unchanged)
            .map(|(name, unchanged)| async move {
                match unchanged {
                    Some(_) => None,
                    None => Some(
                        read_position(store, keys, retry, listing, name, segment.set_digest())
                            .await,
                    ),
                }
            }),
    )
    .await;
    let read_count = reads.iter().flatten().count();

    let mut table: Option<KeyTable> = None;
    let mut walked: Vec<Walked> = Vec::new();
    for (index_of, (name, read)) in (0u16..).zip(names.into_iter().zip(reads)) {
        let found = match read {
            None => Found::Valid,
            Some(Ok((key_table, hash))) => {
                let count = key_table.elements().len() as u64;
                elements.get_or_insert(count);
                if let Some(provider_hash) = hash {
                    verified.insert(
                        name.to_string(),
                        VerifiedReplica {
                            provider_hash,
                            elements: count,
                        },
                    );
                }
                table.get_or_insert(key_table);
                Found::Valid
            }
            Some(Err(UnusableReplica::Unfetchable(error))) => Found::Unfetchable(error),
            Some(Err(cause)) => Found::Lost(cause),
        };
        walked.push(Walked::at(index_of, name, found));
    }
    Ok(Walk {
        walked,
        table,
        elements,
        verified,
        unread,
        reads: read_count,
    })
}

/// Checks one live segment, repairing the positions in need (see
/// [`examine`](super::examine)).
pub(super) async fn check_segment(
    store: &dyn ObjectStore,
    keys: &ControlKeys,
    policy: &CommitPolicy,
    listing: &ControlListing,
    segment: &KeyringCommitment,
    recorded: &BTreeMap<String, VerifiedReplica>,
) -> CommitResult<SegmentCheck> {
    let generation = segment.generation();
    let walk = walk(store, keys, &policy.retry, listing, segment, recorded).await?;
    let valid = walk.valid();
    let in_need = walk.in_need();
    let Walk {
        mut walked,
        table,
        elements,
        verified,
        unread,
        reads: read_count,
    } = walk;

    if valid == 0 {
        let lost = walked
            .iter()
            .all(|position| matches!(position.found, Found::Lost(_)));
        // A segment declares at least one replica (spec: KL-2), so the walk
        // above always leaves a verdict behind; the fallback is what keeps that
        // invariant from having to be unwrapped.
        let (replica, cause) = walked
            .pop()
            .and_then(|last| last.found.unusable().map(|cause| (last.index_of, cause)))
            .unwrap_or((0, UnusableReplica::Absent));
        if lost {
            warn!(
                generation = generation.get(),
                replicas = segment.replica_count(),
                "no replica of a live Keyring segment is valid; the commit replaces it with a \
                 segment of its current elements",
            );
            return Ok(SegmentCheck {
                outcome: Checked::Lost { replica, cause },
                verified: BTreeMap::new(),
                unread,
                reads: read_count,
            });
        }
        return Err(CommitError::KeyringUnreadable {
            generation,
            replica,
            cause,
        });
    }

    if !in_need {
        return Ok(SegmentCheck {
            outcome: Checked::Complete {
                table,
                elements: elements.unwrap_or_default(),
                repair: None,
            },
            verified,
            unread,
            reads: read_count,
        });
    }

    // A repair needs the content, and the positions shown valid by their
    // digest were not read: one of them is read now.
    let held = match table {
        Some(table) => table,
        None => read_one(store, keys, &policy.retry, listing, segment, &walked).await?,
    };
    let repair = repair(store, keys, &policy.retry, segment, &held, walked).await?;
    Ok(SegmentCheck {
        outcome: Checked::Complete {
            elements: held.elements().len() as u64,
            table: Some(held),
            repair,
        },
        verified,
        unread,
        reads: read_count + 1,
    })
}

/// The record of `name`, where the listing holds a copy of it under the
/// digest this device recorded when it verified it.
fn listed_unchanged<'r>(
    listing: &ControlListing,
    name: &ControlObjectName,
    recorded: &'r BTreeMap<String, VerifiedReplica>,
) -> Option<&'r VerifiedReplica> {
    let spelling = name.to_string();
    let replica = recorded.get(&spelling)?;
    listing
        .replica_hashes(&spelling)
        .iter()
        .flatten()
        .any(|hash: &ProviderHash| hash == &replica.provider_hash)
        .then_some(replica)
}

/// The key table of a segment whose valid positions were all shown valid by
/// their digest, read from the first of them that reads back valid.
async fn read_one(
    store: &dyn ObjectStore,
    keys: &ControlKeys,
    retry: &RetryPolicy,
    listing: &ControlListing,
    segment: &KeyringCommitment,
    walked: &[Walked],
) -> CommitResult<KeyTable> {
    let mut last = None;
    for position in walked
        .iter()
        .filter(|position| matches!(position.found, Found::Valid))
    {
        match read_position(
            store,
            keys,
            retry,
            listing,
            &position.name,
            segment.set_digest(),
        )
        .await
        {
            Ok((table, _)) => return Ok(table),
            Err(cause) => last = Some((position.index_of, cause)),
        }
    }
    let (replica, cause) = last.unwrap_or((0, UnusableReplica::Absent));
    Err(CommitError::KeyringUnreadable {
        generation: segment.generation(),
        replica,
        cause,
    })
}
