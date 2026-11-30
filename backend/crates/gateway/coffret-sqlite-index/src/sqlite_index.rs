use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use async_trait::async_trait;
use coffret_model::{
    ContainerId, ContainerSummary, EntryLocation, EntryPath, Generation, IndexCheckpoint,
    LibraryName,
};
use coffret_usecase::device_state::{
    AttemptedSlot, BatchId, CommittedEnvelopes, DeviceTime, HeldParcel, KeptEnvelope,
    KeptPieceList, KeptPieces, LocalEntry, LocalObservation, Mapping, PendingRow, Reservation,
    ReservationId, VerifiedReplica,
};
use coffret_usecase::filter::DepositedBook;
use coffret_usecase::folder_figures::{FolderContents, LibrarySummary, Side};
use coffret_usecase::{
    CommittedBatch, Index, IndexError, IndexResult, JournalRecord, SnapshotContent,
};
use rusqlite::{Connection, TransactionBehavior};
use tracing::warn;

use crate::error::classify;
use crate::{device_state, folder_totals, library_state, schema, snapshot_pieces};

/// How long a statement waits for another connection to let go of the file.
///
/// Seconds rather than milliseconds, because of what stands on either side of
/// the wait. What holds the write lock is one commit of one flow — a sync
/// recording what it uploaded, a fetch marking one file present — and what waits
/// is a listing somebody is looking at. A read that waited out a commit and then
/// answered is right; one that gave up after a fraction of a second and reported
/// the catalog unusable would be a failure invented out of two processes each
/// doing exactly what it is for.
const BUSY_TIMEOUT: Duration = Duration::from_secs(10);

/// One Library's [`Index`], kept in one SQLite file.
///
/// SQLite is synchronous and the port is not, so every operation runs on a
/// blocking thread against a single connection held under a lock. One connection
/// *per process* is enough: inside a process the lock is never the contended
/// thing, and a second connection would only bring SQLite's own writer
/// contention into a process that has no second writer.
///
/// A second *process* is another matter, and it is the ordinary arrangement
/// rather than a mistake: a server holding this catalog open to answer a browser
/// while the same person runs a sync in a terminal is two processes over one
/// file. So the file is opened in write-ahead logging mode, where readers and
/// one writer coexist and a read never waits on a write at all, and a write that
/// meets another process's write waits up to the `BUSY_TIMEOUT` this module
/// sets instead of failing (spec: CK-13). Both settings are the file's and the
/// connection's rather than this type's, which is what makes them hold
/// whichever process opened it.
///
/// Each operation runs in one transaction, so a rejected replay leaves the
/// catalog exactly as it was — the all-or-nothing a commit means (spec: CP-1).
pub struct SqliteIndex {
    connection: Arc<Mutex<Connection>>,
    pending_lock_path: std::path::PathBuf,
}

impl SqliteIndex {
    /// Opens the catalog kept in the file at `path`, creating it if there is
    /// none.
    ///
    /// Library-wide state is rebuildable; device-local state is not. Layout 7
    /// is upgraded transactionally to preserve its provenance as uncertain.
    /// Other unreadable device layouts are refused; compatible cached Catalog
    /// layouts may be rebuilt from Storage (spec: RV-5, OC-2).
    ///
    /// The journal mode and the busy timeout are set before the layout is
    /// looked at, because preparing the layout is itself a write and so is the
    /// first thing that could meet another process holding the file.
    ///
    /// A file that is not there yet is created readable and writable by its
    /// owner alone before SQLite sees it, whatever the process umask.
    pub fn open(path: impl AsRef<Path>) -> IndexResult<Self> {
        let path = path.as_ref();
        create_owner_only(path)?;
        let mut connection = Connection::open(path).map_err(classify("opening the Index file"))?;
        share(&connection)?;
        schema::prepare(&mut connection)?;
        Ok(Self {
            connection: Arc::new(Mutex::new(connection)),
            pending_lock_path: crate::pending_ownership::path_for(path)?,
        })
    }

    /// Runs a read on a blocking thread.
    async fn read<T>(
        &self,
        operation: &'static str,
        work: impl FnOnce(&Connection) -> IndexResult<T> + Send + 'static,
    ) -> IndexResult<T>
    where
        T: Send + 'static,
    {
        let connection = Arc::clone(&self.connection);
        join(
            operation,
            tokio::task::spawn_blocking(move || work(&locked(&connection))),
        )
        .await
    }

    /// Runs a write on a blocking thread, in one transaction.
    ///
    /// The transaction is immediate: it takes the write lock before the work
    /// reads anything, so a write that reads the checkpoint and then writes
    /// waits for another process's write instead of failing at its first
    /// statement with a snapshot it can no longer extend (spec: CK-13).
    async fn write<T>(
        &self,
        operation: &'static str,
        work: impl FnOnce(&Connection) -> IndexResult<T> + Send + 'static,
    ) -> IndexResult<T>
    where
        T: Send + 'static,
    {
        let connection = Arc::clone(&self.connection);
        join(
            operation,
            tokio::task::spawn_blocking(move || {
                let mut guard = locked(&connection);
                let transaction = guard
                    .transaction_with_behavior(TransactionBehavior::Immediate)
                    .map_err(classify(operation))?;
                let outcome = work(&transaction)?;
                transaction.commit().map_err(classify(operation))?;
                Ok(outcome)
            }),
        )
        .await
    }
}

/// Puts one connection into the arrangement two processes over one file need.
///
/// Write-ahead logging is a property of the *file* and survives it being closed,
/// so a second process finds it already set; the pragma is issued on every open
/// anyway, because whichever process gets there first is not decided anywhere.
/// The statement answers with the mode that is now in force, which is why it is
/// run as a query — SQLite reports a refusal by naming the mode it kept rather
/// than by failing, and a file on a filesystem with no shared memory keeps its
/// old one.
///
/// The busy timeout is the connection's own and is set on each of them.
///
/// So the answer is read, and a mode other than `wal` is said out loud rather
/// than opened past in silence. It is said and not refused. What lapses without
/// write-ahead logging is that a read never waits on another process's write;
/// what stays is the busy timeout, under which a read that meets a write waits
/// for it instead of failing, and the all-or-nothing of each transaction
/// (spec: CP-1). A server beside a sync then answers a listing a commit later
/// rather than at once, which is worse and still correct — whereas refusing
/// would take the Library away altogether from whoever keeps their state
/// directory on a filesystem that cannot map shared memory, where a single
/// process was never at risk. The event is the one place that difference shows,
/// and it carries the mode and nothing about where the file is (spec: EL-1).
fn share(connection: &Connection) -> IndexResult<()> {
    const OPERATION: &str = "preparing the Index file to be shared";

    let mode = connection
        .query_row("PRAGMA journal_mode = WAL", [], |row| {
            row.get::<_, String>(0)
        })
        .map_err(classify(OPERATION))?;
    if !mode.eq_ignore_ascii_case("wal") {
        warn!(
            operation = "open_index",
            journal_mode = %mode,
            "the Index file would not take write-ahead logging, so a read in one process \
             waits for a write in another instead of answering beside it",
        );
    }
    connection
        .busy_timeout(BUSY_TIMEOUT)
        .map_err(classify(OPERATION))
}

/// Creates the Index file readable and writable by its owner alone, where there
/// is none yet.
///
/// The catalog is plaintext and is the one file of a Library that names Entry
/// Paths, so whose account can read it is not a choice any caller gets to make
/// differently — which is why the rule is here, in the one call every opener
/// of a catalog goes through, rather than beside each of them. Left to SQLite
/// the file would be created at whatever the process umask leaves of `0644`,
/// which on a permissive umask is a catalog the owner's group can read; and a
/// file that somebody deleted comes back through `map` or the explorer, not
/// only through the `init` that makes a Library.
///
/// `create_new`, and nothing is written: a file already there is not opened
/// here at all, so it keeps its contents and whatever mode it was given, and
/// meeting it is not a failure. SQLite creates the `-wal` and `-shm` beside the
/// database at the database's own mode, so this one file's mode covers all
/// three.
fn create_owner_only(path: &Path) -> IndexResult<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);

    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Applied as the file is created, so there is no instant at which it
        // exists at another mode.
        options.mode(0o600);
    }

    match options.open(path) {
        Ok(_) => Ok(()),
        Err(cause) if cause.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(cause) => Err(IndexError::Backend {
            operation: "creating the Index file",
            cause: Arc::new(cause),
        }),
    }
}

/// Takes the connection, and takes it back after a panic.
///
/// A task that panicked mid-operation left its transaction unfinished, and
/// SQLite rolls an unfinished transaction back when it is dropped, so what is
/// behind the lock is a whole catalog either way.
fn locked(connection: &Mutex<Connection>) -> MutexGuard<'_, Connection> {
    connection
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Waits for the blocking thread, reporting a thread that never finished.
async fn join<T>(
    operation: &'static str,
    handle: tokio::task::JoinHandle<IndexResult<T>>,
) -> IndexResult<T> {
    match handle.await {
        Ok(outcome) => outcome,
        Err(error) => Err(IndexError::Backend {
            operation,
            cause: Arc::new(error),
        }),
    }
}

#[async_trait]
impl Index for SqliteIndex {
    async fn own_pending_rows(&self) -> IndexResult<coffret_usecase::PendingRowsGuard> {
        crate::pending_ownership::take(&self.pending_lock_path)
    }

    async fn restore(&self, snapshot: SnapshotContent) -> IndexResult<()> {
        self.write("restoring from a Snapshot", move |connection| {
            library_state::restore(connection, snapshot)
        })
        .await
    }

    async fn apply(&self, record: JournalRecord) -> IndexResult<()> {
        self.write("replaying a Journal record", move |connection| {
            library_state::apply(connection, record)
        })
        .await
    }

    async fn refresh(&self, batch: CommittedBatch) -> IndexResult<()> {
        self.write("applying this device's own commit", move |connection| {
            library_state::refresh(connection, batch)
        })
        .await
    }

    async fn complete_applied(&self, batch: CommittedBatch) -> IndexResult<()> {
        self.write(
            "completing this device's own commit another process applied",
            move |connection| library_state::complete_applied(connection, batch),
        )
        .await
    }

    async fn snapshot(&self) -> IndexResult<SnapshotContent> {
        self.read("reading the catalog", library_state::snapshot)
            .await
    }

    async fn checkpoint(&self) -> IndexResult<Option<IndexCheckpoint>> {
        self.read("reading the checkpoint", library_state::checkpoint)
            .await
    }

    async fn library_name(&self) -> IndexResult<Option<LibraryName>> {
        self.read("reading the Library's name", library_state::library_name)
            .await
    }

    async fn entry_at(&self, path: &EntryPath) -> IndexResult<Option<EntryLocation>> {
        let path = path.clone();
        self.read("reading an Entry", move |connection| {
            library_state::entry_at(connection, &path)
        })
        .await
    }

    async fn entries_under(&self, prefix: Option<&EntryPath>) -> IndexResult<Vec<EntryLocation>> {
        let prefix = prefix.cloned();
        self.read("reading a subtree's Entries", move |connection| {
            library_state::entries_under(connection, prefix.as_ref())
        })
        .await
    }

    async fn entries_between(
        &self,
        from: Option<&EntryPath>,
        before: Option<&EntryPath>,
    ) -> IndexResult<Vec<EntryLocation>> {
        let (from, before) = (from.cloned(), before.cloned());
        self.read("reading a range of Entries", move |connection| {
            library_state::entries_between(connection, from.as_ref(), before.as_ref())
        })
        .await
    }

    async fn entries_in(&self, container_id: ContainerId) -> IndexResult<Vec<EntryLocation>> {
        self.read("reading a Container's Entries", move |connection| {
            library_state::entries_in(connection, container_id)
        })
        .await
    }

    async fn containers_under(
        &self,
        prefix: Option<&EntryPath>,
    ) -> IndexResult<Vec<ContainerSummary>> {
        let prefix = prefix.cloned();
        self.read("reading a subtree's Containers", move |connection| {
            library_state::containers_under(connection, prefix.as_ref())
        })
        .await
    }

    async fn containers_among(
        &self,
        ids: &BTreeSet<ContainerId>,
    ) -> IndexResult<Vec<ContainerSummary>> {
        let ids = ids.clone();
        self.read("reading the named Containers", move |connection| {
            library_state::containers_among(connection, &ids)
        })
        .await
    }

    async fn entry_count(&self) -> IndexResult<u64> {
        self.read("counting the current Entries", library_state::entry_count)
            .await
    }

    async fn containers(&self) -> IndexResult<Vec<ContainerSummary>> {
        self.read("reading the current Containers", library_state::containers)
            .await
    }

    async fn folder_contents(&self, folder: Option<&EntryPath>) -> IndexResult<FolderContents> {
        let folder = folder.cloned();
        self.read("reading one folder's contents", move |connection| {
            folder_totals::folder_contents(connection, folder.as_ref())
        })
        .await
    }

    async fn library_summary(&self) -> IndexResult<LibrarySummary> {
        self.read(
            "reading the Library's totals",
            folder_totals::library_summary,
        )
        .await
    }

    async fn folders(&self) -> IndexResult<Vec<EntryPath>> {
        self.read("reading the Library's folders", folder_totals::folders)
            .await
    }

    async fn recent_books(&self, most: usize) -> IndexResult<Vec<DepositedBook>> {
        self.read("reading the most recent books", move |connection| {
            folder_totals::recent_books(connection, most)
        })
        .await
    }

    async fn folder_beside(
        &self,
        folder: Option<&EntryPath>,
        bound: Option<&EntryPath>,
        side: Side,
    ) -> IndexResult<Option<EntryPath>> {
        let folder = folder.cloned();
        let bound = bound.cloned();
        self.read(
            "reading the nearest folder beside a row",
            move |connection| {
                folder_totals::child_beside(
                    connection,
                    folder_totals::Children::Folders,
                    folder.as_ref(),
                    bound.as_ref(),
                    side,
                )
            },
        )
        .await
    }

    async fn entry_beside(
        &self,
        folder: Option<&EntryPath>,
        bound: Option<&EntryPath>,
        side: Side,
    ) -> IndexResult<Option<EntryPath>> {
        let folder = folder.cloned();
        let bound = bound.cloned();
        self.read(
            "reading the nearest Entry beside a row",
            move |connection| {
                folder_totals::child_beside(
                    connection,
                    folder_totals::Children::Entries,
                    folder.as_ref(),
                    bound.as_ref(),
                    side,
                )
            },
        )
        .await
    }

    async fn set_mapping(&self, mapping: Mapping) -> IndexResult<()> {
        self.write("recording a mapping", move |connection| {
            device_state::set_mapping(connection, &mapping)
        })
        .await
    }

    async fn mappings(&self) -> IndexResult<Vec<Mapping>> {
        self.read("reading the mappings", device_state::mappings)
            .await
    }

    async fn mark_present(&self, observation: LocalObservation) -> IndexResult<()> {
        self.write("recording a materialized file", move |connection| {
            device_state::mark_present(connection, &observation)?;
            folder_totals::recount(connection, [observation.path.as_str()])
        })
        .await
    }

    async fn mark_absent(&self, path: &EntryPath, at: DeviceTime) -> IndexResult<()> {
        let path = path.clone();
        self.write("recording a file as gone", move |connection| {
            device_state::mark_absent(connection, &path, at)?;
            folder_totals::recount(connection, [path.as_str()])
        })
        .await
    }

    async fn forget_local_entry(&self, path: &EntryPath) -> IndexResult<()> {
        let path = path.clone();
        self.write("forgetting a local file's row", move |connection| {
            device_state::forget_local_entry(connection, &path)?;
            folder_totals::recount(connection, [path.as_str()])
        })
        .await
    }

    async fn local_entry_at(&self, path: &EntryPath) -> IndexResult<Option<LocalEntry>> {
        let path = path.clone();
        self.read("reading a local file's row", move |connection| {
            device_state::local_entry_at(connection, &path)
        })
        .await
    }

    async fn present_under(&self, prefix: Option<&EntryPath>) -> IndexResult<Vec<LocalEntry>> {
        let prefix = prefix.cloned();
        self.read("reading what this device has", move |connection| {
            device_state::present_under(connection, prefix.as_ref())
        })
        .await
    }

    async fn present_outside(&self, excluded: &BTreeSet<&str>) -> IndexResult<Vec<LocalEntry>> {
        let excluded: Vec<String> = excluded.iter().map(|&folder| folder.to_owned()).collect();
        self.read(
            "reading what this device has outside some folders",
            move |connection| device_state::present_outside(connection, &excluded),
        )
        .await
    }

    async fn present_in(&self, folder: Option<&EntryPath>) -> IndexResult<Vec<LocalEntry>> {
        let folder = folder.cloned();
        self.read(
            "reading what this device has in one folder",
            move |connection| device_state::present_in(connection, folder.as_ref()),
        )
        .await
    }

    async fn entries_absent_under(
        &self,
        prefix: Option<&EntryPath>,
    ) -> IndexResult<Vec<EntryLocation>> {
        let prefix = prefix.cloned();
        self.read(
            "reading a subtree's Entries this device does not have",
            move |connection| device_state::entries_absent_under(connection, prefix.as_ref()),
        )
        .await
    }

    async fn any_remote_in(&self, folder: Option<&EntryPath>) -> IndexResult<bool> {
        let folder = folder.cloned();
        self.read(
            "asking whether a folder is wholly on this device",
            move |connection| device_state::any_remote_in(connection, folder.as_ref()),
        )
        .await
    }

    async fn awaiting_relocation(&self) -> IndexResult<Vec<LocalEntry>> {
        self.read(
            "reading what waits to be relocated",
            device_state::awaiting_relocation,
        )
        .await
    }

    async fn relocate_local_entries(
        &self,
        relocated: &[(EntryPath, EntryPath)],
    ) -> IndexResult<()> {
        let relocated = relocated.to_vec();
        self.write("re-keying relocated files' rows", move |connection| {
            device_state::relocate_local_entries(connection, &relocated)?;
            folder_totals::recount(
                connection,
                relocated
                    .iter()
                    .flat_map(|(from, to)| [from.as_str(), to.as_str()]),
            )
        })
        .await
    }

    async fn present_without_entry(&self) -> IndexResult<Vec<LocalEntry>> {
        self.read(
            "reading what the Library left behind",
            device_state::present_without_entry,
        )
        .await
    }

    async fn record_pending_row(&self, pending: PendingRow) -> IndexResult<()> {
        self.write("recording a spool", move |connection| {
            device_state::record_pending_row(connection, &pending)
        })
        .await
    }

    async fn mark_spooled(&self, container_id: ContainerId) -> IndexResult<()> {
        self.write("marking a Container spooled", move |connection| {
            device_state::mark_spooled(connection, container_id)
        })
        .await
    }

    async fn mark_commit_attempted(
        &self,
        container_ids: &[ContainerId],
        slot: &AttemptedSlot,
    ) -> IndexResult<()> {
        let container_ids = container_ids.to_vec();
        let slot = slot.clone();
        self.write("marking a commit attempted", move |connection| {
            device_state::mark_commit_attempted(connection, &container_ids, &slot)
        })
        .await
    }

    async fn attempted_slots(&self, batch: &BatchId) -> IndexResult<Vec<AttemptedSlot>> {
        let batch = batch.clone();
        self.read("reading the attempted commit slots", move |connection| {
            device_state::attempted_slots(connection, &batch)
        })
        .await
    }

    async fn clear_pending_row(&self, container_id: ContainerId) -> IndexResult<()> {
        self.write("clearing a spool", move |connection| {
            device_state::clear_pending_row(connection, container_id)
        })
        .await
    }

    async fn pending_rows(&self) -> IndexResult<Vec<PendingRow>> {
        self.read("reading the spools", device_state::pending_rows)
            .await
    }

    async fn keep_envelopes(&self, envelopes: CommittedEnvelopes) -> IndexResult<bool> {
        self.write("keeping the committed Key Envelopes", move |connection| {
            device_state::keep_envelopes(connection, &envelopes)
        })
        .await
    }

    async fn kept_envelopes(
        &self,
        containers: &BTreeSet<ContainerId>,
    ) -> IndexResult<BTreeMap<ContainerId, KeptEnvelope>> {
        let containers = containers.clone();
        self.read("reading the kept Key Envelopes", move |connection| {
            device_state::kept_envelopes(connection, &containers)
        })
        .await
    }

    async fn kept_envelope_counts(&self) -> IndexResult<BTreeMap<Generation, u64>> {
        self.read(
            "counting the kept Key Envelopes",
            device_state::kept_envelope_counts,
        )
        .await
    }

    async fn verified_replicas(&self) -> IndexResult<BTreeMap<String, VerifiedReplica>> {
        self.read(
            "reading the verified Keyring replicas",
            device_state::verified_replicas,
        )
        .await
    }

    async fn keep_verified_replicas(
        &self,
        replicas: BTreeMap<String, VerifiedReplica>,
    ) -> IndexResult<()> {
        self.write("keeping the verified Keyring replicas", move |connection| {
            device_state::keep_verified_replicas(connection, &replicas)
        })
        .await
    }

    async fn kept_pieces(&self) -> IndexResult<Option<KeptPieces>> {
        self.read(
            "reading the kept Index Snapshot pieces",
            snapshot_pieces::kept_pieces,
        )
        .await
    }

    async fn keep_pieces(&self, list: KeptPieceList) -> IndexResult<bool> {
        self.write("keeping the Index Snapshot pieces", move |connection| {
            snapshot_pieces::keep_pieces(connection, &list)
        })
        .await
    }

    async fn hold_parcel(&self, parcel: HeldParcel) -> IndexResult<()> {
        self.write("recording a held parcel", move |connection| {
            device_state::hold_parcel(connection, &parcel)
        })
        .await
    }

    async fn held_parcels(&self) -> IndexResult<Vec<HeldParcel>> {
        self.read("reading the held parcels", device_state::held_parcels)
            .await
    }

    async fn held_parcels_of(&self, container_id: ContainerId) -> IndexResult<Vec<HeldParcel>> {
        self.read("reading one Container's held parcels", move |connection| {
            device_state::held_parcels_of(connection, container_id)
        })
        .await
    }

    async fn let_go_parcel(&self, container_id: ContainerId, index: u64) -> IndexResult<()> {
        self.write("letting go of a held parcel", move |connection| {
            device_state::let_go_parcel(connection, container_id, index)
        })
        .await
    }

    async fn reserve(&self, folder: Option<&EntryPath>) -> IndexResult<ReservationId> {
        let folder = folder.cloned();
        self.write("recording a reservation", move |connection| {
            device_state::reserve(connection, folder.as_ref())
        })
        .await
    }

    async fn extend_reservation(&self, id: ReservationId, path: &EntryPath) -> IndexResult<()> {
        let path = path.clone();
        self.write("extending a reservation", move |connection| {
            device_state::extend_reservation(connection, id, &path)
        })
        .await
    }

    async fn mark_received(&self, id: ReservationId) -> IndexResult<()> {
        self.write("marking a reservation received", move |connection| {
            device_state::mark_received(connection, id)
        })
        .await
    }

    async fn reservations(&self) -> IndexResult<Vec<Reservation>> {
        self.read("reading the reservations", device_state::reservations)
            .await
    }

    async fn release_reservation(&self, id: ReservationId) -> IndexResult<()> {
        self.write("releasing a reservation", move |connection| {
            device_state::release_reservation(connection, id)
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use coffret_logging::testing::CapturedLogs;
    use tracing::Level;

    use super::*;

    // CK-13: the coexistence of a server and a sync rests on write-ahead
    // logging, and SQLite declines it by naming the mode it kept rather than by
    // failing. An in-memory database is one that really does decline it — it
    // answers `memory` — so the answer is read and said, and the open goes on.
    #[test]
    fn a_journal_mode_other_than_wal_is_reported_rather_than_ignored() {
        let connection = Connection::open_in_memory().expect("an in-memory database opens");
        let logs = CapturedLogs::capture();

        share(&connection).expect("a mode other than WAL is reported, not refused");

        let event = logs.only(Level::WARN);
        assert_eq!(event.field("operation"), "open_index");
        assert_eq!(event.field("journal_mode"), "memory");
    }
}
