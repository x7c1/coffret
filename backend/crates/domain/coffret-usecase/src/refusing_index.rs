use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};

use async_trait::async_trait;
use coffret_model::{
    ContainerId, ContainerSummary, EntryLocation, EntryPath, IndexCheckpoint, JournalRecord,
    SnapshotContent,
};

use crate::committed_batch::CommittedBatch;
use crate::device_state::{
    AttemptedSlot, BatchId, DeviceTime, LocalEntry, LocalObservation, Mapping, PendingRow,
};
use crate::in_memory_index::InMemoryIndex;
use crate::index::Index;
use crate::index_error::{IndexError, IndexResult};

/// A catalog that cannot say what this device maps, and answers everything
/// else honestly.
///
/// The one question every door onto the EP-9 translation asks first, and the
/// one a fetch asks straight after its catch-up — which is what makes it the
/// question to refuse: the catch-up itself goes through, so what a caller meets
/// is the catalog failing inside the fetch's own vocabulary rather than inside
/// the commit's (spec: EP-9, CK-9). A backend fault rather than anything about
/// a mapping, because that is the shape of a catalog that could not be used.
///
/// Refusing from the start, or from the moment a case says so. The second is
/// what a case over a Library that already holds Entries needs: the fixture
/// records its mappings and replays the Library through this very catalog, and
/// only then is the catalog taken away — so what the case meets is a device
/// whose catalog went bad under it, rather than one that never had one.
///
/// Or, made with [`refusing_containers`](Self::refusing_containers), a catalog
/// that cannot say which Containers are current, and answers everything else
/// honestly: the one question keeping a listing asks, which a catch-up's replay
/// never does — so what a case meets is the catalog brought up to the head and
/// then refusing what is only ever a cache's bookkeeping.
pub struct RefusingIndex {
    inner: InMemoryIndex,
    refusing: AtomicBool,
    question: Question,
}

/// Which question the catalog refuses.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Question {
    /// [`Index::mappings`].
    Mappings,
    /// [`Index::containers_under`], and the narrower reads of the same
    /// Containers, [`Index::containers_among`] and [`Index::containers`].
    Containers,
}

impl RefusingIndex {
    /// An empty catalog that refuses to list its mappings.
    pub fn new() -> Self {
        Self {
            inner: InMemoryIndex::new(),
            refusing: AtomicBool::new(true),
            question: Question::Mappings,
        }
    }

    /// `inner`, answering honestly until [`refuse`](Self::refuse) is called.
    pub fn around(inner: InMemoryIndex) -> Self {
        Self {
            inner,
            refusing: AtomicBool::new(false),
            question: Question::Mappings,
        }
    }

    /// An empty catalog that refuses, from the start, to say which Containers
    /// are current.
    pub fn refusing_containers() -> Self {
        Self {
            inner: InMemoryIndex::new(),
            refusing: AtomicBool::new(true),
            question: Question::Containers,
        }
    }

    /// Whether the catalog refuses `question` now.
    fn refuses(&self, question: Question) -> bool {
        self.question == question && self.refusing.load(Ordering::SeqCst)
    }

    /// Refuses its question from now on.
    pub fn refuse(&self) {
        self.refusing.store(true, Ordering::SeqCst);
    }
}

impl Default for RefusingIndex {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Index for RefusingIndex {
    async fn own_pending_rows(&self) -> IndexResult<crate::PendingRowsGuard> {
        self.inner.own_pending_rows().await
    }

    async fn restore(&self, snapshot: SnapshotContent) -> IndexResult<()> {
        self.inner.restore(snapshot).await
    }

    async fn apply(&self, record: JournalRecord) -> IndexResult<()> {
        self.inner.apply(record).await
    }

    async fn refresh(&self, batch: CommittedBatch) -> IndexResult<()> {
        self.inner.refresh(batch).await
    }

    async fn complete_applied(&self, batch: CommittedBatch) -> IndexResult<()> {
        self.inner.complete_applied(batch).await
    }

    async fn snapshot(&self) -> IndexResult<SnapshotContent> {
        self.inner.snapshot().await
    }

    async fn checkpoint(&self) -> IndexResult<Option<IndexCheckpoint>> {
        self.inner.checkpoint().await
    }

    async fn entry_at(&self, path: &EntryPath) -> IndexResult<Option<EntryLocation>> {
        self.inner.entry_at(path).await
    }

    async fn entries_under(&self, prefix: Option<&EntryPath>) -> IndexResult<Vec<EntryLocation>> {
        self.inner.entries_under(prefix).await
    }

    async fn entries_between(
        &self,
        from: Option<&EntryPath>,
        before: Option<&EntryPath>,
    ) -> IndexResult<Vec<EntryLocation>> {
        self.inner.entries_between(from, before).await
    }

    async fn entry_count(&self) -> IndexResult<u64> {
        self.inner.entry_count().await
    }

    async fn recent_books(&self, most: usize) -> IndexResult<Vec<crate::filter::DepositedBook>> {
        self.inner.recent_books(most).await
    }

    async fn entries_in(&self, container_id: ContainerId) -> IndexResult<Vec<EntryLocation>> {
        self.inner.entries_in(container_id).await
    }

    async fn containers_under(
        &self,
        prefix: Option<&EntryPath>,
    ) -> IndexResult<Vec<ContainerSummary>> {
        if self.refuses(Question::Containers) {
            return Err(refused("reading the current Containers"));
        }
        self.inner.containers_under(prefix).await
    }

    async fn containers_among(
        &self,
        ids: &BTreeSet<ContainerId>,
    ) -> IndexResult<Vec<ContainerSummary>> {
        if self.refuses(Question::Containers) {
            return Err(refused("reading the current Containers"));
        }
        self.inner.containers_among(ids).await
    }

    async fn containers(&self) -> IndexResult<Vec<ContainerSummary>> {
        if self.refuses(Question::Containers) {
            return Err(refused("reading the current Containers"));
        }
        self.inner.containers().await
    }

    async fn set_mapping(&self, mapping: Mapping) -> IndexResult<()> {
        self.inner.set_mapping(mapping).await
    }

    async fn mappings(&self) -> IndexResult<Vec<Mapping>> {
        if self.refuses(Question::Mappings) {
            return Err(refused("reading the mappings"));
        }
        self.inner.mappings().await
    }

    async fn mark_present(&self, observation: LocalObservation) -> IndexResult<()> {
        self.inner.mark_present(observation).await
    }

    async fn mark_absent(&self, path: &EntryPath, at: DeviceTime) -> IndexResult<()> {
        self.inner.mark_absent(path, at).await
    }

    async fn forget_local_entry(&self, path: &EntryPath) -> IndexResult<()> {
        self.inner.forget_local_entry(path).await
    }

    async fn local_entry_at(&self, path: &EntryPath) -> IndexResult<Option<LocalEntry>> {
        self.inner.local_entry_at(path).await
    }

    async fn present_under(&self, prefix: Option<&EntryPath>) -> IndexResult<Vec<LocalEntry>> {
        self.inner.present_under(prefix).await
    }

    async fn present_outside(&self, excluded: &BTreeSet<&str>) -> IndexResult<Vec<LocalEntry>> {
        self.inner.present_outside(excluded).await
    }

    async fn present_in(&self, folder: Option<&EntryPath>) -> IndexResult<Vec<LocalEntry>> {
        self.inner.present_in(folder).await
    }

    async fn entries_absent_under(
        &self,
        prefix: Option<&EntryPath>,
    ) -> IndexResult<Vec<EntryLocation>> {
        self.inner.entries_absent_under(prefix).await
    }

    async fn present_without_entry(&self) -> IndexResult<Vec<LocalEntry>> {
        self.inner.present_without_entry().await
    }

    async fn awaiting_relocation(&self) -> IndexResult<Vec<LocalEntry>> {
        self.inner.awaiting_relocation().await
    }

    async fn relocate_local_entries(
        &self,
        relocated: &[(EntryPath, EntryPath)],
    ) -> IndexResult<()> {
        self.inner.relocate_local_entries(relocated).await
    }

    async fn record_pending_row(&self, pending: PendingRow) -> IndexResult<()> {
        self.inner.record_pending_row(pending).await
    }

    async fn mark_spooled(&self, container_id: ContainerId) -> IndexResult<()> {
        self.inner.mark_spooled(container_id).await
    }

    async fn mark_commit_attempted(
        &self,
        container_ids: &[ContainerId],
        slot: &AttemptedSlot,
    ) -> IndexResult<()> {
        self.inner.mark_commit_attempted(container_ids, slot).await
    }

    async fn attempted_slots(&self, batch: &BatchId) -> IndexResult<Vec<AttemptedSlot>> {
        self.inner.attempted_slots(batch).await
    }

    async fn clear_pending_row(&self, container_id: ContainerId) -> IndexResult<()> {
        self.inner.clear_pending_row(container_id).await
    }

    async fn pending_rows(&self) -> IndexResult<Vec<PendingRow>> {
        self.inner.pending_rows().await
    }

    async fn keep_envelopes(
        &self,
        envelopes: crate::device_state::CommittedEnvelopes,
    ) -> IndexResult<bool> {
        self.inner.keep_envelopes(envelopes).await
    }

    async fn kept_envelopes(
        &self,
        containers: &BTreeSet<ContainerId>,
    ) -> IndexResult<std::collections::BTreeMap<ContainerId, crate::device_state::KeptEnvelope>>
    {
        self.inner.kept_envelopes(containers).await
    }

    async fn kept_envelope_counts(
        &self,
    ) -> IndexResult<std::collections::BTreeMap<coffret_model::Generation, u64>> {
        self.inner.kept_envelope_counts().await
    }

    async fn verified_replicas(
        &self,
    ) -> IndexResult<std::collections::BTreeMap<String, crate::device_state::VerifiedReplica>> {
        self.inner.verified_replicas().await
    }

    async fn keep_verified_replicas(
        &self,
        replicas: std::collections::BTreeMap<String, crate::device_state::VerifiedReplica>,
    ) -> IndexResult<()> {
        self.inner.keep_verified_replicas(replicas).await
    }

    async fn kept_pieces(&self) -> IndexResult<Option<crate::device_state::KeptPieces>> {
        self.inner.kept_pieces().await
    }

    async fn keep_pieces(&self, list: crate::device_state::KeptPieceList) -> IndexResult<bool> {
        self.inner.keep_pieces(list).await
    }

    async fn hold_parcel(&self, parcel: crate::device_state::HeldParcel) -> IndexResult<()> {
        self.inner.hold_parcel(parcel).await
    }

    async fn held_parcels(&self) -> IndexResult<Vec<crate::device_state::HeldParcel>> {
        self.inner.held_parcels().await
    }

    async fn held_parcels_of(
        &self,
        container_id: ContainerId,
    ) -> IndexResult<Vec<crate::device_state::HeldParcel>> {
        self.inner.held_parcels_of(container_id).await
    }

    async fn let_go_parcel(&self, container_id: ContainerId, index: u64) -> IndexResult<()> {
        self.inner.let_go_parcel(container_id, index).await
    }

    async fn reserve(
        &self,
        folder: Option<&EntryPath>,
    ) -> IndexResult<crate::device_state::ReservationId> {
        self.inner.reserve(folder).await
    }

    async fn extend_reservation(
        &self,
        id: crate::device_state::ReservationId,
        path: &EntryPath,
    ) -> IndexResult<()> {
        self.inner.extend_reservation(id, path).await
    }

    async fn mark_received(&self, id: crate::device_state::ReservationId) -> IndexResult<()> {
        self.inner.mark_received(id).await
    }

    async fn reservations(&self) -> IndexResult<Vec<crate::device_state::Reservation>> {
        self.inner.reservations().await
    }

    async fn release_reservation(&self, id: crate::device_state::ReservationId) -> IndexResult<()> {
        self.inner.release_reservation(id).await
    }
}

/// What a refused question reports: a backend fault, which is the shape of a
/// catalog that could not be used.
fn refused(operation: &'static str) -> IndexError {
    IndexError::Backend {
        operation,
        cause: std::sync::Arc::new(std::io::Error::other(
            "the catalog's file went away under the process",
        )),
    }
}
