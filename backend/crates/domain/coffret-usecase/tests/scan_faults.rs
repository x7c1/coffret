//! What a sync and a freeze leave behind when the disk under the mapped folders
//! refuses.
//!
//! The reading half of what `spool_faults` asks of the writing half, and here
//! for the same reason: what these cases arrange is a filesystem that fails at a
//! chosen step, which [`MappedRoots`](coffret_usecase::MappedRoots) can be told
//! to do and no real folder can. They are about this device rather than about a
//! Storage backend, so they run against the in-memory store alone.
//!
//! Every one of them asserts twice: the verdict the run returned, *and* the
//! state it left. Where the refusal lands decides which half matters. A scan
//! that stops before anything is announced must leave nothing at all — no
//! pending row, no spool file, nothing on Storage — because the ordering OC-2 is
//! written for has not begun yet. A read that fails partway through a Pack has
//! passed that line, so what it leaves is a row naming what may be on the disk,
//! and the case follows it to the run that settles it.
//!
//! The mapped folder and the spool are one in-memory filesystem, because a
//! device has one disk.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use async_trait::async_trait;

use coffret_logging::testing::CapturedLogs;
use coffret_model::{
    ControlObjectName, JournalRecord, KeyringCommitment, KeyringSelection, MasterKey,
    MasterKeyEpoch, ObjectRef, ReplicaPosition,
};
use coffret_usecase::commit::{CommitError, CommitPolicy, ShortKeyring};
use coffret_usecase::device_state::{BatchId, DeviceTime, Mapping, PendingRow, SpoolState};
use coffret_usecase::freeze::{freeze_folder, FreezeError, FreezeOutcome, FreezeRequest};
use coffret_usecase::sync::{sync_folders, Disposal, Settled, SyncError, SyncOutcome, SyncRequest};
use coffret_usecase::{
    ByteStream, CommitSlot, Error as StorageError, InMemoryFs, InMemoryIndex, InMemoryStore, Index,
    LibraryKeys, LocalOperation, ObjectPage, ObjectStore, PageToken, UploadedObject,
};
use tracing::Level;

/// Where the runs spool, inside the in-memory filesystem the device uses.
const SPOOL_DIR: &str = "/spool";

/// Where the mapped folder stands in that same filesystem.
///
/// Deliberately not under the spool directory, so that a run listing one never
/// meets the other.
const FOLDER: &str = "/folder";

/// A threshold no case reaches by committing.
const NEVER_CHECKPOINT: u64 = 1_000;

/// A size target small enough that the short files of a case make one Pack.
const PACK_TARGET: u64 = 4 * 1024;

/// One device whose whole disk can be told to refuse.
struct Device {
    store: InMemoryStore,
    index: InMemoryIndex,
    fs: InMemoryFs,
}

impl Device {
    /// An empty Library, an empty catalog, and a folder mapped onto the whole of
    /// it (spec: EP-9).
    async fn new() -> Self {
        let index = InMemoryIndex::new();
        index
            .set_mapping(Mapping::new(None, PathBuf::from(FOLDER)))
            .await
            .expect("recording a mapping must succeed");

        let fs = InMemoryFs::new();
        fs.create_dir(Path::new(FOLDER));
        Self {
            store: InMemoryStore::new(8),
            index,
            fs,
        }
    }

    /// Writes one file into the mapped folder.
    fn holding(self, relative: &str, content: &[u8]) -> Self {
        self.fs
            .write_file(&Path::new(FOLDER).join(relative), content);
        self
    }

    /// One sync run.
    async fn sync(&self, run: i64) -> Result<SyncOutcome, SyncError> {
        sync_folders(
            SyncRequest::new(
                &self.store,
                &self.index,
                &keys(),
                &self.fs,
                &self.fs,
                &self.fs,
                &self.fs,
                SPOOL_DIR,
                BatchId::new(format!("run-{run}")),
                at(run),
            )
            .with_policy(policy()),
        )
        .await
    }

    /// One freeze run over the whole folder.
    async fn freeze(&self, run: i64) -> Result<FreezeOutcome, FreezeError> {
        self.freeze_through(&self.store, run).await
    }

    /// One freeze run over the whole folder, against Storage as `store` answers
    /// for it.
    async fn freeze_through(
        &self,
        store: &dyn ObjectStore,
        run: i64,
    ) -> Result<FreezeOutcome, FreezeError> {
        freeze_folder(
            FreezeRequest::new(
                store,
                &self.index,
                &keys(),
                &self.fs,
                &self.fs,
                SPOOL_DIR,
                PACK_TARGET,
                BatchId::new(format!("freeze-{run}")),
                at(run),
            )
            .with_policy(policy()),
        )
        .await
    }

    /// The one pending row this device holds, and a panic where it holds any
    /// other number of them.
    async fn only_pending(&self) -> PendingRow {
        let mut rows = self.pending().await;
        assert_eq!(
            rows.len(),
            1,
            "one spool was announced, so one row is open (spec: OC-2)",
        );
        rows.remove(0)
    }

    /// Every Container this device is still accounting for.
    async fn pending(&self) -> Vec<PendingRow> {
        self.index
            .pending_rows()
            .await
            .expect("asking the Index for pending rows must succeed")
    }

    /// The spool files on the device's disk.
    fn spooled(&self) -> Vec<PathBuf> {
        self.fs.files_under(Path::new(SPOOL_DIR))
    }

    /// What Storage holds, which every case here expects to be nothing until
    /// something commits.
    async fn stored(&self) -> usize {
        self.store
            .list(None)
            .await
            .expect("listing the store must succeed")
            .objects
            .len()
    }
}

/// Everything one epoch's Containers are sealed with.
fn keys() -> LibraryKeys {
    LibraryKeys::derive(
        &MasterKey::from_bytes([0x5a; MasterKey::BYTE_LEN]),
        MasterKeyEpoch::FIRST,
    )
}

/// The clock a case's `run`th operation runs at.
fn at(run: i64) -> DeviceTime {
    DeviceTime::from_unix_seconds(1_700_000_000 + run)
}

/// A policy that keeps a case's Library small and its checkpoints out of the
/// way.
fn policy() -> CommitPolicy {
    CommitPolicy::default().with_checkpoint_threshold(NEVER_CHECKPOINT)
}

/// The operation a run failed at, or a panic naming what it failed at instead.
fn refused_at(error: SyncError) -> LocalOperation {
    match error {
        SyncError::Io { operation, .. } => operation,
        other => panic!("a disk that refused must fail the run with Io, got {other:?}"),
    }
}

/// Asserts that a refused run wrote nothing down anywhere.
///
/// The scan and the encode both happen before the pending row that opens OC-2's
/// window, so a run stopped in either of them has not begun the ordering at all:
/// no row names a file, no file is on the disk, and nothing has reached Storage.
/// A run that had got further would show itself here rather than in the verdict,
/// which is why every one of the three cases below ends with it.
async fn assert_nothing_written(device: &Device) {
    assert!(
        device.pending().await.is_empty(),
        "nothing was announced, so there is no row (spec: OC-2)",
    );
    assert!(
        device.spooled().is_empty(),
        "and no ciphertext was put on the disk",
    );
    assert_eq!(device.stored().await, 0, "nothing reached Storage");
}

/// A source file that will not open stops the sync before any spool exists.
///
/// The encode is where a sync reads a file it means to carry, and it happens
/// before the pending row that names the Container (spec: OC-2) — so a read
/// refused there leaves the device exactly as it was. The verdict says `Reading`
/// rather than something about the folder, because what was refused is the file
/// and not the walk that found it.
#[tokio::test]
async fn a_source_that_cannot_be_opened_fails_the_sync_before_any_spool_exists() {
    let device = Device::new().await.holding("a.jpg", b"the file's bytes");
    // The first read of the whole run: the scan finds the file new, so it hashes
    // nothing, and the encode's own read of it is what this refuses.
    device.fs.fail_on(LocalOperation::Reading, 1);

    let refused = device
        .sync(1)
        .await
        .expect_err("the disk refused the source file");
    assert!(
        matches!(refused_at(refused), LocalOperation::Reading),
        "the run failed opening the file it was about to encode, and says so",
    );

    assert_nothing_written(&device).await;
}

/// A mapped folder that will not list stops the sync and names the listing.
///
/// A folder that is *not there* is a verdict the walk has — the root is
/// unavailable, or a subfolder went away mid-walk — and a folder that is there
/// and refuses is not. Telling them apart is the capability's, so the run fails
/// with the operation the operating system refused rather than reading an empty
/// folder into an inference about deletions (spec: EP-12).
#[tokio::test]
async fn a_folder_that_cannot_be_listed_fails_the_sync_and_names_the_listing() {
    let device = Device::new().await.holding("a.jpg", b"the file's bytes");
    // The walk's listing of the mapped root, which is the run's first: the root
    // probe is a stat and not a listing, so nothing lists before it.
    device.fs.fail_on(LocalOperation::Listing, 1);

    let refused = device
        .sync(1)
        .await
        .expect_err("the disk refused the listing");
    assert!(
        matches!(refused_at(refused), LocalOperation::Listing),
        "the run failed listing a mapped folder, and says so",
    );

    assert_nothing_written(&device).await;
}

/// A mapped root that will not stat stops the sync and names the stat.
///
/// The root is stated before it is listed, so a root the process may not look at
/// fails at the call that was actually refused. It is the same shape as the
/// missing root and must not read as one: absence is the `None` the capability
/// answers with, and everything else is a refusal (spec: EP-12).
#[tokio::test]
async fn a_root_that_cannot_be_stated_fails_the_sync_and_names_the_stat() {
    let device = Device::new().await.holding("a.jpg", b"the file's bytes");
    device.fs.fail_on(LocalOperation::Stating, 1);

    let refused = device
        .sync(1)
        .await
        .expect_err("the disk refused the stat of the mapped root");
    assert!(
        matches!(refused_at(refused), LocalOperation::Stating),
        "the run failed stating a mapped root, and says so",
    );

    assert_nothing_written(&device).await;
}

/// A member that cannot be read while a Pack is being written leaves a
/// `Spooling` row and uploads nothing.
///
/// Past the line the three cases above stop short of. A Pack's members are read
/// twice — once by the scan, to hash them into the entry table, and once by the
/// spool step, which streams them through the encoder (spec: FM-2, FM-5, PK-5) —
/// and the pending row is written before the first byte of the Pack. So a read
/// refused in the *second* pass leaves ciphertext on the disk that a row names,
/// which is exactly the positive local provenance OC-2's ordering exists for.
///
/// A spool is never resumed — the Container Key that opens it lived only in the
/// run that drew it (spec: KD-2, FM-14) — so the next runs dispose of the row and
/// carry both files in afresh.
#[tokio::test]
async fn a_member_that_cannot_be_read_while_packing_leaves_a_spooling_row_and_uploads_nothing() {
    let device = Device::new()
        .await
        .holding("a.jpg", b"the first file's bytes")
        .holding("b.jpg", b"the second file's bytes");
    // The eleventh read of the run, counted the way the fake counts them: an
    // open and two reads per file for the scan's hashing (six), then the same
    // three for the Pack's first member (nine), then the second member's open
    // (ten). Eleven is that member's first content read — the Pack already holds
    // one whole file by then, so the refusal really does land mid-stream.
    device.fs.fail_on(LocalOperation::Reading, 11);

    let refused = device
        .freeze(1)
        .await
        .expect_err("the disk refused a member of the Pack");
    let FreezeError::Io { operation, .. } = refused else {
        panic!("a disk that refused must fail the run with Io, got {refused:?}");
    };
    assert!(
        matches!(operation, LocalOperation::Reading),
        "the run failed reading a file into the Pack, and says so",
    );

    let row = device.only_pending().await;
    assert_eq!(
        row.state,
        SpoolState::Spooling,
        "the run never got to say the Pack was whole (spec: OC-2)",
    );
    assert_eq!(
        device.spooled(),
        vec![row.spool_path.clone()],
        "what the run did write is on the disk, and the row names it",
    );
    assert_eq!(device.stored().await, 0, "nothing reached Storage");

    // And the runs after it, over the state the refused one left. The script is
    // spent — its count is long past — so these are ordinary runs.
    let after = device
        .sync(2)
        .await
        .expect("a sync after a freeze that died mid-Pack must succeed");
    assert!(
        matches!(
            &after.settled[..],
            [Settled::Disposed {
                container_id: settled,
                // It never left the device, so there was nothing on Storage to
                // remove.
                disposal: Disposal::NeverUploaded,
            }] if *settled == row.container_id
        ),
        "what a freeze left is settled by the sync flow, and disposed of: {:?}",
        after.settled,
    );
    assert_eq!(
        after.added.len(),
        2,
        "both files are carried in afresh, one Container each",
    );

    let packed = device
        .freeze(3)
        .await
        .expect("a freeze over the settled folder must succeed");
    assert_eq!(packed.packs.len(), 1, "both files fit one Pack");
    assert_eq!(
        packed.frozen_entries(),
        2,
        "and every file is packed exactly once",
    );
    assert!(
        device.pending().await.is_empty(),
        "a committed batch leaves no rows behind (spec: OC-2)",
    );
    assert!(device.spooled().is_empty());
}

/// A freeze stopped before its commit still says the committed Keyring was
/// short (spec: KL-5, KL-15).
///
/// The finding is the read's, and the read happens first thing — before the
/// scan, before anything is packed, and long before a batch reaches the commit.
/// A run that gets as far as committing has the fuller account of the same set,
/// because the examination walks every position and says what it put back
/// (spec: KL-11, KL-15); this run reaches none of that, because the folder
/// refuses to list and the freeze leaves by the scan. What a person reads
/// afterwards is a run that failed for one reason and a Library that is a
/// replica short for another, and the second of the two is said here or nowhere.
///
/// The replica taken is position zero, because the walk stops at the first one
/// that answers: a set missing a position above the one that answered is a set
/// this read never looks at.
#[tokio::test]
async fn a_freeze_stopped_before_the_commit_still_reports_a_short_keyring() {
    let device = Device::new().await.holding("a.jpg", b"the file's bytes");
    let committed = added_segment(
        &device
            .freeze(1)
            .await
            .expect("a freeze over a folder of new files must succeed")
            .commit
            .expect("the file is worth a commit")
            .record,
    );
    lose_replica(&device.store, &committed, 0).await;

    // The second listing this disk is asked for, and the first of the second
    // run: the freeze above listed the mapped root once, and a root is stated
    // rather than listed before its walk begins. The committed Keyring is read
    // before either, which is the whole point of the case.
    device.fs.fail_on(LocalOperation::Listing, 2);

    let logs = CapturedLogs::capture();
    let refused = device
        .freeze(2)
        .await
        .expect_err("the disk refused the listing");
    assert!(
        matches!(
            refused,
            FreezeError::Io {
                operation: LocalOperation::Listing,
                ..
            }
        ),
        "the run failed listing a mapped folder, and says so: {refused:?}",
    );

    let event = logs.only(Level::WARN);
    assert!(
        event
            .message()
            .contains("the committed Keyring is degraded"),
        "a run that reached no commit says what its read found: {event}",
    );
    assert_eq!(
        event.number("generation"),
        i64::try_from(committed.generation().get()).expect("a fixture commits one generation"),
        "and says which generation's set it was: {event}",
    );
    assert_eq!(
        event.number("lost"),
        1,
        "one position was found lost: {event}",
    );
    assert_eq!(
        event.number("replicas"),
        i64::from(committed.replica_count()),
        "out of the count the commitment declares: {event}",
    );
}

/// A freeze that reaches its commit over the same short set says so once, and
/// from the examination (spec: KL-11, KL-15).
///
/// The other half of the case above. The read finds the set short exactly as it
/// did there, but this run goes on to commit, and the commit walks every
/// position of the same generation, puts back what is missing, and says what it
/// put back. That is the fuller account of the one finding, so the read's own
/// line is not written as well: one set, one run, one word — and a person
/// reading the log afterwards sees a set that was repaired rather than a set
/// said both to await a repair and to have had one.
#[tokio::test]
async fn a_freeze_that_reaches_its_commit_reports_a_short_keyring_once_from_the_examination() {
    let device = Device::new().await.holding("a.jpg", b"the file's bytes");
    let committed = added_segment(
        &device
            .freeze(1)
            .await
            .expect("a freeze over a folder of new files must succeed")
            .commit
            .expect("the file is worth a commit")
            .record,
    );
    lose_replica(&device.store, &committed, 0).await;
    // Something new, so that the second run has a batch to commit.
    let device = device.holding("b.jpg", b"the second file's bytes");

    let logs = CapturedLogs::capture();
    let packed = device
        .freeze(2)
        .await
        .expect("a freeze over a degraded set repairs it and commits");
    assert!(packed.commit.is_some(), "the second file was committed");
    assert_eq!(
        packed.short, None,
        "the commit's repair is the account the caller gets, and the read's finding is not \
         handed over beside it",
    );

    let event = logs.only(Level::WARN);
    assert!(
        event.message().contains("were rewritten"),
        "the one line is the examination's account of what it put back: {event}",
    );
    assert_eq!(
        event.number("generation"),
        i64::try_from(committed.generation().get()).expect("a fixture commits one generation"),
        "about the generation the read found short: {event}",
    );
    assert_eq!(event.number("rewritten"), 1, "{event}");
}

/// A read that only failed to fetch a replica does not call the set degraded
/// (spec: KL-15).
///
/// The counterpart of the case above that loses position zero: here the object
/// is still there and Storage merely would not hand it over. Nothing about its
/// content is known — the next run may read it without trouble — so the line
/// the run leaves says that Storage did not hand it over and that whether it
/// is lost is not established, rather than reporting a loss a transient
/// fault made up.
#[tokio::test]
async fn a_freeze_whose_read_only_failed_to_fetch_a_replica_does_not_call_the_set_degraded() {
    let device = Device::new().await.holding("a.jpg", b"the file's bytes");
    let committed = committed_keyring(&device).await;
    let hidden = handle_of(&device.store, &replica_at(&committed, 0)).await;
    let refusing = Refusing::around(&device.store).hiding(hidden);

    device.fs.fail_on(LocalOperation::Listing, 2);

    let logs = CapturedLogs::capture();
    device
        .freeze_through(&refusing, 2)
        .await
        .expect_err("the disk refused the listing");

    let event = logs.only(Level::WARN);
    assert!(
        !event.message().contains("degraded"),
        "a fetch that failed establishes no loss: {event}",
    );
    assert!(
        event.message().contains("not established"),
        "and the line says that whether a replica is lost is not known: {event}",
    );
    assert_eq!(event.number("unfetched"), 1, "{event}");
}

/// An examination that fails before it says anything leaves the read's finding
/// to be said, and it is said once (spec: KL-5, KL-15).
///
/// The read at the start of the run steps over a lost position zero and takes
/// the mapping from position one. By the time the commit examines the same
/// generation, Storage will hand none of the rest over, so the examination finds
/// no valid replica and refuses with the Keyring loss a read of it would give —
/// before it writes a line of its own. The read's finding is the only word this
/// run has about a set it found short, so the run's end says it: once, and not
/// again beside the refusal.
#[tokio::test]
async fn an_examination_that_finds_no_replica_leaves_the_read_to_say_the_set_is_degraded() {
    let device = Device::new().await.holding("a.jpg", b"the file's bytes");
    let committed = committed_keyring(&device).await;
    assert!(
        committed.replica_count() >= 2,
        "the case needs a position for the read to fall back onto (spec: KL-8)",
    );
    lose_replica(&device.store, &committed, 0).await;
    // Something new, so that the run has a batch to take to the commit.
    let device = device.holding("b.jpg", b"the second file's bytes");

    // Position one is handed over once, to the read, and never again; every
    // position above it never at all.
    let mut refusing = Refusing::around(&device.store)
        .handing_once(handle_of(&device.store, &replica_at(&committed, 1)).await);
    for position in 2..committed.replica_count() {
        refusing =
            refusing.hiding(handle_of(&device.store, &replica_at(&committed, position)).await);
    }

    let logs = CapturedLogs::capture();
    let refused = device
        .freeze_through(&refusing, 2)
        .await
        .expect_err("no replica of the committed generation answers the examination");
    assert!(
        matches!(
            &refused,
            FreezeError::Commit(failure)
                if matches!(*failure.error, CommitError::KeyringUnreadable { .. })
        ),
        "the examination refused with the Keyring loss a read would give: {refused:?}",
    );

    let event = logs.only(Level::WARN);
    assert!(
        event
            .message()
            .contains("the committed Keyring is degraded"),
        "the one line is the read's finding: {event}",
    );
    assert_eq!(event.number("lost"), 1, "{event}");
}

/// A freeze with nothing to commit tells its caller the committed Keyring is
/// short, as well as the log (spec: KL-5, KL-15).
///
/// The second run over an already-packed folder commits nothing, so nothing in
/// it examines or repairs the set its read found short. The person who ran it
/// is told on the outcome, and the run is otherwise the ordinary empty one.
#[tokio::test]
async fn a_freeze_that_commits_nothing_reports_a_short_keyring_on_its_outcome() {
    let device = Device::new().await.holding("a.jpg", b"the file's bytes");
    let committed = committed_keyring(&device).await;
    lose_replica(&device.store, &committed, 0).await;

    let logs = CapturedLogs::capture();
    let outcome = device
        .freeze(2)
        .await
        .expect("a second freeze over a packed folder must succeed");

    assert!(outcome.commit.is_none(), "there was nothing to commit");
    assert_eq!(
        outcome.short,
        Some(ShortKeyring::new(
            committed.generation(),
            committed.replica_count(),
            1,
            0,
        )),
    );
    let event = logs.only(Level::WARN);
    assert!(
        event
            .message()
            .contains("the committed Keyring is degraded"),
        "{event}",
    );
}

/// The Keyring commitment the first freeze of a case committed.
async fn committed_keyring(device: &Device) -> KeyringCommitment {
    added_segment(
        &device
            .freeze(1)
            .await
            .expect("a freeze over a folder of new files must succeed")
            .commit
            .expect("the file is worth a commit")
            .record,
    )
}

/// The one Keyring segment a commit's record adds (spec: FM-15).
fn added_segment(record: &JournalRecord) -> KeyringCommitment {
    let KeyringSelection::Segments(change) = record.keyring() else {
        panic!("a record this build commits is of the segment form");
    };
    let [segment] = change.added() else {
        panic!("the commit adds one segment");
    };
    segment.clone()
}

/// The name one position of a committed set is stored under (spec: FM-12).
fn replica_at(commitment: &KeyringCommitment, index: u16) -> String {
    let replica = ReplicaPosition::new(index, commitment.replica_count())
        .expect("a declared replica index is a valid position");
    ControlObjectName::keyring_replica(commitment.generation(), commitment.set_digest(), replica)
        .expect("a committed digest is a valid one")
        .to_string()
}

/// A store that will not hand some objects over, wrapped around the real one.
///
/// What a provider refusing a read looks like: the object stays in the listing
/// and nothing about its content is known. Each object is refused once its
/// allowance is spent, which is zero for one hidden from the start.
struct Refusing<'a> {
    inner: &'a InMemoryStore,
    allowances: Mutex<Vec<(ObjectRef, usize)>>,
}

impl<'a> Refusing<'a> {
    fn around(inner: &'a InMemoryStore) -> Self {
        Self {
            inner,
            allowances: Mutex::new(Vec::new()),
        }
    }

    /// Never hands `object` over.
    fn hiding(self, object: ObjectRef) -> Self {
        self.allowing(object, 0)
    }

    /// Hands `object` over once, and never again.
    fn handing_once(self, object: ObjectRef) -> Self {
        self.allowing(object, 1)
    }

    fn allowing(self, object: ObjectRef, times: usize) -> Self {
        self.allowances
            .lock()
            .expect("the allowances are never poisoned")
            .push((object, times));
        self
    }

    /// Whether `object` may be handed over now, spending one of its allowance.
    fn hands_over(&self, object: &ObjectRef) -> bool {
        let mut allowances = self
            .allowances
            .lock()
            .expect("the allowances are never poisoned");
        match allowances.iter_mut().find(|(held, _)| held == object) {
            None => true,
            Some((_, 0)) => false,
            Some((_, left)) => {
                *left -= 1;
                true
            }
        }
    }
}

#[async_trait]
impl ObjectStore for Refusing<'_> {
    async fn put(&self, name: &str, body: ByteStream) -> coffret_usecase::Result<UploadedObject> {
        self.inner.put(name, body).await
    }

    async fn reserve_create(&self, name: &str) -> coffret_usecase::Result<CommitSlot> {
        self.inner.reserve_create(name).await
    }

    async fn put_if_absent(
        &self,
        slot: &CommitSlot,
        body: ByteStream,
    ) -> coffret_usecase::Result<ObjectRef> {
        self.inner.put_if_absent(slot, body).await
    }

    fn object_at(&self, slot: &CommitSlot) -> coffret_usecase::Result<ObjectRef> {
        self.inner.object_at(slot)
    }

    async fn get(
        &self,
        object: &ObjectRef,
        range: Option<Range<u64>>,
    ) -> coffret_usecase::Result<ByteStream> {
        if !self.hands_over(object) {
            // Permanent, so the retry policy reports it rather than waiting it
            // out.
            return Err(StorageError::PermissionDenied {
                detail: "these credentials may not read this object".to_owned(),
                source: None,
            });
        }
        self.inner.get(object, range).await
    }

    async fn list(&self, page: Option<&PageToken>) -> coffret_usecase::Result<ObjectPage> {
        self.inner.list(page).await
    }

    async fn trash(&self, object: &ObjectRef) -> coffret_usecase::Result<()> {
        self.inner.trash(object).await
    }

    async fn purge(&self, object: &ObjectRef) -> coffret_usecase::Result<()> {
        self.inner.purge(object).await
    }
}

/// Takes one replica of a committed set out of Storage (spec: KL-5).
///
/// Through the recoverable removal, which is what object loss looks like from
/// the Library's side: the name leaves the listing, and a walk that goes
/// looking for it finds nothing there (spec: KL-1).
async fn lose_replica(store: &InMemoryStore, commitment: &KeyringCommitment, index: u16) {
    let replica = ReplicaPosition::new(index, commitment.replica_count())
        .expect("a declared replica index is a valid position");
    let name = ControlObjectName::keyring_replica(
        commitment.generation(),
        commitment.set_digest(),
        replica,
    )
    .expect("a committed digest is a valid one")
    .to_string();
    let handle = handle_of(store, &name).await;
    store
        .trash(&handle)
        .await
        .unwrap_or_else(|error| panic!("removing {name} must succeed: {}", every_link(&error)));
}

/// `error` and every link beneath it, joined the way a caller printing
/// `{error:#}` reads them.
///
/// A wrapper names only its own layer in `Display` and leaves what the layer
/// below answered to `source`, so a bare `{error}` in a panic drops everything
/// under the top line, which is usually the part that says what actually went
/// wrong.
///
/// A copy of the crate's own `error_chains::every_link` rather than a share of
/// it, and deliberately: this file is a test target of its own, compiled
/// against `coffret_usecase` as any other dependent would be, so a module the
/// crate keeps to itself is not something it can name. The alternative would be
/// to make the helper part of what the crate publishes, which is a wider
/// promise than a panic line in one file is worth.
fn every_link(error: &dyn std::error::Error) -> String {
    let mut rendered = error.to_string();
    let mut cause = error.source();
    while let Some(link) = cause {
        rendered.push_str(": ");
        rendered.push_str(&link.to_string());
        cause = link.source();
    }
    rendered
}

/// The handle Storage names one object by, which a case that wants that object
/// gone has to ask the listing for: a store that mints identifiers of its own
/// names nothing by the name it was stored under (spec: FM-3, FM-12).
async fn handle_of(store: &InMemoryStore, name: &str) -> ObjectRef {
    let mut token = None;
    loop {
        let page = store
            .list(token.as_ref())
            .await
            .expect("listing the store must succeed");
        if let Some(found) = page.objects.into_iter().find(|object| object.name == name) {
            return found.object_ref;
        }
        token = page.next;
        assert!(token.is_some(), "{name:?} must be in Storage");
    }
}
