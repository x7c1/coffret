//! What a commit writes to the Keyring, and what it reads of it before it
//! writes (spec: FM-15, FM-17, KL-11, KL-20), with a module of cases for each:
//! what a commit writes, a Library of one whole generation, the replicas read
//! before a commit, the segments merged and rebuilt, and an adopted manifest.
//! The helpers the cases share are here.

use coffret_model::{ContainerKind, ControlObjectName, Generation, JournalRecord};

use crate::commit::{commit_batch, CommitPolicy, PreparedBatch, SegmentPolicy};
use crate::commit_conformance::counting_store::CountingStore;
use crate::commit_conformance::fixtures::{
    container_id, control_keys, policy, prepared, request_under,
};
use crate::commit_conformance::library::Library;
use crate::index::Index;
use crate::object_store::ObjectStore;

mod writes;
pub use writes::{
    a_commit_adding_no_container_writes_no_keyring_object,
    a_commit_writes_only_the_segment_it_adds, a_lost_newest_segment_mapping_nothing_is_replaced,
};

mod whole_generation;
pub use whole_generation::a_library_of_one_whole_generation_commits_segments_beside_it;

mod replica_reads;
pub use replica_reads::{
    a_replica_listed_unchanged_is_not_read_again, a_replica_whose_digest_changed_is_read_again,
    every_replica_is_read_where_the_store_reports_no_digest,
};

mod merges;
pub use merges::{
    a_commit_adding_no_container_leaves_a_stale_segment_live,
    a_commit_carries_over_at_most_the_cap_from_rebuilds_and_merges,
    a_mostly_stale_segment_is_rebuilt_in_the_record_that_adds_a_segment,
    small_segments_are_merged_a_segments_worth_at_a_time,
    small_segments_are_merged_in_the_record_that_adds_a_segment,
};

mod manifest;
pub use manifest::a_manifest_of_several_live_segments_is_adopted;

/// The batch that adds the Container `seed` names, with one file at a path of
/// its own.
fn adding(seed: u8) -> PreparedBatch {
    let path = format!("albums/{seed}.jpg");
    PreparedBatch::adding(vec![prepared(seed, ContainerKind::OneFile, &[&path])])
}

/// The suite's policy with small segments never merged, so that a case sees
/// one segment per commit.
fn unmerged() -> CommitPolicy {
    policy().with_segment_policy(SegmentPolicy {
        small_segment_limit: usize::MAX,
        ..SegmentPolicy::default()
    })
}

/// Commits one Container a batch, `seeds` in order, each uploaded first.
async fn commit_each(
    store: &dyn ObjectStore,
    index: &dyn Index,
    seeds: &[u8],
    policy: &CommitPolicy,
) -> Vec<JournalRecord> {
    let keys = control_keys();
    let mut records = Vec::new();
    for seed in seeds {
        Library::upload_container(store, container_id(*seed)).await;
        records.push(
            commit_batch(request_under(
                store,
                index,
                &keys,
                adding(*seed),
                policy.clone(),
            ))
            .await
            .unwrap_or_else(|failure| panic!("committing {seed} must succeed: {}", failure.error))
            .record,
        );
    }
    records
}

/// The Keyring replica names a store was written, by generation.
fn replicas_written(counting: &CountingStore<'_>) -> Vec<(Generation, String)> {
    counting
        .written()
        .into_iter()
        .filter_map(|name| match ControlObjectName::parse(&name) {
            Ok(ControlObjectName::KeyringReplica { generation, .. }) => Some((generation, name)),
            _ => None,
        })
        .collect()
}
