use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use async_trait::async_trait;
use coffret_model::ObjectRef;

use crate::byte_stream::ByteStream;
use crate::commit_slot::CommitSlot;
use crate::error::Result;
use crate::object_page::ObjectPage;
use crate::object_store::ObjectStore;
use crate::page_token::PageToken;
use crate::uploaded_object::UploadedObject;

/// How a Keyring replica's name begins (spec: FM-12).
const KEYRING_REPLICA_PREFIX: &str = "key-";

/// A store that counts what a run asks of it, wrapped around the real one.
///
/// One case is about a cost rather than an outcome: a second fetch of a folder
/// nothing happened to must not pull a single Container down again. Nothing the
/// flow returns proves that — an Entry reported skipped could still have been
/// fetched and thrown away — so the case counts the reads instead.
///
/// Another case is about a cost of the opposite kind: reading *one Entry* out of
/// a Pack must not read the Pack. That is a claim about which bytes were asked
/// for and not merely about how many calls were made, so every read is recorded
/// with the range it carried, and the case adds up what was asked of the one
/// object it cares about.
///
/// A third is about a cost of zero. A fetch over a committed Keyring that has
/// lost replicas reads on from the ones that survive and repairs nothing: the
/// repair belongs to the flow that is about to write anyway (spec: KL-11,
/// KL-13), and a read that took it on would turn "restore is permitted on a
/// degraded set" (spec: RV-2) into a write nobody asked for. Nothing the flow
/// returns says that, so the case counts what reached Storage.
///
/// It wraps whatever store the backend handed the suite, so the case counts real
/// requests against a real provider exactly as it counts them in memory.
pub(super) struct CountingStore<'a> {
    inner: &'a dyn ObjectStore,
    reads: AtomicUsize,
    writes: AtomicUsize,
    listings: AtomicUsize,
    /// Every read, in the order it was made: the object and the range asked for,
    /// `None` being a read of the whole object.
    ranges: Mutex<Vec<(ObjectRef, Option<Range<u64>>)>>,
    /// The name each object a listing through this store handed back was
    /// stored under, so that a read can be told for a read of a Keyring
    /// replica whatever form the backend's handles take.
    names: Mutex<BTreeMap<ObjectRef, String>>,
    /// How many of the reads were of a Keyring replica.
    keyring_reads: AtomicUsize,
}

impl<'a> CountingStore<'a> {
    /// Starts counting at nothing.
    pub(super) fn around(inner: &'a dyn ObjectStore) -> Self {
        Self {
            inner,
            reads: AtomicUsize::new(0),
            writes: AtomicUsize::new(0),
            listings: AtomicUsize::new(0),
            ranges: Mutex::new(Vec::new()),
            names: Mutex::new(BTreeMap::new()),
            keyring_reads: AtomicUsize::new(0),
        }
    }

    /// The ranges asked of one object, in the order they were asked for.
    ///
    /// A `None` in the answer is a read of the whole object, which is exactly
    /// what a case about range reads is checking never happened.
    pub(super) fn ranges_of(&self, object: &ObjectRef) -> Vec<Option<Range<u64>>> {
        self.ranges
            .lock()
            .expect("the counting store's own lock is never poisoned")
            .iter()
            .filter(|(read, _)| read == object)
            .map(|(_, range)| range.clone())
            .collect()
    }

    /// How many objects have been read since.
    ///
    /// Control objects included: a run that has a record to replay or a Keyring
    /// to open counts those reads here too, so the number is a Container count
    /// only for a run that needed neither.
    pub(super) fn reads(&self) -> usize {
        self.reads.load(Ordering::Relaxed)
    }

    /// How many objects have been written since, both ways of writing one.
    ///
    /// Unconditional writes and conditional creates together, because what a
    /// case asking this wants to know is whether anything of the run reached
    /// Storage at all — and a fetch places files on this device and writes
    /// nothing to the Library, whatever it found there.
    pub(super) fn writes(&self) -> usize {
        self.writes.load(Ordering::Relaxed)
    }

    /// How many of the objects read since were Keyring replicas, as a listing
    /// through this store named them (spec: FM-12, KL-19).
    ///
    /// Every run a case counts with this lists Storage before it reads a
    /// replica — its catch-up's walk is how it reaches one — so every replica
    /// read is one whose name the store has seen.
    pub(super) fn keyring_reads(&self) -> usize {
        self.keyring_reads.load(Ordering::Relaxed)
    }

    /// How many listing pages have been asked for since.
    pub(super) fn listings(&self) -> usize {
        self.listings.load(Ordering::Relaxed)
    }
}

#[async_trait]
impl ObjectStore for CountingStore<'_> {
    async fn put(&self, name: &str, body: ByteStream) -> Result<UploadedObject> {
        self.writes.fetch_add(1, Ordering::Relaxed);
        self.inner.put(name, body).await
    }

    async fn reserve_create(&self, name: &str) -> Result<CommitSlot> {
        self.inner.reserve_create(name).await
    }

    async fn put_if_absent(&self, slot: &CommitSlot, body: ByteStream) -> Result<ObjectRef> {
        self.writes.fetch_add(1, Ordering::Relaxed);
        self.inner.put_if_absent(slot, body).await
    }

    fn object_at(&self, slot: &CommitSlot) -> Result<ObjectRef> {
        self.inner.object_at(slot)
    }

    async fn get(&self, object: &ObjectRef, range: Option<Range<u64>>) -> Result<ByteStream> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        let replica = self
            .names
            .lock()
            .expect("the counting store's own lock is never poisoned")
            .get(object)
            .is_some_and(|name| name.starts_with(KEYRING_REPLICA_PREFIX));
        if replica {
            self.keyring_reads.fetch_add(1, Ordering::Relaxed);
        }
        self.ranges
            .lock()
            .expect("the counting store's own lock is never poisoned")
            .push((object.clone(), range.clone()));
        self.inner.get(object, range).await
    }

    async fn list(&self, page: Option<&PageToken>) -> Result<ObjectPage> {
        self.listings.fetch_add(1, Ordering::Relaxed);
        let listed = self.inner.list(page).await?;
        self.names
            .lock()
            .expect("the counting store's own lock is never poisoned")
            .extend(
                listed
                    .objects
                    .iter()
                    .map(|object| (object.object_ref.clone(), object.name.clone())),
            );
        Ok(listed)
    }

    async fn trash(&self, object: &ObjectRef) -> Result<()> {
        self.inner.trash(object).await
    }

    async fn purge(&self, object: &ObjectRef) -> Result<()> {
        self.inner.purge(object).await
    }
}
