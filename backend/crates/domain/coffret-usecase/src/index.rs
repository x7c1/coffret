use std::collections::{BTreeMap, BTreeSet};

use async_trait::async_trait;
use coffret_model::{
    ContainerId, ContainerSummary, EntryLocation, EntryPath, Generation, IndexCheckpoint,
    JournalRecord, LibraryName, SnapshotContent,
};

use crate::committed_batch::CommittedBatch;
use crate::device_state::{
    AttemptedSlot, BatchId, CommittedEnvelopes, DeviceTime, HeldParcel, KeptEnvelope,
    KeptPieceList, KeptPieces, LocalEntry, LocalObservation, Mapping, PendingRow, Reservation,
    ReservationId, VerifiedReplica,
};
use crate::filter::{derive_recent_books, DepositedBook};
use crate::folder_figures::{
    derive_folder_contents, derive_folders, derive_library_summary, FolderContents, LibrarySummary,
    Side,
};
use crate::index_error::IndexResult;

/// The cached Catalog and device-local records of one Library.
///
/// The Index answers, without asking Storage anything, which Container holds
/// the Entry at an Entry Path and where inside it — which is what lets a scan
/// detect changed files quickly and a reader open a page without a lookup. It
/// catalogs the whole Library, not only what this device keeps on disk: a
/// laptop holding just `albums/` still knows which Container every page under
/// `books/` lives in, which is exactly what lets every device restore an
/// identical catalog from one Index Snapshot (spec: CK-7, EP-9).
///
/// Its cached Catalog is reconstructed from intact control state without
/// opening Containers. Device-local records cannot be reconstructed from
/// Storage, and a cache rebuild preserves them (spec: RV-1, RV-5, CK-7).
///
/// # Two states, kept apart
///
/// Everything here divides in two, and the division is structural rather than
/// conventional:
///
/// - **Library-wide** — the checkpoint, the current Containers, every
///   current Entry, and the Library's name (spec: FM-15, FM-16). This is
///   precisely what an Index Snapshot carries, so
///   [`restore`](Self::restore) replaces it wholesale and
///   [`snapshot`](Self::snapshot) hands it back (spec: CK-7).
/// - **Device-local** — how this device maps the Library onto its folders
///   (spec: EP-9), which Entries it has actually put on disk (spec: EP-10),
///   what it has spooled before committing (spec: OC-2), which parcels of
///   the Containers it read it still holds (spec: PK-21), which dropped
///   files wait to be packed (spec: PK-17), and the Key Envelope of each
///   current Container a fetch opens it with (spec: KL-19). None of it is ever
///   uploaded, and no Library-wide operation touches it — save that each
///   materialization record is kept about the Entry it names
///   ([`LocalObservation::entry`]): a rename, replayed or reached through an
///   adopted Snapshot, marks the file this device has of the renamed Entry to
///   follow it, since the file stays where it was placed; a replacement carries
///   the record over to the Entry that takes its Entry's place; removing the
///   Entry clears the mark again; and a record whose path another Entry comes
///   to hold is forgotten rather than read as that Entry's (spec: FM-15,
///   EP-10).
///
/// # Catching up
///
/// A stale device starts from whichever is newer, its own Index or the newest
/// valid checkpoint, and replays only the Journal records after that point
/// (spec: CK-9). That is [`restore`](Self::restore) then
/// [`apply`](Self::apply) when the checkpoint is newer, and
/// [`apply`](Self::apply) alone when its own Index is — the usual case between
/// Snapshots. Neither opens a Container, because a record carries what the
/// Containers it adds hold (spec: CP-11).
///
/// A device that committed a batch itself takes [`refresh`](Self::refresh)
/// instead, which is [`apply`](Self::apply) of that batch's record plus the
/// device-local bookkeeping only the committer has.
///
/// Every operation is atomic: an implementation applies the whole of one and
/// nothing of a failed one, so a catalog is never left half-caught-up.
#[async_trait]
pub trait Index: Send + Sync {
    /// Exclusively owns this device's pending rows until the returned guard is
    /// dropped. Sync, freeze and deletion take this before reading or creating
    /// spools, so settlement cannot reclaim another live run's data
    /// (spec: OC-2).
    /// Implementations must coordinate separate connections and processes.
    async fn own_pending_rows(&self) -> IndexResult<crate::PendingRowsGuard>;

    /// Adopts an Index Snapshot's content, replacing the Library-wide state.
    ///
    /// The Snapshot is the whole Library at one committed state, so this is a
    /// replacement and not a merge: the previous Containers and Entries are
    /// gone, whatever the Snapshot does not mention included (spec: RV-1).
    ///
    /// Device state is left as it was, save what each materialization record
    /// says about its Entry ([`LocalObservation::entry`]): a file whose Entry
    /// the Snapshot holds at another path than its own is marked to follow it
    /// there, as replaying the renames in between would have, and one whose
    /// Entry stands at its own path waits for nothing
    /// ([`LocalEntry::relocate_to`]). A record whose Entry the Snapshot no
    /// longer holds is carried over to the Entry standing where its Entry
    /// stood, where that Entry's Container is one the replaced catalog did not
    /// hold — the shape every replacement has, an update, a freeze absorbing a
    /// file or a rebuilt Pack, since each brings a new Container (spec: EP-6).
    /// Any other record of an Entry that left waits for nothing, and is
    /// forgotten where another Entry now holds the path it stands at: an Entry
    /// that was already current, a rename brought there, is never one the
    /// record's file is a copy of (spec: FM-15, EP-10, EP-15). Nothing else of
    /// this device's is touched. That is
    /// what lets a Snapshot another device wrote be adopted unchanged: it
    /// carries no local root mappings, no local paths, and no record of what
    /// any device has materialized, so two devices laid out differently adopt
    /// the same content (spec: CK-7). What makes adopting another device's Snapshot *safe* is a
    /// separate matter and not this operation's: the Snapshot is authenticated
    /// under a purpose key derived from the Master Key, and its checkpoint names
    /// the committed Keyring tuples it depends on (spec: CK-9, CK-3, RV-3).
    ///
    /// The Library's name the content carries replaces the one the catalog
    /// held, and a content carrying none leaves the catalog naming none
    /// (spec: FM-16).
    ///
    /// The content's provenance comes with it:
    /// [`SnapshotContent::adopted_from`](crate::SnapshotContent::adopted_from)
    /// becomes the checkpoint object this catalog was last adopted from,
    /// replacing whatever it named before.
    async fn restore(&self, snapshot: SnapshotContent) -> IndexResult<()>;

    /// Replays one committed Journal record.
    ///
    /// The record's removals leave the current set first, its renames then
    /// change the current paths of the Entries they name all at once, and its
    /// additions enter last, which is the order the commit's own uniqueness
    /// check runs in — a path may pass from a replaced Container to its
    /// replacement in one record (spec: EP-6), and two Entries may swap their
    /// names (spec: FM-15). The checkpoint then advances to the head this
    /// record became (spec: CP-1, CK-1).
    ///
    /// A rename changes an Entry's current path and nothing else: its
    /// Container, its entry number and the captured path its Container
    /// recorded stay as they were. Each one is held to FM-15's state rules
    /// against this catalog, and one that breaks any of them refuses the whole
    /// record with
    /// [`IndexError::RenameRefused`](crate::IndexError::RenameRefused), leaving
    /// the catalog and this device's rows exactly as they were. The row of a
    /// file this device has of a renamed Entry stays keyed by the path the
    /// file stands at, and records where the Entry stands now
    /// ([`LocalEntry::relocate_to`]) until the file is relocated or placed
    /// afresh.
    ///
    /// A record whose Entry this record replaces — removes its Container and
    /// adds, at the path the Entry stood at, an Entry of a Container the
    /// record adds — is carried over to the replacement (spec: EP-6). One whose
    /// Entry the record removes outright waits for nothing any more, and is
    /// forgotten where another Entry holds the path its file stands at; so is
    /// one whose Entry left earlier and whose path this record gives to another
    /// Entry, by an addition or a rename. Such a file is not a copy of that
    /// Entry, and a record kept there would claim it (spec: EP-10, EP-15).
    ///
    /// A record whose generation is at or below the head this Index stands at
    /// is refused before any of it is looked at, with
    /// [`IndexError::AlreadyApplied`](crate::IndexError::AlreadyApplied), and
    /// the catalog and this device's rows stay exactly as they were. The check
    /// is part of the same atomic operation as the apply it guards, so another
    /// process replaying into the same catalog cannot land the record between
    /// the two: a second application is refused by its generation rather than
    /// by whatever it would have collided on, and a record no collision would
    /// stop — one carrying only removals, or the two halves of a swap — never
    /// carries the catalog back (spec: CK-9, RV-5). With that refusal set
    /// apart, a duplicate or a refused rename always reports a record no
    /// commit could have produced from this catalog.
    ///
    /// No Container is opened: the record carries each new Container's kind and
    /// entry table (spec: CP-11).
    ///
    /// A record carrying the Library's name makes it the catalog's name; one
    /// carrying none leaves the name the catalog held, since the Library's name
    /// is the one the latest record carrying a name gives (spec: FM-15).
    ///
    /// Which checkpoint object this catalog was adopted from is left as it was.
    /// A replay carries the catalog past the Snapshot it started from without
    /// changing where it started, and one that has only ever replayed records
    /// has adopted none, so the provenance stays `None` there (spec: CK-9).
    async fn apply(&self, record: JournalRecord) -> IndexResult<()>;

    /// Applies this device's own batch, after its commit succeeded.
    ///
    /// The Library-wide half is exactly [`apply`](Self::apply) of the batch's
    /// record — a commit changes the current set the same way whoever made it
    /// (spec: CP-1). Beyond that it records what only the committer knows: the
    /// files it put on disk become `present` (spec: EP-10), and the spools of
    /// the Containers the batch uploaded stop being pending, because a
    /// committed Container is no longer a candidate for orphan cleanup
    /// (spec: OC-2).
    ///
    /// The reservations the batch names in
    /// [`released`](CommittedBatch::released) are released in the same
    /// operation, so a drop's Pack is never committed while its reservation
    /// still says it waits for one, nor the reservation gone while the batch
    /// that packs it has not committed (spec: PK-17).
    ///
    /// It is never called for a batch whose record was not created: before that
    /// the batch has changed nothing (spec: CP-1). Being [`apply`](Self::apply)
    /// of the record first, it refuses a record the Index already stands at or
    /// past the same way, recording nothing of the batch's own.
    async fn refresh(&self, batch: CommittedBatch) -> IndexResult<()>;

    /// Records the device-local half of this device's own batch, whose record the
    /// Index holds already.
    ///
    /// [`refresh`](Self::refresh) refuses a record the Index stands at or past
    /// with [`IndexError::AlreadyApplied`](crate::IndexError::AlreadyApplied)
    /// and records nothing of the batch's own. That is what it meets when
    /// another process over the same Index — a server answering a browser
    /// while a `sync` runs in a terminal — replays the record between the
    /// create and the refresh (spec: CK-9). The record is in the catalog then,
    /// and only the device-local half is missing: this records it. The files the
    /// batch put on disk become `present` (spec: EP-10), the pending rows of the
    /// Containers the record adds are cleared (spec: OC-2), and the
    /// reservations in [`released`](CommittedBatch::released) are released
    /// (spec: PK-17), all in one operation, as `refresh` records them.
    ///
    /// The catalog and its checkpoint are left exactly as they are: the record
    /// is read for the Containers it adds and is not applied.
    async fn complete_applied(&self, batch: CommittedBatch) -> IndexResult<()>;

    /// The whole Library-wide state, in canonical order, ready to be encoded
    /// and uploaded when the checkpoint policy asks for a Snapshot
    /// (spec: CK-8).
    ///
    /// Containers come ordered by ID and Entries by the canonical bytes of
    /// their Entry Path (spec: EP-3), so that two devices at one committed
    /// state produce the same content rather than two orderings of it.
    ///
    /// Fails with [`IndexError::NoCheckpoint`](crate::IndexError::NoCheckpoint)
    /// on an Index that stands at no committed state yet: there is nothing to
    /// checkpoint.
    async fn snapshot(&self) -> IndexResult<SnapshotContent>;

    /// The committed Library state this Index stands at, or `None` on one that
    /// has never restored or applied anything.
    ///
    /// It is what a device catching up compares against the newest checkpoint
    /// on Storage to decide which of the two is the newer starting point
    /// (spec: CK-9).
    async fn checkpoint(&self) -> IndexResult<Option<IndexCheckpoint>>;

    /// The Library's name as this catalog holds it, or `None` where no record
    /// or Snapshot it took in carried one (spec: FM-15, FM-16).
    ///
    /// Read without asking Storage anything, so it is the name as of the head
    /// the catalog stands at. The default reads it off
    /// [`snapshot`](Self::snapshot), which an adapter holding the name apart
    /// answers more cheaply; a catalog standing at no committed state names
    /// nothing.
    async fn library_name(&self) -> IndexResult<Option<LibraryName>> {
        match self.snapshot().await {
            Ok(content) => Ok(content.library_name().cloned()),
            Err(crate::IndexError::NoCheckpoint) => Ok(None),
            Err(other) => Err(other),
        }
    }

    /// Where the current Entry at one Entry Path lives, or `None` if the path
    /// holds none.
    ///
    /// One Entry Path identifies at most one current Entry, so this is the
    /// whole answer rather than one of several (spec: EP-5). The location
    /// carries the Container and the Entry's extent inside it, which is what
    /// says which parcels of a Pack hold the Entry (spec: PK-16, PK-19).
    async fn entry_at(&self, path: &EntryPath) -> IndexResult<Option<EntryLocation>>;

    /// Every current Entry under a prefix, ordered by Entry Path bytes.
    ///
    /// `None` is the Library root and answers with all of it; `Some(prefix)` is
    /// the Entry at that path, if any, together with everything beneath it —
    /// the subtree a device maps a local root to (spec: EP-9).
    async fn entries_under(&self, prefix: Option<&EntryPath>) -> IndexResult<Vec<EntryLocation>>;

    /// Every current Entry from `from` on and before `before`, ordered by
    /// Entry Path bytes (spec: EP-3); `None` leaves that side open.
    ///
    /// The Entries of one range of an Index Snapshot piece, which a checkpoint
    /// cuts afresh where the range changed (spec: FM-16). The default reads
    /// every Entry and keeps those in the range; an adapter that keeps the
    /// Entries in path order reads the range alone.
    async fn entries_between(
        &self,
        from: Option<&EntryPath>,
        before: Option<&EntryPath>,
    ) -> IndexResult<Vec<EntryLocation>> {
        Ok(self
            .entries_under(None)
            .await?
            .into_iter()
            .filter(|entry| from.is_none_or(|from| entry.path() >= from))
            .filter(|entry| before.is_none_or(|before| entry.path() < before))
            .collect())
    }

    /// Every current Entry one Container holds, ordered by entry number.
    ///
    /// The Container's side of the catalog: what a reader holding its entry
    /// table asks to learn which of those Entries are current and at which
    /// path each stands now, since a rename changes the path and leaves the
    /// `(Container ID, entry number)` alone (spec: FM-9, FM-15). A Container
    /// that is not current holds none.
    async fn entries_in(&self, container_id: ContainerId) -> IndexResult<Vec<EntryLocation>>;

    /// The distinct current Containers holding any Entry under a prefix,
    /// ordered by Container ID.
    ///
    /// Distinct because Packs do not partition the Library's path order: those
    /// built by different `freeze` invocations may overlap and interleave, so
    /// one Container can hold several Entries under a prefix and one prefix can
    /// span many Containers (spec: PK-8). This is the set to read from to
    /// materialize that subtree, a parcel at a time or every parcel at once
    /// (spec: PK-16).
    async fn containers_under(
        &self,
        prefix: Option<&EntryPath>,
    ) -> IndexResult<Vec<ContainerSummary>>;

    /// The current Containers among `ids`, ordered by Container ID; an ID the
    /// catalog holds no current Container under is left out.
    ///
    /// What an operation that names its Containers asks — the Containers a
    /// commit removes (spec: CP-18), the ones a deletion touches (spec: PK-9),
    /// the kind of the one a changed file lives in (spec: PK-11) — answered by
    /// looking each one up rather than by reading the Library. Every current
    /// Container holds at least one Entry (spec: FM-10), so this is the part of
    /// [`containers_under(None)`](Self::containers_under) these IDs name,
    /// which is what the default reads and keeps; an adapter keeping the
    /// Containers by ID answers without.
    async fn containers_among(
        &self,
        ids: &BTreeSet<ContainerId>,
    ) -> IndexResult<Vec<ContainerSummary>> {
        Ok(self
            .containers_under(None)
            .await?
            .into_iter()
            .filter(|container| ids.contains(&container.id))
            .collect())
    }

    /// How many current Entries the catalog holds.
    ///
    /// Counted rather than read: what a catch-up reports of the catalog it
    /// moved, before and after (spec: CK-9). The default reads every Entry,
    /// which an adapter counting them answers without.
    async fn entry_count(&self) -> IndexResult<u64> {
        Ok(self.entries_under(None).await?.len() as u64)
    }

    /// Every current Container, ordered by Container ID.
    ///
    /// The same set as [`containers_under(None)`](Self::containers_under),
    /// since every current Container holds at least one Entry (spec: FM-10),
    /// which is what the default reads; an adapter keeping the Containers apart
    /// answers from them alone, at a cost that follows the Containers rather
    /// than the Entries they hold.
    async fn containers(&self) -> IndexResult<Vec<ContainerSummary>> {
        self.containers_under(None).await
    }

    /// What one folder holds, one level down — `None` is the Library root —
    /// with what each child folder's Entries at every depth come to
    /// (spec: EP-2, EP-3, EP-10).
    ///
    /// The default reads the whole subtree under the folder off
    /// [`entries_under`](Self::entries_under),
    /// [`present_under`](Self::present_under) and
    /// [`containers_under`](Self::containers_under), which an adapter keeping
    /// each folder's figures apart answers without (spec: LA-45). Either way
    /// the answer is the one [`derive_folder_contents`] gives.
    async fn folder_contents(&self, folder: Option<&EntryPath>) -> IndexResult<FolderContents> {
        derive_folder_contents(self, folder).await
    }

    /// What the whole Library comes to: its Entries, how many of them this
    /// device has, their sizes and newest `mtime`, and its current Containers.
    ///
    /// The default reads every Entry, every materialization record that says
    /// present and every Container, which an adapter keeping the figures apart
    /// answers without (spec: LA-45).
    async fn library_summary(&self) -> IndexResult<LibrarySummary> {
        derive_library_summary(self).await
    }

    /// Every folder of the Library, each named by its whole path, in EP-3
    /// order (spec: EP-2, EP-3).
    ///
    /// The default reads every Entry, which an adapter keeping the folders
    /// apart answers without (spec: LA-45).
    async fn folders(&self) -> IndexResult<Vec<EntryPath>> {
        derive_folders(self).await
    }

    /// The `most` books deposited last, the latest first, and of two
    /// deposited in the same second the one whose folder sorts first, the
    /// Library root before any (spec: LA-41).
    ///
    /// A book is a folder directly holding files, deposited when the latest
    /// of them was; the files directly under the root are one book, the
    /// root's, whose folder is `None`. The default reads every Entry
    /// ([`derive_recent_books`]); an adapter that stores each folder's newest
    /// deposit time reads only the rows it answers.
    async fn recent_books(&self, most: usize) -> IndexResult<Vec<DepositedBook>> {
        derive_recent_books(self, most).await
    }

    /// The nearest folder standing directly in `folder` — `None` is the
    /// Library root — on `side` of `bound`, in EP-3 order; the first or the
    /// last of them where there is no bound (spec: EP-2, EP-3).
    ///
    /// `bound` is a path standing directly in `folder`, whatever stands there
    /// or does not, and is on neither side. What a reader stepping back or
    /// reading on asks of each folder it passes, one child at a time, rather
    /// than the whole Library it steps through (spec: LA-32). The default
    /// reads the folder's children off [`folder_contents`](Self::folder_contents),
    /// which an adapter keeping the folders by their parent answers with one
    /// row (spec: LA-45).
    async fn folder_beside(
        &self,
        folder: Option<&EntryPath>,
        bound: Option<&EntryPath>,
        side: Side,
    ) -> IndexResult<Option<EntryPath>> {
        let folders = self.folder_contents(folder).await?.folders;
        Ok(side.nearest(folders.into_iter().map(|child| child.path), bound))
    }

    /// The nearest current Entry standing directly in `folder` — `None` is
    /// the Library root — on `side` of `bound`, in EP-3 order; the first or
    /// the last of them where there is no bound (spec: EP-2, EP-3).
    ///
    /// `bound` is as [`folder_beside`](Self::folder_beside) takes it. The
    /// default reads the folder's files off
    /// [`folder_contents`](Self::folder_contents), which an adapter keeping
    /// each Entry's folder beside it answers with one row.
    async fn entry_beside(
        &self,
        folder: Option<&EntryPath>,
        bound: Option<&EntryPath>,
        side: Side,
    ) -> IndexResult<Option<EntryPath>> {
        let files = self.folder_contents(folder).await?.files;
        Ok(side.nearest(
            files.into_iter().map(|file| file.location.path().clone()),
            bound,
        ))
    }

    /// Records where one part of the Library lives on this device, replacing
    /// any mapping already held for that prefix (spec: EP-9).
    ///
    /// The mapping is stored exactly as given,
    /// [`root_identity`](Mapping::root_identity) included — which makes this
    /// operation two things at once. A scan uses it to stamp a root it has just
    /// seen, and a device uses it to say "this root is what I meant" after a run
    /// reported the mapping unavailable: recording the mapping again with no
    /// identity clears the stored one, so the next scan stamps whatever is there
    /// and infers the deletions under it (spec: EP-12). That is the same
    /// operation that created the mapping, so re-confirming a root needs no
    /// separate surface — and it is the one gesture that remedies a root
    /// reported unavailable because the user genuinely emptied it while its
    /// filesystem identity moved in the same interval.
    async fn set_mapping(&self, mapping: Mapping) -> IndexResult<()>;

    /// Every mapping this device holds, ordered by prefix with the Library root
    /// first.
    async fn mappings(&self) -> IndexResult<Vec<Mapping>>;

    /// Records that this device now has the file at an Entry Path on disk,
    /// having uploaded or fetched it there, as a copy of the Entry the
    /// observation names (spec: EP-10).
    ///
    /// Whatever row stood at the path is replaced. The new one waits to follow
    /// its Entry where the catalog holds that Entry at another path
    /// ([`LocalEntry::relocate_to`]) — the file of an update a rebase carried
    /// over a rename — and waits for nothing where it holds it at this one.
    /// One recorded for an Entry the catalog no longer holds is kept only
    /// where no other Entry holds the path, as every record of such an Entry
    /// is.
    async fn mark_present(&self, observation: LocalObservation) -> IndexResult<()>;

    /// Records that a file this device had is gone.
    ///
    /// A path this device never materialized has nothing to mark, and the call
    /// changes nothing there rather than failing: absence is a fact about a
    /// file this device put in place, and an Entry it never held is outside its
    /// scope rather than deleted (spec: EP-10). The last observation is kept —
    /// it is what the file looked like when the device still had it — and only
    /// the state and the time of looking change.
    async fn mark_absent(&self, path: &EntryPath, at: DeviceTime) -> IndexResult<()>;

    /// Forgets this device's row for one Entry Path, so the path is outside its
    /// scope again (spec: EP-10, EP-15).
    ///
    /// What becomes of the row of a file whose Entry has left the Library once
    /// nothing of it is left on this device's disk either: the sync discarded
    /// it into the trash, or the person moved or removed it. Forgotten rather
    /// than marked [`Absent`](crate::device_state::LocalEntryState::Absent),
    /// because absence is a deletion this device witnessed of an Entry it
    /// materialized, and a fetch declines to put such an Entry back
    /// (spec: EP-11) — an Entry another device later adds at the same path is a
    /// different one, and this device has witnessed nothing about it.
    ///
    /// Forgetting a row that is not there succeeds, so an interrupted run's
    /// next pass simply forgets it again.
    async fn forget_local_entry(&self, path: &EntryPath) -> IndexResult<()>;

    /// What this device knows about the local file at one Entry Path, or `None`
    /// if it has never had one there.
    ///
    /// The distinction is the whole of EP-10: a row means this device
    /// materialized the Entry at some point, so its absence now is a deletion
    /// this device witnessed, while no row at all means the path was never in
    /// this device's scope. A scan asks this before deciding whether a missing
    /// file is news.
    async fn local_entry_at(&self, path: &EntryPath) -> IndexResult<Option<LocalEntry>>;

    /// The Entries this device has on disk under a prefix, ordered by Entry
    /// Path bytes.
    ///
    /// These are the only ones a scan may report as deleted locally, and the
    /// only ones it may select for `update` or `freeze` (spec: EP-10). A file
    /// waiting to follow a rename of its Entry elsewhere
    /// ([`LocalEntry::relocate_to`]) is not the Entry at its own path, and is
    /// not among them.
    async fn present_under(&self, prefix: Option<&EntryPath>) -> IndexResult<Vec<LocalEntry>>;

    /// The Entries this device has on disk outside the top-level folders
    /// `excluded` names, ordered by Entry Path bytes: what
    /// [`present_under(None)`](Self::present_under) names, less every path
    /// under one of them. A path at exactly one of them is not under it and is
    /// kept.
    ///
    /// The remainder a Library-root mapping represents once other mappings
    /// stand for those folders (spec: EP-9), which a scan reads its records off
    /// (spec: EP-10). The Entry at a top-level mapping's own prefix is part of
    /// it: the file standing at the top of the root-mapped folder under that
    /// name. The default reads every materialization record that says present
    /// and drops the excluded ones; an adapter able to skip a subtree overrides
    /// it.
    async fn present_outside(&self, excluded: &BTreeSet<&str>) -> IndexResult<Vec<LocalEntry>> {
        let mut present = self.present_under(None).await?;
        present.retain(|local| {
            let path = &local.observation.path;
            path.parent().is_none() || !excluded.contains(path.top_level())
        });
        Ok(present)
    }

    /// The Entries this device has on disk standing directly in `folder` —
    /// `None` is the Library root — ordered by Entry Path bytes: what
    /// [`present_under`](Self::present_under) names there, less everything in
    /// the folders below it.
    ///
    /// The files a scan of one folder looks for (spec: EP-10). The default
    /// reads the whole subtree and drops what lies deeper; an adapter able to
    /// stop at one level overrides it.
    async fn present_in(&self, folder: Option<&EntryPath>) -> IndexResult<Vec<LocalEntry>> {
        let mut present = self.present_under(folder).await?;
        present.retain(|local| local.observation.path.parent().as_ref() == folder);
        Ok(present)
    }

    /// Every current Entry under a prefix that this device does not have on
    /// disk, ordered by Entry Path bytes.
    ///
    /// [`entries_under`](Self::entries_under) less the paths
    /// [`present_under`](Self::present_under) names, read at once, so that a
    /// caller asking which Entries are not here reads the subtree a single time
    /// and both halves of the answer are of one moment of the catalog. An
    /// Entry whose file waits to follow a rename of it elsewhere
    /// ([`LocalEntry::relocate_to`]) is not had at its own path, and is among
    /// them.
    async fn entries_absent_under(
        &self,
        prefix: Option<&EntryPath>,
    ) -> IndexResult<Vec<EntryLocation>>;

    /// Whether any current Entry standing directly in `folder` — `None` is
    /// the Library root — is remote: one this device does not have on disk, by
    /// the same materialization record [`folder_contents`](Self::folder_contents)
    /// says it has one by (spec: EP-10).
    ///
    /// What a page opened from disk asks before anything is brought over
    /// around it: whether its folder is whole here. The first Entry not here
    /// is the whole answer, so an adapter stops there rather than reading the
    /// folder's files; the default reads them off
    /// [`folder_contents`](Self::folder_contents).
    async fn any_remote_in(&self, folder: Option<&EntryPath>) -> IndexResult<bool> {
        Ok(self
            .folder_contents(folder)
            .await?
            .files
            .iter()
            .any(|file| !file.present))
    }

    /// Every row whose file waits to follow its Entry to another path
    /// ([`LocalEntry::relocate_to`]), ordered by the path it stands at
    /// (spec: EP-10).
    ///
    /// What a run that relocates reads before it scans or places anything:
    /// absent rows among them, whose files are gone, as well as present ones.
    async fn awaiting_relocation(&self) -> IndexResult<Vec<LocalEntry>>;

    /// Re-keys this device's rows to the paths their files now stand at, all
    /// of them at once (spec: EP-10).
    ///
    /// Each `(from, to)` takes the row at `from` to `to`: the observation keeps
    /// what it said — the file a relocation renames keeps its length and modification
    /// time — and only its path changes, and the row then waits for whatever
    /// its Entry's current path still asks of it, nothing where the Entry
    /// stands at `to`. Every row a `from` names is taken out before any is put
    /// back, so two rows may exchange their paths, the way two files exchange
    /// theirs on disk. A row already at a `to` that no `from` takes out is
    /// replaced: the file the caller relocated is what stands there now. A
    /// `from` with no row is passed over, so an interrupted relocation is
    /// simply re-keyed again.
    ///
    /// Called only after the files have been relocated on disk: a record changes
    /// after its file, so an interruption between the two leaves the old
    /// record with the file at the new path, which the next run recognizes,
    /// and never a record pointing at a path with no file.
    async fn relocate_local_entries(&self, relocated: &[(EntryPath, EntryPath)])
        -> IndexResult<()>;

    /// The files this device has on disk at Entry Paths the Library no longer
    /// holds a current Entry for.
    ///
    /// Another device's commit can remove the Container an Entry lived in, and
    /// the local file stays where it is. The row survives the removal so that
    /// the file can be reported rather than silently left behind (spec: EP-10).
    /// A file waiting to follow a rename of its Entry is not one: its Entry has
    /// not left the Library (spec: FM-15).
    async fn present_without_entry(&self) -> IndexResult<Vec<LocalEntry>>;

    /// Records the pending row of a Container this device is about to spool, has
    /// spooled, or has uploaded before its batch committed, replacing any row
    /// already held for that Container.
    ///
    /// This is the local provenance that later makes cleaning the Container up
    /// possible at all, should the batch never commit (spec: OC-2, OC-3). The
    /// row's [`state`](PendingRow::state) says which of the three the
    /// Container is at, and the first of them is why the row is written before
    /// the spool file exists rather than after: the provenance has to cover the
    /// ciphertext from the moment there can be any.
    async fn record_pending_row(&self, pending: PendingRow) -> IndexResult<()>;

    /// Records that one Container's spool file is whole, moving its pending row
    /// from [`Spooling`](crate::device_state::SpoolState::Spooling) to
    /// [`Spooled`](crate::device_state::SpoolState::Spooled) (spec: OC-2). A
    /// row that is already `Spooled` keeps what it names, the object handle
    /// included.
    ///
    /// An update and not an upsert, for the reason
    /// [`mark_absent`](Self::mark_absent) is one: a Container with no row
    /// changes nothing rather than failing. The operation says that a row which
    /// exists names a whole file, and inventing one would record a spool the
    /// flow never announced.
    async fn mark_spooled(&self, container_id: ContainerId) -> IndexResult<()>;

    /// Records that a commit is about to send the Journal record naming these
    /// Containers into `slot`, marking each one's pending row
    /// [`commit_attempted`](PendingRow::commit_attempted) and recording `slot`
    /// against the batch of every row it marks (spec: OC-2, OC-3).
    ///
    /// All or nothing: either every named row is marked and the slot recorded
    /// or, on an error, none of it is. The rows of one batch are marked together
    /// because a later settle judges each row on its own, and a batch left
    /// half-marked would have it keep the marked rows as of unknown outcome
    /// while it discards the unmarked ones as never sent — although no create
    /// was sent for any of them. The slot is recorded in the same write because
    /// a marked row whose slot is missing could never be proven
    /// (spec: OC-3), and a slot recorded for rows left unmarked would say a
    /// create was about to be sent when none was.
    ///
    /// A slot already recorded for the batch is kept rather than recorded twice,
    /// and every other slot it holds stays: a batch that rebases (spec: CP-4)
    /// attempts one slot per attempt, and the proof needs every one of them.
    ///
    /// An update and not an upsert, for the reason
    /// [`mark_spooled`](Self::mark_spooled) is one: a Container with no row
    /// changes nothing rather than failing, and records no slot.
    async fn mark_commit_attempted(
        &self,
        container_ids: &[ContainerId],
        slot: &AttemptedSlot,
    ) -> IndexResult<()>;

    /// Every commit slot recorded against `batch`, ordered by generation and
    /// then by identifier (spec: OC-2, OC-3).
    ///
    /// Empty for a batch that never attempted a commit, and equally for one
    /// whose rows were marked before slots were recorded at all — which is the
    /// missing evidence OC-2 tells settlement to read as uncertain. What a batch
    /// recorded goes when the last of its pending rows does.
    async fn attempted_slots(&self, batch: &BatchId) -> IndexResult<Vec<AttemptedSlot>>;

    /// Drops the pending row for one Container, its batch having committed or
    /// been abandoned, and the slots its batch recorded with the batch's last
    /// row.
    ///
    /// Dropping one that is not there succeeds, so an interrupted cleanup is
    /// simply run again (spec: OC-8).
    async fn clear_pending_row(&self, container_id: ContainerId) -> IndexResult<()>;

    /// The pending row of every Container this device is about to spool, has
    /// spooled, or has uploaded whose batch has not committed, ordered by
    /// Container ID.
    ///
    /// The first of the three is why a row here is not evidence of a file: the
    /// row is written before the spool file it names exists, so one still
    /// [`Spooling`](crate::device_state::SpoolState::Spooling) can name a
    /// file that is half-written or that was never created at all (spec: OC-2).
    async fn pending_rows(&self) -> IndexResult<Vec<PendingRow>>;

    /// Records that this device holds one parcel of one Container, replacing
    /// any row already held for that parcel (spec: PK-21).
    ///
    /// Written before the parcel's file is created, the order a pending row
    /// keeps with its spool (spec: OC-2): the record has to cover the
    /// ciphertext from the moment there can be any, and a row whose file turns
    /// out short or missing is a parcel the fetch treats as not held.
    async fn hold_parcel(&self, parcel: HeldParcel) -> IndexResult<()>;

    /// Every parcel this device holds, ordered by Container ID and then by
    /// parcel index (spec: PK-21).
    async fn held_parcels(&self) -> IndexResult<Vec<HeldParcel>>;

    /// Every parcel of one Container this device holds, ordered by parcel
    /// index (spec: PK-21).
    ///
    /// The part of [`held_parcels`](Self::held_parcels) that names
    /// `container_id`, which is what the default reads and keeps; an adapter
    /// keeping the rows by Container answers without reading the others.
    async fn held_parcels_of(&self, container_id: ContainerId) -> IndexResult<Vec<HeldParcel>> {
        Ok(self
            .held_parcels()
            .await?
            .into_iter()
            .filter(|parcel| parcel.container_id == container_id)
            .collect())
    }

    /// Forgets the row of one kept parcel, the parcel having been let go, or
    /// shed as not held after all or as one that did not arrive whole.
    ///
    /// Forgetting one that is not there succeeds, so an interrupted letting go
    /// or shedding is simply run again (spec: OC-8, PK-21).
    async fn let_go_parcel(&self, container_id: ContainerId, index: u64) -> IndexResult<()>;

    /// Keeps, as this device's own, the envelope or key-lost marker each key
    /// table of `envelopes` maps a current Container to, beside the rows kept
    /// before — where the checkpoint this Index stands at names exactly the
    /// live Keyring segments and Master Key epoch `envelopes` was read under
    /// (spec: KL-3, KL-19, KL-20).
    ///
    /// Answers whether it kept them. Where the checkpoint names other live
    /// segments — another process caught the catalog up past them, or they are
    /// ones this catalog has not reached — or the Index stands at no committed
    /// state, nothing is written and the answer is `false`: the rows never name
    /// a segment the catalog does not stand on, which is what makes one a fetch
    /// may open a Container with. The check and the write are one atomic
    /// operation, so a catch-up landing between them cannot leave rows of
    /// segments the catalog has moved past.
    ///
    /// A row kept before survives where its Container is current and the
    /// segment it was taken from is live under the checkpoint's epoch; every
    /// other row is dropped in the same operation, so a Container no longer
    /// current loses its row, a replaced segment's rows go, and a Master Key
    /// rotation, which brings a new epoch, drops every one (spec: KL-10). An
    /// element for a Container the catalog does not hold is not kept.
    ///
    /// Device state: never in an Index Snapshot (spec: CK-7), and neither
    /// [`restore`](Self::restore) nor [`apply`](Self::apply) writes it.
    async fn keep_envelopes(&self, envelopes: CommittedEnvelopes) -> IndexResult<bool>;

    /// What this device keeps of the keys of `containers`, as
    /// [`keep_envelopes`](Self::keep_envelopes) last kept them (spec: KL-19).
    ///
    /// A Container it keeps nothing of is absent from the answer. Each row says
    /// which generation and epoch it was taken from, and only one taken from
    /// a live segment the checkpoint names opens a Container
    /// ([`KeptEnvelope::taken_at`]).
    async fn kept_envelopes(
        &self,
        containers: &BTreeSet<ContainerId>,
    ) -> IndexResult<BTreeMap<ContainerId, KeptEnvelope>>;

    /// How many current Containers this device keeps a row for, by the
    /// generation of the live Keyring segment each was taken from, under the
    /// epoch the checkpoint names (spec: KL-19, KL-20).
    ///
    /// What a commit weighs a segment's current elements by when it decides
    /// whether to merge or rebuild it. A row of a segment that is not live is
    /// not counted. Empty on an Index that stands at no committed state.
    async fn kept_envelope_counts(&self) -> IndexResult<BTreeMap<Generation, u64>>;

    /// The Keyring replicas this device read and verified, by replica name,
    /// with the digest Storage reported for each in the listing it was read
    /// through and the element count of its key table, as
    /// [`keep_verified_replicas`](Self::keep_verified_replicas) last kept them
    /// (spec: KL-11).
    ///
    /// Device state, like the kept envelopes: never in an Index Snapshot
    /// (spec: CK-7), and losing it costs a read of each replica and nothing
    /// else.
    async fn verified_replicas(&self) -> IndexResult<BTreeMap<String, VerifiedReplica>>;

    /// Keeps `replicas` as the Keyring replicas this device has verified, in
    /// place of every row kept before (spec: KL-11).
    ///
    /// What a commit's check of the live segments keeps once it has shown
    /// every replica present: the replicas it carried over unread and the
    /// ones it read, and none of a segment no longer live.
    async fn keep_verified_replicas(
        &self,
        replicas: BTreeMap<String, VerifiedReplica>,
    ) -> IndexResult<()>;

    /// The pieces of the latest Index Snapshot manifest this device wrote or
    /// adopted, as [`keep_pieces`](Self::keep_pieces) last kept them, and the
    /// ranges of them the catalog has changed in since (spec: FM-16).
    ///
    /// Every catalog write — [`restore`](Self::restore),
    /// [`apply`](Self::apply), and so [`refresh`](Self::refresh) — marks, in
    /// the same atomic operation, the range of the kept list each Entry Path
    /// it changed falls in ([`KeptPieceList::range_of`]): one it adds, removes,
    /// renames to or from, or whose Entry or Container a restore replaces with
    /// another. A refused write marks nothing.
    ///
    /// `None` where no list is kept — an Index that has not yet written or
    /// adopted a manifest, one upgraded from a layout that kept none, or one
    /// whose list held no piece — which is every range changed: there is no
    /// piece a checkpoint could list again.
    ///
    /// Device state: never in an Index Snapshot (spec: CK-7).
    async fn kept_pieces(&self) -> IndexResult<Option<KeptPieces>>;

    /// Keeps `list` as this device's piece list in place of the one kept
    /// before, and clears every mark of a changed range — where the checkpoint
    /// this Index stands at is the one `list` is of (spec: FM-16).
    ///
    /// What a checkpoint does once it has written the manifest of `list`, and
    /// a catch-up once it has adopted one. A list of no pieces keeps none,
    /// which is what a catch-up that adopted a whole Snapshot keeps: every
    /// range changed, since no piece of it is on Storage. Answers whether it
    /// kept it. Where the catalog stands at another head — another process
    /// carried it past the manifest's — or at none, nothing is written and the
    /// answer is `false`: the marks then still say what changed since the list
    /// kept before, and clearing them would lose the changes past the
    /// manifest. The check and the write are one atomic operation.
    ///
    /// Device state: never in an Index Snapshot (spec: CK-7).
    async fn keep_pieces(&self, list: KeptPieceList) -> IndexResult<bool>;

    /// Records a drop's choice to add its files to `folder` as a Pack, before
    /// any of them has landed, and answers with the reservation's identifier
    /// (spec: PK-17).
    ///
    /// The reservation names no path yet; each is added by
    /// [`extend_reservation`](Self::extend_reservation) before its file lands.
    /// Identifiers are drawn in the order reservations are made and never
    /// reused, so [`reservations`](Self::reservations) answers in that order.
    async fn reserve(&self, folder: Option<&EntryPath>) -> IndexResult<ReservationId>;

    /// Adds `path` to the reservation `id`, before the file the drop is
    /// writing there lands (spec: PK-17).
    ///
    /// An update and not an upsert, for the reason
    /// [`mark_spooled`](Self::mark_spooled) is one: a reservation that is no
    /// longer there changes nothing rather than failing, and none is made up
    /// for it.
    async fn extend_reservation(&self, id: ReservationId, path: &EntryPath) -> IndexResult<()>;

    /// Marks the reservation `id` received: its drop has stopped receiving,
    /// and the paths it names are the whole of what the drop brought
    /// (spec: PK-17).
    ///
    /// Until then the reservation is a drop in progress, which no freeze
    /// decides and a drop onto its folder may take over. An update and not an
    /// upsert, for the reason [`extend_reservation`](Self::extend_reservation)
    /// is one.
    async fn mark_received(&self, id: ReservationId) -> IndexResult<()>;

    /// Every reservation this device holds, in the order they were made
    /// (spec: PK-17).
    async fn reservations(&self) -> IndexResult<Vec<Reservation>>;

    /// Releases one reservation, its drop having been refused or its freeze
    /// having found none of its paths eligible any more (spec: PK-17).
    ///
    /// Releasing one that is not there succeeds, so an interrupted clean-up is
    /// simply run again (spec: OC-8). A reservation a commit packs goes with
    /// that commit's [`refresh`](Self::refresh) instead.
    async fn release_reservation(&self, id: ReservationId) -> IndexResult<()>;
}
