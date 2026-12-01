use std::future::Future;

use coffret_model::{ContainerSummary, ObjectRef};
use tracing::debug;

use crate::commit::ControlListing;
use crate::error::Error;
use crate::fetch::fetch_error::{FetchError, FetchResult};
use crate::missing::Missing;
use crate::object_store::ObjectStore;
use crate::retry::RetryPolicy;

/// Reads the Container `summary` describes with `read`, by the handle the
/// catalog keeps for it and, where that handle no longer opens, by the one a
/// lookup of its name finds (spec: FM-3, FM-15).
///
/// The handle a record carries is a cache, not the Container's identity: a
/// reader that cannot open the object it names falls back to the lookup rather
/// than failing (spec: FM-15). What says it does not open is Storage answering
/// that it holds no such object; any other refusal is about the object the
/// handle reached, and is the answer. The lookup is the one a catalog without a
/// handle makes, and so follows the same rule where a name carries several
/// objects ([`ControlListing::container_object`]).
///
/// Only where the lookup finds an object other than the one the handle named is
/// it read again: a name that finds nothing, or finds the very object that was
/// not there, leaves the run failing with Storage's own answer.
///
/// Hands back the handle the read went through with what it read, so that a
/// caller reading the same Container again in the same run reaches it the same
/// way.
pub(super) async fn read_container<T, F, Fut>(
    listing: &ControlListing,
    store: &dyn ObjectStore,
    retry: &RetryPolicy,
    summary: &ContainerSummary,
    read: F,
) -> FetchResult<(ObjectRef, T)>
where
    F: Fn(ObjectRef) -> Fut,
    Fut: Future<Output = FetchResult<T>>,
{
    let container_id = summary.id;
    let recorded = summary.object_ref.as_ref();
    let object = listing
        .container_object(store, retry, container_id, recorded)
        .await?
        .ok_or(FetchError::ContainerUnreachable { container_id })?;
    let missing = match read(object.clone()).await {
        Ok(read) => return Ok((object, read)),
        Err(error) if recorded.is_some() && names_no_object(&error) => error,
        Err(error) => return Err(error),
    };
    let found = listing
        .container_object(store, retry, container_id, None)
        .await?;
    let Some(found) = found.filter(|found| *found != object) else {
        return Err(missing);
    };
    debug!(
        container = %container_id,
        object = %container_id.object_name(),
        "the catalog's handle for a Container no longer opens; reading the object its name finds",
    );
    let read = read(found.clone()).await?;
    Ok((found, read))
}

/// Whether `error` is Storage saying it holds no object under the handle it
/// was asked for.
fn names_no_object(error: &FetchError) -> bool {
    matches!(
        error,
        FetchError::Storage(Error::NotFound {
            missing: Missing::Object(_),
        })
    )
}
