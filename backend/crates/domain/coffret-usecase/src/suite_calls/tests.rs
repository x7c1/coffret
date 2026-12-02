//! What the suites' own calls do when Storage throttles them.
//!
//! Every case runs under a paused clock, so the waits — up to minutes of them —
//! cost the suite nothing.

use std::ops::Range;
use std::sync::Mutex;

use async_trait::async_trait;

use super::{patiently, ATTEMPTS};
use crate::conformance::ListingWalk;
use crate::{
    ByteStream, CommitSlot, Error, InMemoryStore, ObjectPage, ObjectRef, ObjectStore, PageToken,
    Result, UploadedObject,
};

/// A store that refuses its first few listings as throttling, then answers.
struct Throttling {
    inner: InMemoryStore,
    /// How many more listings are refused before one is answered.
    refusals: Mutex<usize>,
    /// How many listings were asked for, refused ones included.
    lists: Mutex<usize>,
}

impl Throttling {
    fn refusing(refusals: usize) -> Self {
        Self {
            inner: InMemoryStore::new(8),
            refusals: Mutex::new(refusals),
            lists: Mutex::new(0),
        }
    }

    fn lists(&self) -> usize {
        *self.lists.lock().unwrap()
    }
}

/// Throttling that does not say how long to wait.
fn throttled() -> Error {
    Error::RateLimited {
        retry_after: None,
        detail: "Quota exceeded for quota metric 'Queries'".to_owned(),
        source: None,
    }
}

#[async_trait]
impl ObjectStore for Throttling {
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
        *self.lists.lock().unwrap() += 1;
        {
            let mut refusals = self.refusals.lock().unwrap();
            if *refusals > 0 {
                *refusals -= 1;
                return Err(throttled());
            }
        }
        self.inner.list(page).await
    }

    async fn trash(&self, object: &ObjectRef) -> Result<()> {
        self.inner.trash(object).await
    }

    async fn purge(&self, object: &ObjectRef) -> Result<()> {
        self.inner.purge(object).await
    }
}

#[tokio::test(start_paused = true)]
async fn a_listing_refused_twice_as_throttled_is_answered_by_the_third_try() {
    let store = Throttling::refusing(2);
    store
        .inner
        .put("head-0.cfrt", ByteStream::from(b"a head".to_vec()))
        .await
        .unwrap();

    let walk = ListingWalk::read(&store).await;

    assert_eq!(walk.distinct_names(), ["head-0.cfrt"]);
    assert_eq!(store.lists(), 3, "two refusals, then the answer");
}

#[tokio::test(start_paused = true)]
async fn a_call_throttled_every_time_fails_once_the_attempts_run_out() {
    let mut calls = 0u32;

    let error = patiently("list", || {
        calls += 1;
        async { Err::<(), _>(throttled()) }
    })
    .await
    .expect_err("a call Storage never answers fails");

    assert!(matches!(error, Error::RateLimited { .. }), "{error:?}");
    assert_eq!(calls, ATTEMPTS);
}

#[tokio::test(start_paused = true)]
#[should_panic(expected = "listing a store must succeed")]
async fn a_listing_throttled_every_time_fails_the_case() {
    let store = Throttling::refusing(usize::MAX);

    ListingWalk::read(&store).await;
}

#[tokio::test(start_paused = true)]
async fn a_failure_other_than_throttling_is_not_tried_again() {
    let mut calls = 0u32;

    let error = patiently("get", || {
        calls += 1;
        async {
            Err::<(), _>(Error::Transport {
                detail: "the connection dropped".to_owned(),
                source: None,
            })
        }
    })
    .await
    .expect_err("the failure comes back");

    assert!(matches!(error, Error::Transport { .. }), "{error:?}");
    assert_eq!(calls, 1, "only throttling is waited out");
}
