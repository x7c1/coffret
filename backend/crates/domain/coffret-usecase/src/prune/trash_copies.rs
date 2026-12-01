use coffret_model::ObjectRef;

use crate::commit::{CommitError, CommitPolicy};
use crate::error::Error;
use crate::object_store::ObjectStore;

/// Trashes every object listed under one name — a Keyring replica's, a
/// piece's, or an older Snapshot's — and says whether any was there to trash.
///
/// Every copy, because on a Storage whose names are not unique a replica or a
/// piece name can carry several (spec: KL-14, FM-12), and a copy left behind
/// is the object left behind. One already gone is where the run was taking
/// it; the first failure is what the object is reported with, after the rest
/// have been tried.
pub(super) async fn trash_copies(
    store: &dyn ObjectStore,
    policy: &CommitPolicy,
    copies: &[ObjectRef],
) -> Result<bool, CommitError> {
    let mut trashed = false;
    let mut failed = None;
    for object in copies {
        match policy.retry.run("trash", || store.trash(object)).await {
            Ok(()) => trashed = true,
            Err(Error::NotFound { .. }) => {}
            Err(error) => {
                failed.get_or_insert(CommitError::from(error));
            }
        }
    }
    match failed {
        Some(cause) => Err(cause),
        None => Ok(trashed),
    }
}
