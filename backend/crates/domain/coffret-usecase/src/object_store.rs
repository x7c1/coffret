use std::ops::Range;

use async_trait::async_trait;
use coffret_model::ObjectRef;

use crate::byte_stream::ByteStream;
use crate::commit_slot::CommitSlot;
use crate::error::{Error, Result};
use crate::object_info::ObjectInfo;
use crate::object_page::ObjectPage;
use crate::page_token::PageToken;
use crate::uploaded_object::UploadedObject;

/// How many pages the default [`ObjectStore::objects_named`] reads before it
/// calls the listing broken.
///
/// A provider that keeps handing back a token that makes no progress would
/// otherwise leave the lookup spinning instead of failing. The same bound the
/// commit flow's own walk of the listing holds itself to.
const MAX_LOOKUP_PAGES: usize = 100_000;

/// Everything coffret asks of a Storage provider.
///
/// Storage sits outside the trust boundary and only ever sees ciphertext, so
/// the port is deliberately small: put bytes under a name, get them back,
/// enumerate what is there (all of it, the names that start one way, or one
/// name), and remove things. What providers disagree about —
/// multipart against resumable uploads, keys against minted file IDs, an ETag
/// against an MD5 — stays inside an adapter.
///
/// Two pieces of the contract are load-bearing for the layer above, and an
/// adapter that gets them wrong breaks the Library rather than one call:
///
/// - **Conditional create.** [`reserve_create`](Self::reserve_create) followed
///   by [`put_if_absent`](Self::put_if_absent) is the commit primitive: of
///   several writers consuming the same slot, exactly one succeeds and the rest
///   see [`Error::AlreadyExists`](crate::Error::AlreadyExists) (spec: CP-3). A
///   lost race must never be reported as a transport failure, and a transport
///   failure must never be reported as a lost race. A slot is bound to the
///   name it was reserved for, so the exclusion holds however the winner and
///   the losers differ in what they are writing;
///   [`object_at`](Self::object_at) is how a loser reaches the winner's
///   object.
/// - **Two removals.** [`trash`](Self::trash) is recoverable and is what
///   removing a Container means; [`purge`](Self::purge) is irreversible and is
///   what Master Key rotation does to old-epoch control objects, which is why it
///   is only successful once a read-back confirms the object is gone.
///
/// The trait is object safe, so a caller can hold `Arc<dyn ObjectStore>` and be
/// written once against whichever provider a Library is configured for.
#[async_trait]
pub trait ObjectStore: Send + Sync {
    /// Writes `body` under `name`. A store keyed by name replaces anything already
    /// stored there; one that mints identifiers stores a second object beside it.
    ///
    /// This is the unconditional write, for Containers and Keyring replicas.
    /// A Container's name is drawn from its own random identifier, so two
    /// writers cannot pick the same one; a Keyring replica's name determines
    /// its content — the key table its digest binds — so two devices
    /// repairing the same replica write the same key table, and the objects differ only in
    /// the nonce each sealed it with (spec: KL-14, FM-11), which leaves the
    /// duplicate harmless. Either way there is no race to lose. Whether the
    /// bytes travel as one request, as multipart parts, or through a resumable
    /// session is the adapter's business.
    ///
    /// The answer carries the provider's digest of what it stored, where the
    /// provider names one in its answer to the write, so the caller can confirm
    /// the object arrived whole without listing Storage afterwards. An adapter
    /// whose provider always names one refuses an answer that does not, with
    /// [`Error::MalformedResponse`](crate::Error::MalformedResponse).
    async fn put(&self, name: &str, body: ByteStream) -> Result<UploadedObject>;

    /// Reserves a slot for one conditional create of an object called `name`.
    ///
    /// The name is fixed here rather than at the create, so that one
    /// reservation cannot be consumed under two names: a control head decides its
    /// successor's name when it hands out the slot, and the writers that start
    /// from that head therefore all aim at the same object (spec: CP-2).
    ///
    /// Reserving creates nothing, and it does not stop another writer from
    /// reserving too: on a name-keyed store it is idempotent per name — every
    /// reservation of one name is the same slot — and on a store that mints
    /// identifiers each call mints a fresh one. Exclusion comes from the single
    /// reservation a head carries, never from two writers reserving the same
    /// name independently, and the race itself is decided by
    /// [`put_if_absent`](Self::put_if_absent), not here.
    async fn reserve_create(&self, name: &str) -> Result<CommitSlot>;

    /// Writes `body` into `slot`, only if the slot is still free.
    ///
    /// The name comes from the slot, so there is no spelling for consuming one
    /// reservation under another name.
    ///
    /// Returns [`Error::AlreadyExists`](crate::Error::AlreadyExists) — and
    /// leaves what is stored untouched — when another writer got there first.
    async fn put_if_absent(&self, slot: &CommitSlot, body: ByteStream) -> Result<ObjectRef>;

    /// The object a slot holds, as this store's own handle for it.
    ///
    /// A writer that lost the race — or never learned whether it won — has to
    /// fetch what is actually at the slot and compare it to its own candidate
    /// (spec: CP-4, CP-5, CK-11). It cannot look the object up by name: on a
    /// store that mints identifiers, names are not unique, so a by-name lookup
    /// could answer with a different object that happens to share the name.
    /// Pass the handle this returns to [`get`](Self::get); an empty slot is
    /// [`Error::NotFound`](crate::Error::NotFound) from there, not from here.
    fn object_at(&self, slot: &CommitSlot) -> Result<ObjectRef>;

    /// Reads an object back, whole or over a half-open byte range.
    ///
    /// A range beyond the end of the object is the provider's to reject; a
    /// missing object is [`Error::NotFound`](crate::Error::NotFound).
    async fn get(&self, object: &ObjectRef, range: Option<Range<u64>>) -> Result<ByteStream>;

    /// Lists one page of the live objects, resuming from `page`.
    ///
    /// Trashed objects are not live and never appear. Pass `None` for the first
    /// page and then the previous page's [`ObjectPage::next`] until it is
    /// `None`; over a listing that nothing else is writing to, that walks every
    /// object exactly once.
    ///
    /// This is the walk of everything: every Container as well as every
    /// control object, so its cost grows with the Library. It is for an
    /// operation that has to see every object, such as one reporting the
    /// Containers no record names (spec: OC-1, OC-4). No commit, catch-up,
    /// poll, fetch, settlement or restore walks it: they need the control
    /// objects alone (spec: FM-12, RV-1), which they list by control prefix
    /// with [`list_by_prefix`](Self::list_by_prefix), and reach a Container by
    /// its catalog handle or by [`objects_named`](Self::objects_named),
    /// cleaning up this device's own orphans included (spec: OC-2).
    async fn list(&self, page: Option<&PageToken>) -> Result<ObjectPage>;

    /// Lists one page of the live objects whose name starts with `prefix`,
    /// resuming from `page`.
    ///
    /// The paging contract is [`list`](Self::list)'s: trashed objects never
    /// appear, a page can be empty and still carry a `next`, and walking from
    /// `None` until `next` is `None` over a listing nothing else is writing to
    /// yields each matching object exactly once. A token resumes only the
    /// listing that issued it, so one handed out here is passed back here, with
    /// the same prefix, and never to `list`. The empty prefix matches every
    /// name, so it walks what `list` walks.
    ///
    /// It takes one prefix rather than several. S3's `ListObjectsV2` narrows by
    /// one prefix, so a call taking several would have to run one walk after
    /// another behind a page token of the adapter's own invention, and a caller
    /// wanting the three kinds of control object (`head-`, `idx-`, `key-`) is
    /// better served by three plain walks: what keeps the walk short is leaving
    /// the Containers out — 32 hex digits, which no control prefix starts with
    /// (spec: FM-3, FM-12) — not the number of walks.
    ///
    /// Matching is by the bytes of the name, case included. A provider whose
    /// own narrowing is looser — Drive's `contains`, which matches from the
    /// start of any word of a name — has its adapter keep only the names that
    /// really start with `prefix`, so what a caller is handed is exact on
    /// every store.
    ///
    /// The default reads [`list`](Self::list) and keeps the matching names of
    /// each page, which is correct on any store and narrows nothing on the
    /// wire; an adapter whose provider can narrow overrides it.
    async fn list_by_prefix(&self, prefix: &str, page: Option<&PageToken>) -> Result<ObjectPage> {
        let mut listed = self.list(page).await?;
        listed
            .objects
            .retain(|object| object.name.starts_with(prefix));
        Ok(listed)
    }

    /// The live objects called exactly `name`, or none.
    ///
    /// On a store keyed by name the name is the key, so this answers with one
    /// object at most. On a store that mints identifiers names are not unique,
    /// and this answers with every live object under the name, in no promised
    /// order: which of two copies is the one a caller wants is not something
    /// the store can tell. Two heads under one name are two successors of one
    /// head, a Library the caller has to stop on (spec: CP-3, FM-12), while two
    /// copies of one Keyring replica are a benign duplicate either of which may
    /// read back valid (spec: KL-14) — so the caller, which knows what the name
    /// stands for, decides, and an adapter that kept one would decide for it.
    ///
    /// Trashed objects are not live and never appear.
    ///
    /// The default walks [`list`](Self::list) to its end and keeps the objects
    /// under the name, which is correct on any store and reads the whole
    /// listing; an adapter whose provider can look a name up overrides it.
    async fn objects_named(&self, name: &str) -> Result<Vec<ObjectInfo>> {
        let mut found = Vec::new();
        let mut token = None;
        let mut pages = 0;
        loop {
            let page = self.list(token.as_ref()).await?;
            found.extend(
                page.objects
                    .into_iter()
                    .filter(|object| object.name == name),
            );
            pages += 1;
            match page.next {
                None => return Ok(found),
                Some(_) if pages >= MAX_LOOKUP_PAGES => {
                    return Err(Error::ListingPastCap {
                        pages,
                        source: None,
                    })
                }
                Some(next) => token = Some(next),
            }
        }
    }

    /// Removes an object recoverably.
    ///
    /// It leaves the listing, and the provider keeps the bytes where a person
    /// can still get them back. The [`ObjectRef`] stays valid: a trashed object
    /// is the same object, and [`purge`](Self::purge) still accepts it.
    async fn trash(&self, object: &ObjectRef) -> Result<()>;

    /// Removes an object irreversibly, live or already trashed.
    ///
    /// Master Key rotation is only complete once every reachable old-epoch
    /// control object has been deleted rather than trashed, because those are
    /// exactly what a leaked old Recovery Code could open (spec: MR-3), so this
    /// confirms the deletion by reading back and fails with
    /// [`Error::NotPurged`](crate::Error::NotPurged) if the object is still
    /// there. Purging something already gone succeeds, so a rotation that was
    /// interrupted can simply be run again.
    async fn purge(&self, object: &ObjectRef) -> Result<()>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::InMemoryStore;

    /// A store that implements only what the trait requires, over an
    /// in-memory one, so the trait's own defaults are what answer.
    struct RequiredOnly(InMemoryStore);

    #[async_trait]
    impl ObjectStore for RequiredOnly {
        async fn put(&self, name: &str, body: ByteStream) -> Result<UploadedObject> {
            self.0.put(name, body).await
        }

        async fn reserve_create(&self, name: &str) -> Result<CommitSlot> {
            self.0.reserve_create(name).await
        }

        async fn put_if_absent(&self, slot: &CommitSlot, body: ByteStream) -> Result<ObjectRef> {
            self.0.put_if_absent(slot, body).await
        }

        fn object_at(&self, slot: &CommitSlot) -> Result<ObjectRef> {
            self.0.object_at(slot)
        }

        async fn get(&self, object: &ObjectRef, range: Option<Range<u64>>) -> Result<ByteStream> {
            self.0.get(object, range).await
        }

        async fn list(&self, page: Option<&PageToken>) -> Result<ObjectPage> {
            self.0.list(page).await
        }

        async fn trash(&self, object: &ObjectRef) -> Result<()> {
            self.0.trash(object).await
        }

        async fn purge(&self, object: &ObjectRef) -> Result<()> {
            self.0.purge(object).await
        }
    }

    async fn store_holding(names: &[&str]) -> RequiredOnly {
        let store = RequiredOnly(InMemoryStore::new(1));
        for name in names {
            store
                .put(name, ByteStream::from(name.as_bytes()))
                .await
                .unwrap();
        }
        store
    }

    // Pages of one object, so the default has to follow the whole listing's
    // tokens and hand back the pages it filtered empty along the way.
    #[tokio::test]
    async fn the_default_listing_by_prefix_keeps_the_names_the_prefix_starts() {
        let store = store_holding(&[
            "0123456789abcdef0123456789abcdef.cfrt",
            "head-1.cfrt",
            "head-10.cfrt",
            "idx-1.cfrt",
        ])
        .await;

        let mut names = Vec::new();
        let mut token = None;
        loop {
            let page = store
                .list_by_prefix("head-1", token.as_ref())
                .await
                .unwrap();
            names.extend(page.objects.into_iter().map(|object| object.name));
            token = page.next;
            if token.is_none() {
                break;
            }
        }

        assert_eq!(names, ["head-1.cfrt", "head-10.cfrt"]);
    }

    #[tokio::test]
    async fn the_default_lookup_finds_the_exact_name_only() {
        let store = store_holding(&["head-1.cfrt", "head-10.cfrt", "idx-1.cfrt"]).await;

        let found = store.objects_named("head-1.cfrt").await.unwrap();
        let names: Vec<&str> = found.iter().map(|object| object.name.as_str()).collect();
        assert_eq!(names, ["head-1.cfrt"]);

        assert!(store.objects_named("head-2.cfrt").await.unwrap().is_empty());
    }
}
