use std::sync::Mutex;

use async_trait::async_trait;
use coffret_model::{
    ContainerId, ContainerSummary, EntryLocation, EntryPath, IndexCheckpoint, JournalRecord,
    LibraryName, SnapshotContent,
};

use crate::committed_batch::CommittedBatch;
use crate::device_state::{
    AttemptedSlot, BatchId, DeviceTime, LocalEntry, LocalObservation, Mapping, PendingRow,
    Reservation, ReservationId,
};
use crate::index::Index;
use crate::index_error::IndexResult;

mod state;
use state::State;

/// An [`Index`] kept in memory, for the contract suite and for cases that need
/// a catalog without a file.
///
/// It is the reference reading of the port: every operation is what the trait's
/// documentation says and nothing more, so a case that fails against an adapter
/// but passes here is the adapter's disagreement rather than the case's.
///
/// A whole operation is applied to a copy of the state and installed at the
/// end, so a rejected replay leaves the catalog as it was — the atomicity the
/// port promises, without a transaction to get it from.
#[derive(Debug, Default)]
pub struct InMemoryIndex {
    state: Mutex<State>,
    pending_owner: std::sync::Arc<tokio::sync::Mutex<()>>,
}

impl InMemoryIndex {
    /// A catalog standing at no committed Library state.
    pub fn new() -> Self {
        Self::default()
    }

    /// Runs `change` against a copy and installs it only if it succeeded.
    fn write<T>(&self, change: impl FnOnce(&mut State) -> IndexResult<T>) -> IndexResult<T> {
        let mut state = self.locked();
        let mut draft = state.clone();
        let outcome = change(&mut draft)?;
        *state = draft;
        Ok(outcome)
    }

    fn locked(&self) -> std::sync::MutexGuard<'_, State> {
        // A caller that panicked mid-operation left the copy uninstalled, so
        // what is behind the lock is still a whole state.
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[async_trait]
impl Index for InMemoryIndex {
    async fn own_pending_rows(&self) -> IndexResult<crate::PendingRowsGuard> {
        self.pending_owner
            .clone()
            .try_lock_owned()
            .map(crate::PendingRowsGuard::holding)
            .map_err(|cause| crate::IndexError::PendingRowsBusy {
                cause: std::sync::Arc::new(cause),
            })
    }

    async fn restore(&self, snapshot: SnapshotContent) -> IndexResult<()> {
        self.write(|state| state.restore(snapshot))
    }

    async fn apply(&self, record: JournalRecord) -> IndexResult<()> {
        self.write(|state| state.apply(record))
    }

    async fn refresh(&self, batch: CommittedBatch) -> IndexResult<()> {
        self.write(|state| state.refresh(batch))
    }

    async fn complete_applied(&self, batch: CommittedBatch) -> IndexResult<()> {
        self.write(|state| {
            state.complete_applied(batch);
            Ok(())
        })
    }

    async fn snapshot(&self) -> IndexResult<SnapshotContent> {
        self.locked().snapshot()
    }

    async fn checkpoint(&self) -> IndexResult<Option<IndexCheckpoint>> {
        Ok(self.locked().checkpoint())
    }

    async fn library_name(&self) -> IndexResult<Option<LibraryName>> {
        Ok(self.locked().library_name())
    }

    async fn entry_at(&self, path: &EntryPath) -> IndexResult<Option<EntryLocation>> {
        Ok(self.locked().entry_at(path))
    }

    async fn entries_under(&self, prefix: Option<&EntryPath>) -> IndexResult<Vec<EntryLocation>> {
        Ok(self.locked().entries_under(prefix))
    }

    async fn entries_in(&self, container_id: ContainerId) -> IndexResult<Vec<EntryLocation>> {
        Ok(self.locked().entries_in(container_id))
    }

    async fn containers_under(
        &self,
        prefix: Option<&EntryPath>,
    ) -> IndexResult<Vec<ContainerSummary>> {
        Ok(self.locked().containers_under(prefix))
    }

    async fn set_mapping(&self, mapping: Mapping) -> IndexResult<()> {
        self.locked().set_mapping(mapping);
        Ok(())
    }

    async fn mappings(&self) -> IndexResult<Vec<Mapping>> {
        Ok(self.locked().mappings().cloned().collect())
    }

    async fn mark_present(&self, observation: LocalObservation) -> IndexResult<()> {
        self.locked().mark_present(observation);
        Ok(())
    }

    async fn mark_absent(&self, path: &EntryPath, at: DeviceTime) -> IndexResult<()> {
        self.locked().mark_absent(path, at);
        Ok(())
    }

    async fn forget_local_entry(&self, path: &EntryPath) -> IndexResult<()> {
        self.locked().forget_local_entry(path);
        Ok(())
    }

    async fn local_entry_at(&self, path: &EntryPath) -> IndexResult<Option<LocalEntry>> {
        Ok(self.locked().local_entry_at(path))
    }

    async fn present_under(&self, prefix: Option<&EntryPath>) -> IndexResult<Vec<LocalEntry>> {
        Ok(self.locked().present_under(prefix))
    }

    async fn entries_absent_under(
        &self,
        prefix: Option<&EntryPath>,
    ) -> IndexResult<Vec<EntryLocation>> {
        Ok(self.locked().entries_absent_under(prefix))
    }

    async fn awaiting_relocation(&self) -> IndexResult<Vec<LocalEntry>> {
        Ok(self.locked().awaiting_relocation())
    }

    async fn relocate_local_entries(
        &self,
        relocated: &[(EntryPath, EntryPath)],
    ) -> IndexResult<()> {
        self.locked().relocate_local_entries(relocated);
        Ok(())
    }

    async fn present_without_entry(&self) -> IndexResult<Vec<LocalEntry>> {
        Ok(self.locked().present_without_entry())
    }

    async fn record_pending_row(&self, pending: PendingRow) -> IndexResult<()> {
        self.locked().record_pending_row(pending);
        Ok(())
    }

    async fn mark_spooled(&self, container_id: ContainerId) -> IndexResult<()> {
        self.locked().mark_spooled(container_id);
        Ok(())
    }

    async fn mark_commit_attempted(
        &self,
        container_ids: &[ContainerId],
        slot: &AttemptedSlot,
    ) -> IndexResult<()> {
        self.locked().mark_commit_attempted(container_ids, slot);
        Ok(())
    }

    async fn attempted_slots(&self, batch: &BatchId) -> IndexResult<Vec<AttemptedSlot>> {
        Ok(self.locked().attempted_slots(batch))
    }

    async fn clear_pending_row(&self, container_id: ContainerId) -> IndexResult<()> {
        self.locked().clear_pending_row(container_id);
        Ok(())
    }

    async fn pending_rows(&self) -> IndexResult<Vec<PendingRow>> {
        Ok(self.locked().pending_rows())
    }

    async fn keep_envelopes(
        &self,
        envelopes: crate::device_state::CommittedEnvelopes,
    ) -> IndexResult<bool> {
        Ok(self.locked().keep_envelopes(envelopes))
    }

    async fn kept_envelopes(
        &self,
        containers: &std::collections::BTreeSet<ContainerId>,
    ) -> IndexResult<std::collections::BTreeMap<ContainerId, crate::device_state::KeptEnvelope>>
    {
        Ok(self.locked().kept_envelopes(containers))
    }

    async fn kept_envelope_counts(
        &self,
    ) -> IndexResult<std::collections::BTreeMap<coffret_model::Generation, u64>> {
        Ok(self.locked().kept_envelope_counts())
    }

    async fn verified_replicas(
        &self,
    ) -> IndexResult<std::collections::BTreeMap<String, crate::device_state::VerifiedReplica>> {
        Ok(self.locked().verified_replicas())
    }

    async fn keep_verified_replicas(
        &self,
        replicas: std::collections::BTreeMap<String, crate::device_state::VerifiedReplica>,
    ) -> IndexResult<()> {
        self.locked().keep_verified_replicas(replicas);
        Ok(())
    }

    async fn kept_pieces(&self) -> IndexResult<Option<crate::device_state::KeptPieces>> {
        Ok(self.locked().kept_pieces())
    }

    async fn keep_pieces(&self, list: crate::device_state::KeptPieceList) -> IndexResult<bool> {
        Ok(self.locked().keep_pieces(list))
    }

    async fn hold_parcel(&self, parcel: crate::device_state::HeldParcel) -> IndexResult<()> {
        self.locked().hold_parcel(parcel);
        Ok(())
    }

    async fn held_parcels(&self) -> IndexResult<Vec<crate::device_state::HeldParcel>> {
        Ok(self.locked().held_parcels())
    }

    async fn let_go_parcel(&self, container_id: ContainerId, index: u64) -> IndexResult<()> {
        self.locked().let_go_parcel(container_id, index);
        Ok(())
    }

    async fn reserve(&self, folder: Option<&EntryPath>) -> IndexResult<ReservationId> {
        Ok(self.locked().reserve(folder))
    }

    async fn extend_reservation(&self, id: ReservationId, path: &EntryPath) -> IndexResult<()> {
        self.locked().extend_reservation(id, path);
        Ok(())
    }

    async fn mark_received(&self, id: ReservationId) -> IndexResult<()> {
        self.locked().mark_received(id);
        Ok(())
    }

    async fn reservations(&self) -> IndexResult<Vec<Reservation>> {
        Ok(self.locked().reservations())
    }

    async fn release_reservation(&self, id: ReservationId) -> IndexResult<()> {
        self.locked().release_reservation(id);
        Ok(())
    }
}
