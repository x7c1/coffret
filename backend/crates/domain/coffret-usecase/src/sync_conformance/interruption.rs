use std::path::PathBuf;

use coffret_format::generate_container_id;
use coffret_model::ContainerId;

use crate::byte_stream::ByteStream;
use crate::commit_conformance::faulty_store::FaultyStore;
use crate::conformance_library::Library;
use crate::device_state::{BatchId, PendingRow, SpoolState};
use crate::entry_paths::entry_path;
use crate::error::Error;
use crate::index::Index;
use crate::index_error::IndexError;
use crate::listing_witness::ListingWitness;
use crate::object_store::ObjectStore;
use crate::progress::{Phase, Step};
use crate::recorded_progress::Recording;
use crate::spool::Spool;
use crate::sync::{sync_folders, Disposal, Settled, SyncError};
use crate::sync_conformance::fixtures::{at, keys, map, pending, request, spooled, write};
use crate::sync_conformance::sync_under_test::SyncUnderTest;
use crate::sync_conformance::watching_index::WatchingIndex;

/// A run killed before it uploaded converges on one committed Entry.
///
/// What the earlier run left is a spool file and the row naming it, and neither
/// is resumable: the Container Key that opens that ciphertext lived only in the
/// run that drew it, and the one place it would ever have been written down is
/// the Keyring the commit never reached (spec: KD-2, FM-14, KL-7). So the run
/// disposes of both and spools the source file again, and what the Library ends
/// up with is one Entry — not two, and not none.
pub async fn a_spool_left_by_an_interrupted_run_converges_to_one_entry(fixture: &SyncUnderTest) {
    let store = fixture.store();
    let index = fixture.index();
    let keys = keys();
    map(fixture, None).await;

    write(fixture.fs(), fixture.folder(), "a.jpg", b"the file's bytes");
    let abandoned = interrupted(fixture, index, None).await;

    let outcome = sync_folders(request(store, index, &keys, fixture.fs(), 2))
        .await
        .expect("a sync after an interrupted one must succeed");

    assert_eq!(
        outcome.added.len(),
        1,
        "the source file was spooled again, under a Container of its own",
    );
    assert_ne!(outcome.added[0], abandoned);
    let commit = outcome.commit.expect("the file is worth a commit");
    assert_eq!(commit.record.additions().len(), 1, "one Entry, not two");

    assert!(
        matches!(
            &outcome.settled[..],
            [Settled::Disposed {
                container_id: settled,
                // It never left the device, so there was nothing on Storage to
                // remove.
                disposal: Disposal::NeverUploaded,
            }] if *settled == abandoned
        ),
        "the abandoned spool was disposed of (spec: OC-2): {:?}",
        outcome.settled,
    );

    assert_eq!(
        spooled(fixture.fs()),
        0,
        "neither the abandoned spool nor the committed one is still on disk",
    );
    assert!(pending(index).await.is_empty());
    assert!(index
        .entry_at(&entry_path("a.jpg"))
        .await
        .expect("asking the Index for a path must succeed")
        .is_some(),);
}

/// A run killed after it uploaded converges too, and its object is disposed of.
///
/// The Container is on Storage and no Journal record names it, which is not by
/// itself proof of an orphan — Storage may be withholding a record (spec:
/// OC-1). The durable marker records that no commit was attempted, and
/// the new run exclusively owns pending rows: together these prove abandonment
/// before an attempt (spec: OC-2, OC-3).
pub async fn an_uploaded_but_uncommitted_container_converges_to_one_entry(fixture: &SyncUnderTest) {
    let store = fixture.store();
    let index = fixture.index();
    let keys = keys();
    map(fixture, None).await;

    write(fixture.fs(), fixture.folder(), "a.jpg", b"the file's bytes");
    let abandoned = interrupted(fixture, index, Some(store)).await;
    assert!(
        Library::read(store).await.holds_container(abandoned),
        "the interrupted run got as far as uploading",
    );

    let outcome = sync_folders(request(store, index, &keys, fixture.fs(), 2))
        .await
        .expect("a sync after an interrupted upload must succeed");

    assert_eq!(outcome.added.len(), 1);
    let commit = outcome.commit.expect("the file is worth a commit");
    assert_eq!(commit.record.additions().len(), 1, "one Entry, not two");
    assert!(
        !commit
            .record
            .additions()
            .iter()
            .any(|addition| addition.container().id == abandoned),
        "the abandoned Container is not what the batch committed",
    );

    assert!(
        matches!(
            &outcome.settled[..],
            [Settled::Disposed {
                container_id: settled,
                disposal: Disposal::Trashed,
            }] if *settled == abandoned
        ),
        "a Container abandoned before a commit attempt is trashed: {:?}",
        outcome.settled,
    );
    assert!(
        !Library::read(store).await.holds_container(abandoned),
        "it leaves the listing, recoverably",
    );

    assert_eq!(spooled(fixture.fs()), 0);
    assert!(pending(index).await.is_empty());
}

/// A run with nothing to upload reads the head itself and settles the row.
///
/// A run with nothing to upload still reads the Library's head to complete
/// visible commits (spec: CK-9, OC-7), rather than leaving pending work to some
/// later run that happens to have a file to carry.
/// And it settles against that head before the scan, because a row left open is
/// exactly what makes a scan read a path this device has already committed as
/// one it never materialized (spec: EP-10).
///
/// This row records no commit attempt. Exclusive ownership proves that the
/// producer stopped, so its object can be trashed and its local provenance
/// cleared after success (spec: OC-2, OC-3).
///
/// And the run says it is settling, which is the half of the phase the progress
/// case cannot pin: a run with a row to settle announces the phase before it
/// settles it, and the run after it, with nothing left, does not.
pub async fn an_uploaded_container_is_settled_by_the_next_run(fixture: &SyncUnderTest) {
    let store = fixture.store();
    let index = fixture.index();
    let keys = keys();
    map(fixture, None).await;

    // Nothing in the folder, so this run has nothing to spool and no reason to
    // consume a commit slot.
    let abandoned = interrupted(fixture, index, Some(store)).await;

    let watching = Recording::default();
    let outcome = sync_folders(request(store, index, &keys, fixture.fs(), 2).watched_by(&watching))
        .await
        .expect("a sync with nothing to upload must succeed");
    assert_eq!(
        &watching.steps()[..3],
        [
            Step::begun(Phase::CatchingUp),
            Step::begun(Phase::Settling),
            Step::begun(Phase::Scanning),
        ],
        "a run with a row to settle says it is settling it",
    );

    assert!(
        outcome.commit.is_none(),
        "the folder held nothing to upload"
    );
    assert!(
        matches!(
            &outcome.settled[..],
            [Settled::Disposed {
                container_id: settled,
                disposal: Disposal::Trashed,
            }] if *settled == abandoned
        ),
        "the run read the head itself rather than waiting for one that commits: {:?}",
        outcome.settled,
    );
    assert!(
        !Library::read(store).await.holds_container(abandoned),
        "the exclusive owner proved no commit attempt, so trash is safe",
    );
    assert!(
        pending(index).await.is_empty(),
        "the provenance goes with what it was provenance for (spec: OC-2)",
    );
    assert_eq!(spooled(fixture.fs()), 0);

    // And again over what the first run left, which is nothing to do rather
    // than something to fail at (spec: OC-6) — and nothing to say it is doing.
    let watching_again = Recording::default();
    let again =
        sync_folders(request(store, index, &keys, fixture.fs(), 3).watched_by(&watching_again))
            .await
            .expect("running the settlement again must succeed");
    assert!(again.settled.is_empty());
    assert!(
        !watching_again
            .steps()
            .iter()
            .any(|step| step.phase == Phase::Settling),
        "a run with nothing to settle does not say it is settling: {:?}",
        watching_again.steps(),
    );
}

/// An abandoned Container Storage will not trash is reported as still there.
///
/// The same abandoned batch as
/// [`an_uploaded_container_is_settled_by_the_next_run`], on a provider that will
/// not trash anything. The row survives the refusal so later
/// settlement can retry using the same proof (spec: OC-2, OC-3). The outcome
/// carries Storage's refusal rather than claiming the object was removed.
pub async fn an_abandoned_container_storage_will_not_trash_is_left_in_storage(
    fixture: &SyncUnderTest,
) {
    let store = fixture.store();
    let index = fixture.index();
    let keys = keys();
    map(fixture, None).await;

    let abandoned = interrupted(fixture, index, Some(store)).await;

    let refusing = FaultyStore::refusing_to_trash(store);
    let outcome = sync_folders(request(&refusing, index, &keys, fixture.fs(), 2))
        .await
        .expect("a trash the provider refuses does not fail the settle");

    let [Settled::Disposed {
        container_id,
        disposal: Disposal::LeftInStorage { cause },
    }] = &outcome.settled[..]
    else {
        panic!(
            "one abandoned Container was refused the trash, so it is reported as left in \
             Storage, got {:?}",
            outcome.settled,
        );
    };
    assert_eq!(*container_id, abandoned);
    assert!(
        matches!(cause, Error::PermissionDenied { .. }),
        "the outcome carries the refusal Storage answered with, got {cause:?}",
    );

    assert!(
        Library::read(store).await.holds_container(abandoned),
        "the object the provider would not trash is exactly where it was",
    );
    assert!(
        pending(index).await.len() == 1,
        "a refused trash keeps the proof so the next run can retry (spec: OC-2)",
    );
    assert_eq!(spooled(fixture.fs()), 0);
}

/// A Container put and never recorded on its row is trashed by its name.
///
/// The run was killed after its put returned and before it wrote the handle
/// onto the row, so the row says `Spooled` with no object while the object is
/// on Storage. A missing handle is not proof the Container never left the
/// device (spec: OC-2): settlement finds the object under the name the put
/// used, trashes it, and only then drops the row — rather than treating the
/// Container as never uploaded and leaving an object no record and no row names.
pub async fn an_upload_killed_before_its_row_named_the_object_is_trashed_by_name(
    fixture: &SyncUnderTest,
) {
    let store = fixture.store();
    let index = fixture.index();
    let keys = keys();
    map(fixture, None).await;

    let abandoned = interrupted_at(fixture, index, Some(store), Recorded::No).await;
    assert!(
        Library::read(store).await.holds_container(abandoned),
        "the interrupted run got as far as the put",
    );
    assert_eq!(
        pending(index).await[0].state,
        SpoolState::Spooled(None),
        "and no further than that",
    );

    let witness = ListingWitness::around(store);
    let outcome = sync_folders(request(&witness, index, &keys, fixture.fs(), 2))
        .await
        .expect("a sync after an unrecorded upload must succeed");

    assert!(
        matches!(
            &outcome.settled[..],
            [Settled::Disposed {
                container_id: settled,
                disposal: Disposal::Trashed,
            }] if *settled == abandoned
        ),
        "the object the row never named is trashed by name: {:?}",
        outcome.settled,
    );
    // The listing the run read holds control objects alone, so the handle came
    // from a lookup of the Container's name (spec: FM-3).
    assert!(witness.looked_up(abandoned));
    assert_eq!(witness.unnarrowed_pages(), 0);
    assert!(witness.listed_containers().is_empty());
    assert!(
        !Library::read(store).await.holds_container(abandoned),
        "no object is left that no record and no row names",
    );
    assert!(pending(index).await.is_empty());
    assert_eq!(spooled(fixture.fs()), 0);
}

/// An unrecorded Container Storage will not trash keeps its row for a retry.
///
/// The same interruption as
/// [`an_upload_killed_before_its_row_named_the_object_is_trashed_by_name`], on
/// a provider that refuses the trash. The row is the only thing left that says
/// which batch created the object, so it is retained (spec: OC-2, OC-3), and the
/// next run against a provider that complies trashes the object and drops the row.
pub async fn an_unrecorded_container_storage_will_not_trash_is_retried(fixture: &SyncUnderTest) {
    let store = fixture.store();
    let index = fixture.index();
    let keys = keys();
    map(fixture, None).await;

    let abandoned = interrupted_at(fixture, index, Some(store), Recorded::No).await;

    let refusing = FaultyStore::refusing_to_trash(store);
    let outcome = sync_folders(request(&refusing, index, &keys, fixture.fs(), 2))
        .await
        .expect("a trash the provider refuses does not fail the settle");
    assert!(
        matches!(
            &outcome.settled[..],
            [Settled::Disposed {
                container_id: settled,
                disposal: Disposal::LeftInStorage { .. },
            }] if *settled == abandoned
        ),
        "a refused trash is reported as left in Storage: {:?}",
        outcome.settled,
    );
    assert!(Library::read(store).await.holds_container(abandoned));
    assert_eq!(
        pending(index).await.len(),
        1,
        "a refused trash keeps the provenance (spec: OC-2)",
    );

    let retried = sync_folders(request(store, index, &keys, fixture.fs(), 3))
        .await
        .expect("retrying the settle must succeed");
    assert!(
        matches!(
            &retried.settled[..],
            [Settled::Disposed {
                container_id: settled,
                disposal: Disposal::Trashed,
            }] if *settled == abandoned
        ),
        "the next run retries the trash: {:?}",
        retried.settled,
    );
    assert!(!Library::read(store).await.holds_container(abandoned));
    assert!(pending(index).await.is_empty());
}

/// A pending row whose spool is already gone is dropped rather than kept.
///
/// A row that says its spool was finished, over a file that has since left the
/// disk — half of a cleanup some earlier run got through. Nothing about it is
/// recoverable, and nothing under its Container's name is on Storage — which is
/// what lets a row with no handle go without a trash (spec: OC-2) — so the row
/// is bookkeeping for a Container that no longer exists anywhere. Dropping one
/// that is already half gone is idempotent, which is what lets an interrupted
/// cleanup simply be run again (spec: OC-8).
pub async fn a_stale_pending_row_is_dropped_with_its_spool(fixture: &SyncUnderTest) {
    let index = fixture.index();
    let keys = keys();
    map(fixture, None).await;

    let container_id = generate_container_id().expect("the OS CSPRNG is available");
    plant_row(
        index,
        container_id,
        fixture.spool_dir().join("a-spool-that-is-not-there"),
        SpoolState::Spooled(None),
    )
    .await;

    let outcome = sync_folders(request(fixture.store(), index, &keys, fixture.fs(), 2))
        .await
        .expect("a sync over a stale row must succeed");

    assert!(
        outcome.commit.is_none(),
        "the folder held nothing to upload"
    );
    assert!(
        matches!(
            &outcome.settled[..],
            [Settled::Disposed {
                container_id: settled,
                disposal: Disposal::NeverUploaded,
            }] if *settled == container_id
        ),
        "got {:?}",
        outcome.settled,
    );
    assert!(pending(index).await.is_empty());

    // Again, over the state the first run left: the second finds nothing to do
    // rather than failing at what the first already did (spec: OC-8).
    let again = sync_folders(request(fixture.store(), index, &keys, fixture.fs(), 3))
        .await
        .expect("running the cleanup again must succeed");
    assert!(again.settled.is_empty());
}

/// Every spool file is named by a row before it can exist (spec: OC-2).
///
/// This is the ordering the whole of orphan cleanup over local ciphertext rests
/// on. A spool file that no row names is unreachable: nothing in the flow ever
/// lists the spool directory, so the row is the only handle on it there will ever
/// be, and a run that wrote the file first would leave one behind on every
/// interruption in between — a full disk, a source file that moved, a kill.
///
/// So the row goes first, and the catalog the run drives asserts it as each row
/// arrives: the path it names must not be there yet, and it may carry no object
/// handle. One such row per Container the run spooled is what says the ordering
/// held for all of them and not merely for the first.
pub async fn a_row_precedes_the_first_byte_of_a_spool(fixture: &SyncUnderTest) {
    let store = fixture.store();
    let index = fixture.index();
    let keys = keys();
    map(fixture, None).await;

    write(
        fixture.fs(),
        fixture.folder(),
        "a.jpg",
        b"the first file's bytes",
    );
    write(
        fixture.fs(),
        fixture.folder(),
        "b/c.jpg",
        b"the second file's bytes",
    );

    let watching = WatchingIndex::around(index, fixture.fs());
    let outcome = sync_folders(request(store, &watching, &keys, fixture.fs(), 1))
        .await
        .expect("a watched sync must succeed");

    let commit = outcome.commit.expect("two new files are worth a commit");
    assert_eq!(
        commit.record.additions().len(),
        2,
        "both files were committed"
    );
    assert_eq!(outcome.added.len(), 2);
    assert_eq!(
        watching.spooling_rows(),
        outcome.added.len(),
        "every Container the run spooled was announced before its file existed",
    );
    assert!(
        pending(index).await.is_empty(),
        "a committed batch leaves no rows behind (spec: OC-2)",
    );
}

/// A spool the run never finished is disposed of, along with the row naming it.
///
/// The failure this rule exists for. The run stops between creating a spool file
/// and marking it `Spooled`, so what is at the path is ciphertext no row calls
/// whole — here a Container the run did finish writing and never got to mark,
/// elsewhere half of one or no bytes at all — and nothing on Storage or in the
/// Library will ever refer to it either way. The row says that much and no more: a
/// spool this device announced and never finished, with no object behind it.
///
/// Settling it takes no verdict from the Library. Nothing that was never
/// uploaded can be current, so the file and its row go whatever the Library
/// holds (spec: OC-2, OC-3), and the source file is spooled again into a
/// Container of its own — committed exactly once, and never under the abandoned
/// ID.
pub async fn an_unfinished_spool_is_disposed_with_its_row(fixture: &SyncUnderTest) {
    let store = fixture.store();
    let index = fixture.index();
    let keys = keys();
    map(fixture, None).await;

    write(fixture.fs(), fixture.folder(), "a.jpg", b"the file's bytes");

    let watching = WatchingIndex::refusing_to_mark_spooled(index, fixture.fs());
    let result = sync_folders(request(store, &watching, &keys, fixture.fs(), 1)).await;
    let Err(SyncError::Index(IndexError::Backend { .. })) = &result else {
        panic!("a refused marking must fail the run that spooled, got {result:?}");
    };
    assert_eq!(
        watching.spooling_rows(),
        1,
        "the row was announced before the file the run then failed over",
    );

    let rows = pending(index).await;
    assert_eq!(rows.len(), 1, "one spool was announced, so one row is open");
    assert_eq!(
        rows[0].state,
        SpoolState::Spooling,
        "the run never got to say the file was whole",
    );
    let abandoned = rows[0].container_id;
    assert_eq!(
        spooled(fixture.fs()),
        1,
        "the ciphertext the run did write is still on disk, and the row names it",
    );

    let outcome = sync_folders(request(store, index, &keys, fixture.fs(), 2))
        .await
        .expect("a sync after an unfinished spool must succeed");

    assert!(
        matches!(
            &outcome.settled[..],
            [Settled::Disposed {
                container_id: settled,
                // It never left the device, so there was nothing on Storage to
                // remove.
                disposal: Disposal::NeverUploaded,
            }] if *settled == abandoned
        ),
        "an unfinished spool is this device's own to reclaim (spec: OC-2): {:?}",
        outcome.settled,
    );
    assert_eq!(
        outcome.added.len(),
        1,
        "the source file was spooled again, under a Container of its own",
    );
    assert_ne!(outcome.added[0], abandoned);

    let commit = outcome.commit.expect("the file is worth a commit");
    assert_eq!(commit.record.additions().len(), 1, "one Entry, not two");
    assert!(
        !commit
            .record
            .additions()
            .iter()
            .any(|addition| addition.container().id == abandoned),
        "the abandoned Container is not what the batch committed",
    );
    assert!(
        !commit.record.removals().contains(&abandoned),
        "a Container no record ever added is not one a record removes",
    );
    assert!(
        !Library::read(store).await.holds_container(abandoned),
        "the abandoned spool never reached Storage",
    );

    assert_eq!(
        spooled(fixture.fs()),
        0,
        "neither the abandoned spool nor the committed one is still on disk",
    );
    assert!(pending(index).await.is_empty());
}

/// A Spooling row whose spool file was never created is disposed of like any
/// other.
///
/// The far end of the same window: the row is written and the file's creation
/// never happens — a full disk, or a kill between the two calls. Disposal has to
/// treat a missing file as the outcome it wanted rather than as an error, or the
/// ordering that closes the window would open a state no run could get past.
///
/// The state is what separates this from
/// [`a_stale_pending_row_is_dropped_with_its_spool`]: both plant a row over a
/// file that is not on disk, and only the row's state says whether the file was
/// never created or was cleaned up after being finished.
///
/// And it settles in one run. A second finds nothing to do rather than failing at
/// what the first already did (spec: OC-8).
pub async fn a_spooling_row_whose_spool_was_never_created_is_disposed(fixture: &SyncUnderTest) {
    let index = fixture.index();
    let keys = keys();
    map(fixture, None).await;

    let container_id = generate_container_id().expect("the OS CSPRNG is available");
    plant_row(
        index,
        container_id,
        fixture.spool_dir().join(format!("{container_id}.spool")),
        SpoolState::Spooling,
    )
    .await;

    let outcome = sync_folders(request(fixture.store(), index, &keys, fixture.fs(), 2))
        .await
        .expect("a sync over a row whose file never appeared must succeed");

    assert!(
        outcome.commit.is_none(),
        "the folder held nothing to upload"
    );
    assert!(
        matches!(
            &outcome.settled[..],
            [Settled::Disposed {
                container_id: settled,
                disposal: Disposal::NeverUploaded,
            }] if *settled == container_id
        ),
        "got {:?}",
        outcome.settled,
    );
    assert!(pending(index).await.is_empty());
    assert_eq!(spooled(fixture.fs()), 0);

    let again = sync_folders(request(fixture.store(), index, &keys, fixture.fs(), 3))
        .await
        .expect("running the cleanup again must succeed");
    assert!(again.settled.is_empty());
}

/// Leaves behind what a run killed mid-batch would have: a spool file, a row
/// naming it, and — where a store is given — the object it had already put up,
/// recorded on the row.
///
/// The file is written the way a run writes one — prepare, create, write, flush
/// — rather than planted behind the spool's back, so that what the next run
/// finds is a spool that got as far as any interrupted run's does.
pub(super) async fn interrupted(
    fixture: &SyncUnderTest,
    index: &dyn Index,
    store: Option<&dyn ObjectStore>,
) -> ContainerId {
    interrupted_at(fixture, index, store, Recorded::Yes).await
}

/// Whether the run an [`interrupted_at`] leaves behind got to record the
/// handle its put answered with.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Recorded {
    Yes,
    /// Killed between the put returning and the row being updated.
    No,
}

/// [`interrupted`], stopped either side of recording the handle.
async fn interrupted_at(
    fixture: &SyncUnderTest,
    index: &dyn Index,
    store: Option<&dyn ObjectStore>,
    recorded: Recorded,
) -> ContainerId {
    let container_id = generate_container_id().expect("the OS CSPRNG is available");
    let ciphertext = format!("ciphertext of {container_id}").into_bytes();

    let spool = fixture.fs();
    spool
        .prepare_dir(fixture.spool_dir())
        .await
        .expect("preparing the spool directory must succeed");
    let spool_path: PathBuf = fixture.spool_dir().join(format!("{container_id}.spool"));
    let mut writer = spool
        .create(&spool_path)
        .await
        .expect("creating a spool file must succeed");
    writer
        .write(&ciphertext)
        .await
        .expect("writing a spool file must succeed");
    writer
        .finish()
        .await
        .expect("flushing a spool file must succeed");

    let object_ref = match store {
        Some(store) => Some(
            store
                .put(&container_id.object_name(), ByteStream::from(ciphertext))
                .await
                .expect("storing a Container must succeed")
                .object_ref,
        ),
        None => None,
    };
    let object_ref = object_ref.filter(|_| recorded == Recorded::Yes);
    plant_row(
        index,
        container_id,
        spool_path,
        SpoolState::Spooled(object_ref),
    )
    .await;
    container_id
}

/// Records one pending row by hand, in whichever state the case is about.
///
/// The spool file next to it is the caller's to write, to leave half-written, or
/// to leave out — which is the whole variation between the cases that plant a
/// row, so it is the one thing this does not decide.
async fn plant_row(
    index: &dyn Index,
    container_id: ContainerId,
    spool_path: PathBuf,
    state: SpoolState,
) {
    index
        .record_pending_row(PendingRow {
            commit_attempted: false,
            materializes: true,
            container_id,
            spool_path,
            batch: BatchId::new("an-interrupted-run"),
            created_at: at(1),
            state,
        })
        .await
        .expect("recording a pending row must succeed");
}
