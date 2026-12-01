use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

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
use crate::index_error::IndexResult;

/// A catalog that shortens one local file the moment the Pack holding it is
/// announced.
///
/// The window the freeze's own guard is about is inside one call, which is why
/// nothing planted beforehand reaches it. A Pack's entry table is fixed by the
/// scan and written before the content streams (spec: FM-2, FM-5, FM-9), so a
/// file that stops being the file the scan measured has to stop being it
/// *after* the scan and *before* the read — and the pending row, which is
/// recorded before the first byte of the spool (spec: OC-2), is the one moment
/// inside that window a case can reach at all.
///
/// Truncation rather than a rewrite, because it is the shape of the accident the
/// guard exists for: a file still being written while the run reads it. It is
/// also the one that reaches the run's own length measurement, the detection
/// site with no format error in hand.
///
/// Everything else is passed straight through to the catalog the backend handed
/// the suite, so what the stopped run left behind really is what it wrote down.
pub(crate) struct TruncatingIndex<'a> {
    inner: &'a dyn Index,
    fs: &'a InMemoryFs,
    path: PathBuf,
    keep: u64,
    shortened: AtomicBool,
}

impl<'a> TruncatingIndex<'a> {
    /// Cuts one file of `fs` down to `keep` bytes as the first Pack is
    /// announced.
    pub(crate) fn shortening(
        inner: &'a dyn Index,
        fs: &'a InMemoryFs,
        path: &Path,
        keep: u64,
    ) -> Self {
        Self {
            inner,
            fs,
            path: path.to_path_buf(),
            keep,
            shortened: AtomicBool::new(false),
        }
    }
}

#[async_trait]
impl Index for TruncatingIndex<'_> {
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

    /// Shortens the file as the first Pack is announced, then records the row.
    ///
    /// A panic rather than a returned error: a case that could not arrange the
    /// change has not tested the guard, and saying so as an `IndexError` would
    /// let the run report something else entirely.
    async fn record_pending_row(&self, pending: PendingRow) -> IndexResult<()> {
        if pending.state == SpoolState::Spooling && !self.shortened.swap(true, Ordering::Relaxed) {
            let mut content = self
                .fs
                .content(&self.path)
                .expect("the case shortens a file it planted");
            content.truncate(self.keep as usize);
            self.fs.write_file(&self.path, &content);
        }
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
