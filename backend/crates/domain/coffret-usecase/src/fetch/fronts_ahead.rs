use std::collections::{BTreeMap, BTreeSet};

use coffret_format::unwrap_container_key;
use coffret_model::{ContainerId, ContainerSummary, Redacted};
use tracing::{debug, info, warn};

use crate::commit::ControlListing;
use crate::fetch::container_keys::{container_keys, ContainerKeys};
use crate::fetch::container_object::read_container;
use crate::fetch::entry_run::{key_table, listed};
use crate::fetch::fetch_error::FetchResult;
use crate::fetch::fetch_memory::FetchMemory;
use crate::fetch::fronts_request::FrontsRequest;
use crate::fetch::parcel_read::front;
use crate::fetch::storage_reads::Origin;
use crate::library_keys::LibraryKeys;
use crate::object_store::ObjectStore;
use crate::retry::RetryPolicy;

/// Reads the front of each of `containers` that `memory` does not keep, and
/// keeps it there, so that the first Entry fetched out of one costs its parcels
/// alone (spec: FM-2, PK-16).
///
/// What a process does when somebody lists a folder: the first page of a book
/// not yet read otherwise costs three round trips — the header, the meta
/// section, and the parcel — and the first two are the same whichever Entry is
/// wanted. The front names no Entry, so what the provider learns from these
/// reads is that the Containers were opened, which the fill a page opens would
/// show it anyway (spec: PK-16, PK-20).
///
/// `containers` are the ones a caller chose, in the order it wants them read,
/// and their summaries are looked up by ID — never the subtree they hold
/// Entries in, however much lies there. A Container kept already costs
/// nothing, and where every one is, nothing at all is asked of Storage or of
/// the catalog's checkpoint. Otherwise the listing comes out of the memory as
/// an Entry fetch's would, the envelopes out of what this device keeps, and
/// the committed key table — read and kept where they are not — only where it
/// keeps none of some of them (spec: KL-19); each front is opened under its
/// Container's key before it is kept, as one read by a fetch is.
///
/// A Container whose front cannot be read or will not open is said and passed
/// over: these reads are ahead of anybody asking, so the fetch that does ask
/// meets the same refusal and is who answers for it. What fails the whole is
/// what every Container would meet — the catalog, the listing, the key table.
///
/// Answers with how many fronts were read.
pub async fn read_fronts(
    request: FrontsRequest<'_>,
    containers: &[ContainerId],
) -> FetchResult<usize> {
    let FrontsRequest {
        store,
        index,
        keys,
        memory,
        policy,
    } = request;
    let wanted: Vec<ContainerId> = containers
        .iter()
        .copied()
        .filter(|container_id| memory.front(*container_id).is_none())
        .collect();
    if wanted.is_empty() {
        debug!(
            containers = containers.len(),
            "every front a listing would read is kept, so none is read",
        );
        return Ok(0);
    }
    let Some(checkpoint) = index.checkpoint().await? else {
        // A Library that has committed nothing has no Container to open.
        return Ok(0);
    };
    let (listing, listing_origin) =
        listed(store, index, &policy.retry, memory, &checkpoint).await?;
    let wanted_ids: BTreeSet<ContainerId> = wanted.iter().copied().collect();
    let (container_keys, _, key_table_origin) =
        container_keys(index, &checkpoint, &wanted_ids, || {
            key_table(
                store,
                index,
                keys,
                &policy.retry,
                &listing,
                checkpoint.keyring(),
                Some(memory),
            )
        })
        .await?;
    let summaries: BTreeMap<ContainerId, ContainerSummary> = index
        .containers_among(&wanted_ids)
        .await?
        .into_iter()
        .map(|summary| (summary.id, summary))
        .collect();

    let ahead = Ahead {
        store,
        retry: &policy.retry,
        keys,
        memory,
        listing: &listing,
        container_keys: &container_keys,
    };
    let mut read = 0;
    for container_id in wanted {
        let Some(summary) = summaries.get(&container_id) else {
            // Gone from the current set since the caller chose it: nothing
            // fetches out of it any more.
            continue;
        };
        match ahead.front_of(summary).await {
            Ok(true) => read += 1,
            Ok(false) => {}
            Err(error) => warn!(
                container = %container_id,
                error = %error.redacted(),
                "a Container's front read ahead of a fetch was refused",
            ),
        }
    }
    info!(
        read,
        "read the fronts of a listed folder's Containers ahead of a fetch",
    );
    debug!(
        listings = listing_origin.reads(),
        key_tables = key_table_origin.reads(),
        fronts = read,
        "what a read of fronts ahead read from Storage",
    );
    Ok(read)
}

/// What every front read ahead for one listing shares.
struct Ahead<'a> {
    store: &'a dyn ObjectStore,
    retry: &'a RetryPolicy,
    keys: &'a LibraryKeys,
    memory: &'a FetchMemory,
    listing: &'a ControlListing,
    container_keys: &'a ContainerKeys,
}

impl Ahead<'_> {
    /// Reads and keeps the front of the Container `summary` describes, and
    /// says whether it read it: a Container the Keyring records as key-lost
    /// has a front nothing can open, and is left for the fetch that reports it
    /// (spec: KL-7, KL-17); one a fetch is reading already is waited for
    /// rather than read a second time, and one kept since it was chosen is
    /// not read at all.
    async fn front_of(&self, summary: &ContainerSummary) -> FetchResult<bool> {
        let container_id = summary.id;
        let Some(envelope) = self.container_keys.envelope(container_id)? else {
            return Ok(false);
        };
        let key = unwrap_container_key(self.keys.container_wrap(), &container_id, &envelope)?;
        let key = &key;
        let (_, (_, origin)) = read_container(
            self.listing,
            self.store,
            self.retry,
            summary,
            |object| async move {
                front::outline(
                    self.store,
                    self.retry,
                    Some(self.memory),
                    container_id,
                    &object,
                    summary.ciphertext_len.get(),
                    key,
                )
                .await
            },
        )
        .await?;
        Ok(origin == Origin::Read)
    }
}
