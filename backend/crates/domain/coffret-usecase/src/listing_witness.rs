//! A store that writes down how a run enumerated Storage.
//!
//! The flows that read the Library's control state — a commit, a catch-up, the
//! remote-head poll, a fetch — list the control objects alone, one control
//! prefix at a time, and reach a Container the catalog keeps no handle for by
//! looking its name up (spec: FM-3, FM-12). Nothing a flow returns says how it
//! listed, and a flow that walked the whole listing would decide exactly what
//! the narrowed one decides, only slower; so the suites that hold the flows to
//! it wrap the store in this and read what it saw.

use std::ops::Range;
use std::sync::Mutex;

use async_trait::async_trait;
use coffret_model::{ContainerId, ObjectRef};

use crate::byte_stream::ByteStream;
use crate::commit_slot::CommitSlot;
use crate::error::Result;
use crate::object_info::ObjectInfo;
use crate::object_page::ObjectPage;
use crate::object_store::ObjectStore;
use crate::page_token::PageToken;
use crate::uploaded_object::UploadedObject;

/// What a run asked of the store's enumeration, wrapped around the real one.
///
/// It forwards every call as it stands, the narrowed listing and the lookup
/// included, so a provider that narrows on the wire is asked to narrow.
pub(crate) struct ListingWitness<'a> {
    inner: &'a dyn ObjectStore,
    seen: Mutex<Seen>,
}

/// What the witness has seen.
#[derive(Default)]
struct Seen {
    /// How many pages of the unnarrowed listing were asked for.
    unnarrowed_pages: usize,
    /// Every name a listing of either kind answered with.
    listed: Vec<String>,
    /// Every name looked up, in the order it was.
    looked_up: Vec<String>,
}

impl<'a> ListingWitness<'a> {
    /// Starts at nothing seen.
    pub(crate) fn around(inner: &'a dyn ObjectStore) -> Self {
        Self {
            inner,
            seen: Mutex::new(Seen::default()),
        }
    }

    /// How many pages of the unnarrowed listing were asked for since.
    pub(crate) fn unnarrowed_pages(&self) -> usize {
        self.seen().unnarrowed_pages
    }

    /// The Containers' names any listing answered with since.
    pub(crate) fn listed_containers(&self) -> Vec<String> {
        self.seen()
            .listed
            .iter()
            .filter(|name| is_container(name))
            .cloned()
            .collect()
    }

    /// Whether a lookup asked for this Container's name since.
    pub(crate) fn looked_up(&self, container_id: ContainerId) -> bool {
        let name = container_id.object_name();
        self.seen().looked_up.contains(&name)
    }

    fn seen(&self) -> std::sync::MutexGuard<'_, Seen> {
        self.seen
            .lock()
            .expect("the witness's own lock is never poisoned")
    }
}

/// Whether an object's name is a Container's: its ID and nothing else before
/// the extension, which no control object's name is (spec: FM-3, FM-12).
fn is_container(name: &str) -> bool {
    name.strip_suffix(ContainerId::STORAGE_EXTENSION)
        .is_some_and(|stem| ContainerId::from_hex(stem).is_ok())
}

#[async_trait]
impl ObjectStore for ListingWitness<'_> {
    async fn put(&self, name: &str, body: ByteStream) -> Result<UploadedObject> {
        self.inner.put(name, body).await
    }

    async fn reserve_create(&self, name: &str) -> Result<CommitSlot> {
        self.inner.reserve_create(name).await
    }

    async fn put_if_absent(&self, slot: &CommitSlot, body: ByteStream) -> Result<ObjectRef> {
        self.inner.put_if_absent(slot, body).await
    }

    fn object_at(&self, slot: &CommitSlot) -> Result<ObjectRef> {
        self.inner.object_at(slot)
    }

    async fn get(&self, object: &ObjectRef, range: Option<Range<u64>>) -> Result<ByteStream> {
        self.inner.get(object, range).await
    }

    async fn list(&self, page: Option<&PageToken>) -> Result<ObjectPage> {
        let listed = self.inner.list(page).await?;
        let mut seen = self.seen();
        seen.unnarrowed_pages += 1;
        seen.listed
            .extend(listed.objects.iter().map(|object| object.name.clone()));
        drop(seen);
        Ok(listed)
    }

    async fn list_by_prefix(&self, prefix: &str, page: Option<&PageToken>) -> Result<ObjectPage> {
        let listed = self.inner.list_by_prefix(prefix, page).await?;
        self.seen()
            .listed
            .extend(listed.objects.iter().map(|object| object.name.clone()));
        Ok(listed)
    }

    async fn objects_named(&self, name: &str) -> Result<Vec<ObjectInfo>> {
        self.seen().looked_up.push(name.to_owned());
        self.inner.objects_named(name).await
    }

    async fn trash(&self, object: &ObjectRef) -> Result<()> {
        self.inner.trash(object).await
    }

    async fn purge(&self, object: &ObjectRef) -> Result<()> {
        self.inner.purge(object).await
    }
}
