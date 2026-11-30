use std::collections::BTreeSet;
use std::sync::Mutex;

use async_trait::async_trait;
use coffret_model::{
    ContainerId, ContainerSummary, EntryLocation, EntryPath, Generation, IndexCheckpoint,
    JournalRecord, SnapshotContent,
};

use crate::committed_batch::CommittedBatch;
use crate::device_state::{
    AttemptedSlot, BatchId, DeviceTime, LocalEntry, LocalObservation, Mapping, PendingRow,
};
use crate::index::Index;
use crate::index_error::{IndexError, IndexResult};

/// A catalog with a second replayer standing over it, wrapped around the real
/// one.
///
/// The situation it puts a catch-up in is the ordinary arrangement rather than a
/// fault: one catalog file, two processes holding the Library open — a server
/// answering a browser while a `sync` runs in a terminal — each having listed
/// the Journal from its own reading of the checkpoint, so both replay the same
/// records. It cannot be reached by driving the flow twice, because whether the
/// two overlap at all depends on the runtime and on how fast Storage answers.
/// Here the overlap is put exactly where the rule is: the rival lands its
/// records *inside* the call in which this catalog is asked to apply the first
/// of them, so the refusal happens on every backend rather than on the slow
/// ones.
///
/// Everything else is passed straight through to the catalog the backend handed
/// the suite, which is the same catalog the case afterwards reads: what the
/// contended replay left behind really is what a device would find.
pub(super) struct RivalIndex<'a> {
    inner: &'a dyn Index,
    /// The records the rival replays, the moment this catalog is asked for the
    /// first of them. Emptied once, so the rival replays once.
    ahead: Mutex<Vec<JournalRecord>>,
    /// The record whose replay is refused without the catalog moving at all.
    unexplained_at: Option<Generation>,
    /// Whether the rival replays a committer's own record the moment it asks
    /// to refresh with it.
    ahead_of_refresh: bool,
}

impl<'a> RivalIndex<'a> {
    /// A rival that replays `ahead` — which must be in generation order — as
    /// soon as this catalog reaches the first of them.
    ///
    /// The rival's records land through the same catalog, so what the wrapped
    /// call then meets is the port's own refusal over a checkpoint that has
    /// genuinely moved, and not a refusal this fixture invented.
    pub(super) fn racing(inner: &'a dyn Index, ahead: Vec<JournalRecord>) -> Self {
        Self {
            inner,
            ahead: Mutex::new(ahead),
            unexplained_at: None,
            ahead_of_refresh: false,
        }
    }

    /// A catalog that refuses one record the way a duplicate reads, while
    /// standing exactly where it did.
    ///
    /// The other half of the rule: the refusal looks like the one a rival
    /// produces and nothing has happened to explain it, so it is a Library state
    /// no commit could have produced (spec: EP-5) and the catch-up owes the
    /// caller the refusal rather than a convergence.
    pub(super) fn refusing_without_moving(inner: &'a dyn Index, at: Generation) -> Self {
        Self {
            inner,
            ahead: Mutex::new(Vec::new()),
            unexplained_at: Some(at),
            ahead_of_refresh: false,
        }
    }

    /// A rival that replays the committer's own record just before the
    /// committer refreshes with it.
    ///
    /// The window is the one between the create of the record and the
    /// refresh, where a second process over the catalog file — a server
    /// catching up for a browser — can find the new head first. The refresh
    /// then meets the port's own refusal over a checkpoint that has genuinely
    /// moved (spec: CK-9).
    pub(super) fn replaying_before_refresh(inner: &'a dyn Index) -> Self {
        Self {
            inner,
            ahead: Mutex::new(Vec::new()),
            unexplained_at: None,
            ahead_of_refresh: true,
        }
    }

    /// The rival's records, if this is the call it gets in ahead of.
    fn ahead_of(&self, generation: Generation) -> Vec<JournalRecord> {
        let mut held = self
            .ahead
            .lock()
            .expect("the rival's records are only ever taken, never left poisoned");
        match held.first() {
            Some(first) if first.generation() == generation => std::mem::take(&mut held),
            _ => Vec::new(),
        }
    }
}

/// What a record already in the catalog collides on, as the catalog would say
/// it (spec: EP-5).
fn duplicate(record: &JournalRecord) -> IndexError {
    let path = record
        .additions()
        .first()
        .and_then(|addition| addition.entries().first())
        .map(|entry| entry.path.clone())
        .expect("a case that refuses a record gives it an Entry to collide on");

    IndexError::DuplicatePath { path }
}

#[async_trait]
impl Index for RivalIndex<'_> {
    async fn own_pending_rows(&self) -> IndexResult<crate::PendingRowsGuard> {
        self.inner.own_pending_rows().await
    }

    async fn restore(&self, snapshot: SnapshotContent) -> IndexResult<()> {
        self.inner.restore(snapshot).await
    }

    async fn apply(&self, record: JournalRecord) -> IndexResult<()> {
        if self.unexplained_at == Some(record.generation()) {
            return Err(duplicate(&record));
        }
        for rival in self.ahead_of(record.generation()) {
            self.inner
                .apply(rival)
                .await
                .expect("the rival replays records this catalog has not seen");
        }
        self.inner.apply(record).await
    }

    async fn refresh(&self, batch: CommittedBatch) -> IndexResult<()> {
        if self.ahead_of_refresh {
            self.inner
                .apply(batch.record.clone())
                .await
                .expect("the rival replays a record this catalog has not seen");
        }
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
