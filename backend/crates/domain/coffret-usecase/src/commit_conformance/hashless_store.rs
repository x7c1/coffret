use std::ops::Range;

use async_trait::async_trait;
use coffret_model::ObjectRef;

use crate::byte_stream::ByteStream;
use crate::commit_slot::CommitSlot;
use crate::error::Result;
use crate::object_page::ObjectPage;
use crate::object_store::ObjectStore;
use crate::page_token::PageToken;
use crate::uploaded_object::UploadedObject;

/// A store whose listing reports no digest for any object, wrapped around the
/// real one.
///
/// What a provider that names no digest looks like to a commit: nothing in a
/// listing says the bytes under a name are the ones this device read there,
/// so the check before a commit reads every replica (spec: KL-11).
pub(super) struct HashlessStore<'a> {
    inner: &'a dyn ObjectStore,
}

impl<'a> HashlessStore<'a> {
    pub(super) fn around(inner: &'a dyn ObjectStore) -> Self {
        Self { inner }
    }
}

#[async_trait]
impl ObjectStore for HashlessStore<'_> {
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
        let mut listed = self.inner.list(page).await?;
        for object in &mut listed.objects {
            object.hash = None;
        }
        Ok(listed)
    }

    async fn trash(&self, object: &ObjectRef) -> Result<()> {
        self.inner.trash(object).await
    }

    async fn purge(&self, object: &ObjectRef) -> Result<()> {
        self.inner.purge(object).await
    }
}
