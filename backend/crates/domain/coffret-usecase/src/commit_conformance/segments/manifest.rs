//! A manifest of several live segments, adopted by a device with nothing
//! (spec: CK-9, FM-16).

use coffret_model::ControlObjectName;

use crate::commit::{catch_up, read_committed};
use crate::commit_conformance::commit_under_test::CommitUnderTest;
use crate::commit_conformance::fixtures::{container_id, control_keys, policy};
use crate::commit_conformance::library::{mapped, Library};
use crate::error_chains::every_link;

use super::{commit_each, unmerged};

/// CK-9, RV-1, FM-16, KL-20: a manifest listing several live segments is
/// adopted, and the device that adopts it stands on every one of them.
pub async fn a_manifest_of_several_live_segments_is_adopted(fixture: &CommitUnderTest) {
    let store = fixture.store();
    let index = fixture.index();
    let keys = control_keys();
    commit_each(store, index, &[1], &unmerged()).await;
    let checkpointing = unmerged().with_checkpoint_threshold(0);
    let records = commit_each(store, index, &[2], &checkpointing).await;
    let head = records[0].generation();
    let library = Library::read(store).await;
    let (stored, manifest) = library.checkpoint(store, head).await;
    assert!(manifest.is_some(), "the checkpoint is a manifest");
    let live = library.live(store, head).await.0;
    assert_eq!(
        live.segments().len(),
        3,
        "the first head's, and one per commit"
    );
    assert_eq!(stored.checkpoint().keyring(), &live);

    let other = fixture.other();
    let caught = catch_up(store, other, &keys, &policy().retry)
        .await
        .expect("a device with nothing adopts the manifest");
    let standing = other
        .snapshot()
        .await
        .expect("the adopting device stands at a committed state");
    assert_eq!(
        standing.adopted_from(),
        Some(&ControlObjectName::index_snapshot(head)),
        "the manifest is what it started from",
    );
    assert_eq!(standing.checkpoint().keyring(), &live);
    let read = read_committed(store, other, &keys, &policy().retry, &caught.listing, &live)
        .await
        .unwrap_or_else(|error| panic!("the live segments must read: {}", every_link(&error)));
    assert_eq!(
        mapped(read.key_table.elements()),
        vec![container_id(1), container_id(2)],
    );
}
