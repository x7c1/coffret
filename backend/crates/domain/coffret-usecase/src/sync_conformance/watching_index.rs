use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use coffret_model::{
    ContainerId, ContainerSummary, EntryLocation, EntryPath, IndexCheckpoint, JournalRecord,
    SnapshotContent,
};

use crate::committed_batch::CommittedBatch;
use crate::device_state::{
    AttemptedSlot, BatchId, DeviceTime, LocalEntry, LocalObservation, Mapping, PendingRow,
    SpoolState,
};
use crate::in_memory_fs::InMemoryFs;
use crate::index::Index;
use crate::index_error::{IndexError, IndexResult};

/// A catalog that holds every spool step to the ordering it promises, and can
/// stop one where the ordering matters most.
///
/// Two things no flow produces and no state planted afterwards could show. One is
/// the ordering itself: that the row naming a spool was written *before* the file
/// existed is a claim about a moment inside one call, so it is checked from
/// inside that call — every Spooling row is asserted against the disk as it
/// arrives, and those rows are counted so a case can say one was announced per
/// Container the run spooled. The other is the interruption that leaves a spool
/// file with a Spooling row over it, which is the one failure point where a
/// run leaves ciphertext on disk that no batch will ever name.
///
/// Everything else is passed straight through to the catalog the backend handed
/// the suite, which is the same catalog the run afterwards uses directly: what
/// the interrupted run wrote down really is what the next one finds.
///
/// The freeze suite borrows it rather than writing a second copy — the Pack spool
/// step has the same ordering to keep, and one account of what it means is
/// enough.
pub(crate) struct WatchingIndex<'a> {
    inner: &'a dyn Index,
    spool: &'a InMemoryFs,
    spooling: AtomicUsize,
    refuse_mark_spooled: bool,
}

impl<'a> WatchingIndex<'a> {
    /// Watches every spool announcement and lets the run finish.
    ///
    /// The spool travels with the catalog because the ordering is a claim about
    /// both: a row may only be written while the file it names is not there yet,
    /// which is a question for the spool the run is writing into.
    pub(crate) fn around(inner: &'a dyn Index, spool: &'a InMemoryFs) -> Self {
        Self {
            inner,
            spool,
            spooling: AtomicUsize::new(0),
            refuse_mark_spooled: false,
        }
    }

    /// The same, refusing to mark any spool `Spooled`.
    ///
    /// The run stops at the one point that leaves a spool file plus a row
    /// naming it, with the row still saying the file may be half-written.
    pub(crate) fn refusing_to_mark_spooled(inner: &'a dyn Index, spool: &'a InMemoryFs) -> Self {
        Self {
            inner,
            spool,
            spooling: AtomicUsize::new(0),
            refuse_mark_spooled: true,
        }
    }

    /// How many spools were announced before their files existed.
    pub(crate) fn spooling_rows(&self) -> usize {
        self.spooling.load(Ordering::Relaxed)
    }
}

/// What the refused marking reports.
///
/// A backend fault, which is the shape of this failure that says nothing is
/// wrong with the Container: the spool on disk is whole and the catalog's own
/// store is what would not write it down.
fn refused() -> IndexError {
    IndexError::Backend {
        operation: "marking a Container spooled",
        cause: std::sync::Arc::new(std::io::Error::other(
            "the catalog was interrupted before the spool was recorded as complete",
        )),
    }
}

#[async_trait]
impl Index for WatchingIndex<'_> {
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

    async fn entries_in(&self, container_id: ContainerId) -> IndexResult<Vec<EntryLocation>> {
        self.inner.entries_in(container_id).await
    }

    async fn containers_under(
        &self,
        prefix: Option<&EntryPath>,
    ) -> IndexResult<Vec<ContainerSummary>> {
        self.inner.containers_under(prefix).await
    }

    async fn containers_among(
        &self,
        ids: &BTreeSet<ContainerId>,
    ) -> IndexResult<Vec<ContainerSummary>> {
        self.inner.containers_among(ids).await
    }

    async fn containers(&self) -> IndexResult<Vec<ContainerSummary>> {
        self.inner.containers().await
    }

    async fn set_mapping(&self, mapping: Mapping) -> IndexResult<()> {
        self.inner.set_mapping(mapping).await
    }

    async fn mappings(&self) -> IndexResult<Vec<Mapping>> {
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

    /// Holds a Spooling row to the ordering the spool steps promise, then
    /// records it.
    ///
    /// A panic rather than a returned error: a row written after its file is not
    /// a failure the flow could report and recover from, it is the ordering
    /// invariant broken, and the case that drove the run is what has to fail.
    async fn record_pending_row(&self, pending: PendingRow) -> IndexResult<()> {
        if pending.state == SpoolState::Spooling {
            assert!(
                self.spool.content(&pending.spool_path).is_none(),
                "a Spooling row must be recorded before its spool file exists, \
                 and this one names a file that is already there",
            );
            self.spooling.fetch_add(1, Ordering::Relaxed);
        }
        self.inner.record_pending_row(pending).await
    }

    async fn mark_spooled(&self, container_id: ContainerId) -> IndexResult<()> {
        if self.refuse_mark_spooled {
            return Err(refused());
        }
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
