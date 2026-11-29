use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use async_trait::async_trait;
use coffret_model::ObjectRef;
use coffret_usecase::{
    ByteStream, CommitSlot, Error, ObjectPage, ObjectStore, PageToken, Result as StoreResult,
    UploadedObject,
};
use tokio::io::AsyncWriteExt;
use tokio::sync::watch;

/// A store that can be made to stop answering, and to answer again.
///
/// What one case is about is a fill meeting a Storage that has gone — a bucket
/// that is unreachable, a grant that has run out — which is the one failure a
/// fill stops for rather than records: every further Entry would meet it
/// identically. The refusal is [`Error::Unauthenticated`] because it is the
/// clearest of them and, like the rest of that half of the vocabulary, is not
/// retryable — so a case drives it without a retry loop waiting anything out.
///
/// There is a second way Storage goes away, and [`stall`](Self::stall) is it: a
/// read that is neither answered nor refused, which is what a filtered network
/// or a handshake that never completes looks like from here. The two are kept
/// apart because what they prove is apart — a refusal proves what a caller does
/// with a verdict, and a silence proves that the caller has a bound of its own.
///
/// There is a third, and [`hold`](Self::hold) is it: a read taken and answered
/// only when the case says so. Unlike the stall it ends — which is the whole
/// point of it — and what a case does with the interval in between is act on the
/// server while a request is provably in flight inside it. That is how the lock
/// is stated: a request that began unlocked finishes (spec: DK-2), and nothing
/// but a request that is genuinely mid-flight can say so.
///
/// The hold can also wait for a fetch to get somewhere first:
/// [`hold_after_parcels`](Self::hold_after_parcels) lets a number of parcel
/// reads through and then holds the next ranged read, which is how a case
/// stops a fill between two parcels rather than at its first read.
///
/// Only reads are held. A fill's first Storage call for an Entry is a read, and
/// so is every control object a catch-up opens, so holding them is enough to
/// stop either where it would be stopped; leaving the rest alone keeps this a
/// case's switch rather than a second store.
pub struct HaltingStore {
    inner: std::sync::Arc<dyn ObjectStore>,
    halted: AtomicBool,
    stalled: AtomicBool,
    /// Whether the next read panics instead of answering, once.
    panics: AtomicBool,
    /// Whether a commit slot is refused, which is the step of a commit that
    /// comes after the committed Keyring was examined and repaired.
    commits_refused: AtomicBool,
    /// Whether a page of the listing is refused, which no other switch here
    /// touches: [`halt`](Self::halt) is about reads of objects.
    listing_refused: AtomicBool,
    /// Whether a read waits, and what wakes it when it stops waiting.
    ///
    /// A watch channel rather than a flag and a notification, because the two
    /// apart have a gap between them: a release that landed after the flag was
    /// read and before the wait was registered would leave a read waiting for a
    /// wake-up that had already happened. What a subscriber sees here is the
    /// value and the change together.
    held: watch::Sender<bool>,
    refused: AtomicUsize,
    stalled_reads: AtomicUsize,
    held_reads: AtomicUsize,
    /// How many parcel reads to let through before holding the next ranged
    /// read, where a case asked for that; `usize::MAX` where it did not.
    hold_after: AtomicUsize,
    /// How many parcel reads have gone through.
    parcel_reads: AtomicUsize,
    /// How many bytes of the next parcel read go through before the rest of
    /// it is held, where a case asked for that; `u64::MAX` where it did not.
    hold_within: AtomicU64,
    /// Whether the rest of a parcel read is waiting, and what wakes it — a
    /// watch for the reason [`held`](Self::held) is one.
    tail_held: watch::Sender<bool>,
    /// Whether the next whole-object read is held, where a case asked for that.
    hold_whole: AtomicBool,
    /// Whether the next read of a Keyring replica waits, on the same wake as
    /// the next whole-object read.
    hold_keyring: AtomicBool,
    /// Whether that read is waiting, and what wakes it — apart from
    /// [`held`](Self::held), so every other read goes on being answered.
    whole_held: watch::Sender<bool>,
    /// Whether a commit slot claimed from now on waits, and what wakes it —
    /// which is how a case holds a run inside its commit, past the point a
    /// stop is taken at.
    commits_held: watch::Sender<bool>,
    /// How many commit slots have been held.
    held_commits: AtomicUsize,
    /// Whether an upload from now on waits, and what wakes it — which is how
    /// a case holds a run inside its upload, before its commit.
    uploads_held: watch::Sender<bool>,
    /// How many uploads have been held.
    held_uploads: AtomicUsize,
}

/// A ranged read longer than this is a parcel; the front of an object is a
/// header and a meta section, a few kilobytes at most (spec: PK-16, PK-19).
const PARCEL_SIZED: u64 = 64 * 1024;

impl HaltingStore {
    /// Answering, until told otherwise.
    pub fn around(inner: std::sync::Arc<dyn ObjectStore>) -> Self {
        Self {
            inner,
            halted: AtomicBool::new(false),
            stalled: AtomicBool::new(false),
            panics: AtomicBool::new(false),
            commits_refused: AtomicBool::new(false),
            listing_refused: AtomicBool::new(false),
            held: watch::channel(false).0,
            refused: AtomicUsize::new(0),
            stalled_reads: AtomicUsize::new(0),
            held_reads: AtomicUsize::new(0),
            hold_after: AtomicUsize::new(usize::MAX),
            parcel_reads: AtomicUsize::new(0),
            hold_within: AtomicU64::new(u64::MAX),
            tail_held: watch::channel(false).0,
            hold_whole: AtomicBool::new(false),
            hold_keyring: AtomicBool::new(false),
            whole_held: watch::channel(false).0,
            commits_held: watch::channel(false).0,
            held_commits: AtomicUsize::new(0),
            uploads_held: watch::channel(false).0,
            held_uploads: AtomicUsize::new(0),
        }
    }

    /// Holds every upload from now on until [`release`](Self::release).
    pub fn hold_uploads(&self) {
        self.uploads_held.send_replace(true);
    }

    /// How many uploads are being, or have been, held.
    pub fn held_uploads(&self) -> usize {
        self.held_uploads.load(Ordering::SeqCst)
    }

    /// Holds every commit slot claimed from now on until
    /// [`release`](Self::release), and answers everything else as usual.
    pub fn hold_commits(&self) {
        self.commits_held.send_replace(true);
    }

    /// How many commit slots are being, or have been, held.
    pub fn held_commits(&self) -> usize {
        self.held_commits.load(Ordering::SeqCst)
    }

    /// Refuses every read from now on.
    pub fn halt(&self) {
        self.halted.store(true, Ordering::SeqCst);
    }

    /// Panics in the next read, once, wherever it is waiting.
    ///
    /// Not a way Storage fails: a way the code reading from it does, which no
    /// refusal can stand in for. A case uses it to state what becomes of a
    /// read whose task unwinds — what the log says, and what is given back.
    /// Once and not from now on, so whatever reads after it meets an ordinary
    /// Storage rather than a process full of panics.
    pub fn panic_next_read(&self) {
        self.panics.store(true, Ordering::SeqCst);
    }

    /// Refuses every commit slot from now on, and nothing else.
    ///
    /// What a case gets from it is a commit that fails *after* its examination
    /// of the committed Keyring — which reads and writes replicas, and claims no
    /// slot — so whatever that examination repaired stands on Storage and the
    /// run still fails. The refusal is [`Error::PermissionDenied`], which is not
    /// retryable, so no retry loop waits it out.
    pub fn refuse_commits(&self) {
        self.commits_refused.store(true, Ordering::SeqCst);
    }

    /// Claims commit slots again, after [`refuse_commits`](Self::refuse_commits).
    pub fn accept_commits(&self) {
        self.commits_refused.store(false, Ordering::SeqCst);
    }

    /// Refuses every page of the listing from now on, and nothing else.
    ///
    /// What a case gets from it is a look at which heads the Library has —
    /// which lists and reads no object — meeting a Storage that has gone. The
    /// refusal is [`Error::Unauthenticated`], as [`halt`](Self::halt)'s is.
    pub fn refuse_listing(&self) {
        self.listing_refused.store(true, Ordering::SeqCst);
    }

    /// Answers no read from now on, and refuses none either.
    ///
    /// The read is left pending for as long as whoever asked is willing to wait,
    /// which is the whole point: what a case over this watches is the caller's
    /// own deadline, since nothing here will ever end the wait.
    pub fn stall(&self) {
        self.stalled.store(true, Ordering::SeqCst);
    }

    /// Takes every read from now on and answers none of it until told to.
    ///
    /// The half-way house between answering and stalling: what a case gets from
    /// it is a request it knows is inside the server right now, which it can
    /// then do something to the server during.
    pub fn hold(&self) {
        self.held.send_replace(true);
    }

    /// Lets whatever is being held go, and takes no more.
    pub fn release(&self) {
        self.hold_after.store(usize::MAX, Ordering::SeqCst);
        self.hold_within.store(u64::MAX, Ordering::SeqCst);
        self.hold_whole.store(false, Ordering::SeqCst);
        self.hold_keyring.store(false, Ordering::SeqCst);
        self.held.send_replace(false);
        self.tail_held.send_replace(false);
        self.whole_held.send_replace(false);
        self.commits_held.send_replace(false);
        self.uploads_held.send_replace(false);
    }

    /// Holds the next whole-object read until [`release`](Self::release), and
    /// answers every other read as usual.
    ///
    /// A whole-object read is what reading a Keyring replica is, so what a case
    /// gets from it is a fetch stopped inside its read of the set while
    /// another run goes on reading and writing around it.
    pub fn hold_next_whole_read(&self) {
        self.whole_held.send_replace(true);
        self.hold_whole.store(true, Ordering::SeqCst);
    }

    /// Holds the next read of a Keyring replica — an object whose name begins
    /// with `key-` (spec: FM-12) — until [`release`](Self::release), and answers
    /// every other read as usual, the Journal records a catch-up replays
    /// before it reads the Keyring among them.
    pub fn hold_next_keyring_read(&self) {
        self.whole_held.send_replace(true);
        self.hold_keyring.store(true, Ordering::SeqCst);
    }

    /// Answers the next parcel read with its first `after` bytes, and holds
    /// the rest of it until [`release`](Self::release).
    pub fn hold_within_parcel(&self, after: u64) {
        self.tail_held.send_replace(true);
        self.hold_within.store(after, Ordering::SeqCst);
    }

    /// Lets `parcels` parcel reads through, then holds every read from the
    /// next ranged one on, until [`release`](Self::release).
    pub fn hold_after_parcels(&self, parcels: usize) {
        self.parcel_reads.store(0, Ordering::SeqCst);
        self.hold_after.store(parcels, Ordering::SeqCst);
    }

    /// Answers again, however it had stopped.
    pub fn resume(&self) {
        self.halted.store(false, Ordering::SeqCst);
        self.stalled.store(false, Ordering::SeqCst);
        self.release();
    }

    /// How many reads have been refused.
    ///
    /// What a case counts to know that a fill stopped rather than pressed on: a
    /// fill of a folder of two files that tried both would be refused twice.
    pub fn refused(&self) -> usize {
        self.refused.load(Ordering::SeqCst)
    }

    /// How many reads were left unanswered.
    ///
    /// Counted as the read arrives rather than as it ends, because it does not
    /// end: it is how a case says Storage was reached for at all before whoever
    /// asked gave up on it.
    pub fn stalled_reads(&self) -> usize {
        self.stalled_reads.load(Ordering::SeqCst)
    }

    /// How many reads are being, or have been, held.
    ///
    /// Counted as the read arrives rather than as it is let go, for the reason
    /// the stalled ones are: what a case waits on this for is the moment a
    /// request is provably inside the server.
    pub fn held_reads(&self) -> usize {
        self.held_reads.load(Ordering::SeqCst)
    }
}

#[async_trait]
impl ObjectStore for HaltingStore {
    async fn put(&self, name: &str, body: ByteStream) -> StoreResult<UploadedObject> {
        let mut waiting = self.uploads_held.subscribe();
        if *waiting.borrow_and_update() {
            self.held_uploads.fetch_add(1, Ordering::SeqCst);
            while *waiting.borrow_and_update() {
                if waiting.changed().await.is_err() {
                    break;
                }
            }
        }
        self.inner.put(name, body).await
    }

    async fn reserve_create(&self, name: &str) -> StoreResult<CommitSlot> {
        if self.commits_refused.load(Ordering::SeqCst) {
            return Err(Error::PermissionDenied {
                detail: "these credentials may not claim a commit slot".to_owned(),
                source: None,
            });
        }
        let mut waiting = self.commits_held.subscribe();
        if *waiting.borrow_and_update() {
            self.held_commits.fetch_add(1, Ordering::SeqCst);
            while *waiting.borrow_and_update() {
                if waiting.changed().await.is_err() {
                    break;
                }
            }
        }
        self.inner.reserve_create(name).await
    }

    async fn put_if_absent(&self, slot: &CommitSlot, body: ByteStream) -> StoreResult<ObjectRef> {
        self.inner.put_if_absent(slot, body).await
    }

    fn object_at(&self, slot: &CommitSlot) -> StoreResult<ObjectRef> {
        self.inner.object_at(slot)
    }

    async fn get(&self, object: &ObjectRef, range: Option<Range<u64>>) -> StoreResult<ByteStream> {
        if let Some(asked) = &range {
            if self.parcel_reads.load(Ordering::SeqCst) >= self.hold_after.load(Ordering::SeqCst) {
                self.held.send_replace(true);
            }
            if asked.end - asked.start > PARCEL_SIZED {
                self.parcel_reads.fetch_add(1, Ordering::SeqCst);
            }
        }
        let held_whole = range.is_none()
            && (self.hold_whole.swap(false, Ordering::SeqCst)
                || (object.as_str().starts_with("key-")
                    && self.hold_keyring.swap(false, Ordering::SeqCst)));
        if held_whole {
            self.held_reads.fetch_add(1, Ordering::SeqCst);
            let mut waiting = self.whole_held.subscribe();
            while *waiting.borrow_and_update() {
                if waiting.changed().await.is_err() {
                    break;
                }
            }
        }
        let mut waiting = self.held.subscribe();
        if *waiting.borrow_and_update() {
            self.held_reads.fetch_add(1, Ordering::SeqCst);
            // Until it is let go. A sender that has gone is a fixture being torn
            // down, and there is nothing left to wait for.
            while *waiting.borrow_and_update() {
                if waiting.changed().await.is_err() {
                    break;
                }
            }
        }
        if self.stalled.load(Ordering::SeqCst) {
            self.stalled_reads.fetch_add(1, Ordering::SeqCst);
            // Never ready, and never woken: the only way out of this read is
            // whoever asked for it dropping it.
            std::future::pending::<()>().await;
        }
        if self.panics.swap(false, Ordering::SeqCst) {
            panic!("a read panicked, as the case asked");
        }
        if self.halted.load(Ordering::SeqCst) {
            self.refused.fetch_add(1, Ordering::SeqCst);
            return Err(Error::Unauthenticated {
                detail: "the grant has run out".to_owned(),
                source: None,
            });
        }
        let parcel_sized = range
            .as_ref()
            .is_some_and(|asked| asked.end - asked.start > PARCEL_SIZED);
        let stream = self.inner.get(object, range).await?;
        if !parcel_sized {
            return Ok(stream);
        }
        let after = self.hold_within.swap(u64::MAX, Ordering::SeqCst);
        if after == u64::MAX {
            return Ok(stream);
        }
        self.held_reads.fetch_add(1, Ordering::SeqCst);
        // The answer is the whole parcel, declared as such, and it goes out
        // through a pipe that is fed up to `after` and then waits: the reader
        // sees an answer that has started and stopped arriving, which is what
        // a slow transfer looks like.
        let len = stream.len();
        let bytes = stream.into_bytes().await?;
        let (mut feed, answer) = tokio::io::duplex(64 * 1024);
        let mut tail = self.tail_held.subscribe();
        tokio::spawn(async move {
            let split = usize::try_from(after).map_or(bytes.len(), |after| after.min(bytes.len()));
            // A reader that went away has nobody left to feed.
            if feed.write_all(&bytes[..split]).await.is_err() {
                return;
            }
            while *tail.borrow_and_update() {
                if tail.changed().await.is_err() {
                    break;
                }
            }
            let _ = feed.write_all(&bytes[split..]).await;
        });
        Ok(ByteStream::new(len, answer))
    }

    async fn list(&self, page: Option<&PageToken>) -> StoreResult<ObjectPage> {
        if self.listing_refused.load(Ordering::SeqCst) {
            return Err(Error::Unauthenticated {
                detail: "the grant has run out".to_owned(),
                source: None,
            });
        }
        self.inner.list(page).await
    }

    async fn trash(&self, object: &ObjectRef) -> StoreResult<()> {
        self.inner.trash(object).await
    }

    async fn purge(&self, object: &ObjectRef) -> StoreResult<()> {
        self.inner.purge(object).await
    }
}
