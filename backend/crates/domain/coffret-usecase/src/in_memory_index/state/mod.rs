use std::collections::{BTreeMap, BTreeSet};

use coffret_model::{
    ContainerId, ContainerSummary, ControlObjectName, EntryLocation, EntryPath, Generation,
    IndexCheckpoint, LibraryName, SnapshotContent,
};

use crate::device_state::{
    AttemptedSlot, BatchId, CommittedEnvelopes, DeviceTime, HeldParcel, KeptEnvelope,
    KeptPieceList, KeptPieces, LocalEntry, LocalEntryState, LocalObservation, Mapping, PendingRow,
    Reservation, ReservationId, SpoolState, VerifiedReplica,
};
use crate::index_error::{IndexError, IndexResult};

mod apply;

// Keeping each row's Entry identity current as the catalog changes.
mod identity;

mod restore;

/// Everything one in-memory Index holds.
///
/// The maps are ordered, which is what makes the canonical order the port
/// promises fall out of iteration rather than out of a sort: `ContainerId`
/// orders by its bytes and `EntryPath` by the canonical UTF-8 of the path
/// (spec: EP-3).
#[derive(Debug, Default, Clone)]
pub(super) struct State {
    // Library-wide: exactly what an Index Snapshot carries (spec: CK-7).
    checkpoint: Option<IndexCheckpoint>,
    adopted_from: Option<ControlObjectName>,
    containers: BTreeMap<ContainerId, ContainerSummary>,
    entries: BTreeMap<EntryPath, EntryLocation>,
    library_name: Option<LibraryName>,

    // Device-local: never uploaded, and touched by the operations above only
    // in what each materialization record says about the Entry it names
    // (spec: FM-15, EP-10).
    // Keyed by prefix, and holding the whole mapping: one per prefix is what the
    // port promises (spec: EP-9), and the local root is no longer the only thing
    // a mapping carries (spec: EP-12).
    mappings: BTreeMap<Option<EntryPath>, Mapping>,
    local_entries: BTreeMap<EntryPath, LocalEntry>,
    pending_rows: BTreeMap<ContainerId, PendingRow>,
    /// The commit slots each batch with pending rows attempted (spec: OC-2),
    /// ordered the way the port answers for them.
    attempted_slots: BTreeMap<BatchId, BTreeSet<AttemptedSlot>>,
    /// The parcels this device holds, keyed and so ordered the way the port
    /// answers for them (spec: PK-21).
    held_parcels: BTreeMap<(ContainerId, u64), HeldParcel>,
    /// What this device keeps of each current Container's key, as the last
    /// committed Keyring generation it kept left it (spec: KL-19).
    envelopes: BTreeMap<ContainerId, KeptEnvelope>,
    /// The Keyring replicas this device read and verified, by name
    /// (spec: KL-11).
    verified_replicas: BTreeMap<String, VerifiedReplica>,
    /// The pieces of the latest Index Snapshot manifest this device wrote or
    /// adopted, never a list of none (spec: FM-16).
    pieces: Option<KeptPieceList>,
    /// The first path of each kept piece whose range the catalog has changed
    /// in since the list was kept (spec: FM-16).
    changed_pieces: BTreeSet<EntryPath>,
    /// The drops waiting for their Pack, keyed and so ordered by the
    /// identifier each was drawn (spec: PK-17).
    reservations: BTreeMap<ReservationId, Reservation>,
    /// The identifier the next reservation is drawn, which only grows: one is
    /// never drawn twice, a released one's included.
    next_reservation: u64,
}

impl State {
    /// The Library-wide half, in the canonical order the maps already hold it
    /// in (spec: CK-8, EP-3).
    pub(super) fn snapshot(&self) -> IndexResult<SnapshotContent> {
        let checkpoint = self.checkpoint.clone().ok_or(IndexError::NoCheckpoint)?;
        // The maps iterate in the canonical order already, so this is the one
        // construction that has nothing to sort — but it is still built through
        // the constructor, which is what says the content holds together.
        SnapshotContent::new(
            checkpoint,
            self.adopted_from.clone(),
            self.containers.values().cloned().collect(),
            self.entries.values().cloned().collect(),
        )
        .map(|content| content.with_library_name(self.library_name.clone()))
        .map_err(|cause| IndexError::UnreadableCatalog {
            operation: "reading the Library-wide state",
            cause: std::sync::Arc::new(cause),
        })
    }

    pub(super) fn checkpoint(&self) -> Option<IndexCheckpoint> {
        self.checkpoint.clone()
    }

    pub(super) fn library_name(&self) -> Option<LibraryName> {
        self.library_name.clone()
    }

    pub(super) fn entry_at(&self, path: &EntryPath) -> Option<EntryLocation> {
        self.entries.get(path).cloned()
    }

    pub(super) fn entries_under(&self, prefix: Option<&EntryPath>) -> Vec<EntryLocation> {
        self.entries
            .values()
            .filter(|entry| is_under(entry.path(), prefix))
            .cloned()
            .collect()
    }

    pub(super) fn entries_in(&self, container_id: ContainerId) -> Vec<EntryLocation> {
        let mut held: Vec<EntryLocation> = self
            .entries
            .values()
            .filter(|entry| entry.container_id == container_id)
            .cloned()
            .collect();
        held.sort_by_key(|entry| entry.entry_number);
        held
    }

    pub(super) fn containers_under(&self, prefix: Option<&EntryPath>) -> Vec<ContainerSummary> {
        let mut held: Vec<ContainerId> = self
            .entries
            .values()
            .filter(|entry| is_under(entry.path(), prefix))
            .map(|entry| entry.container_id)
            .collect();

        // Distinct: Packs from different `freeze` invocations may overlap, so
        // one Container can hold many Entries under one prefix (spec: PK-8).
        held.sort_unstable();
        held.dedup();
        held.iter()
            .filter_map(|id| self.containers.get(id).cloned())
            .collect()
    }

    /// Stores a mapping as given, its recorded filesystem identity included: a
    /// mapping recorded afresh with none clears the one that was there, which is
    /// how a device re-confirms a root a run reported unavailable
    /// (spec: EP-12).
    pub(super) fn set_mapping(&mut self, mapping: Mapping) {
        self.mappings.insert(mapping.prefix.clone(), mapping);
    }

    pub(super) fn mappings(&self) -> impl Iterator<Item = &Mapping> {
        self.mappings.values()
    }

    pub(super) fn mark_present(&mut self, observation: LocalObservation) {
        let path = observation.path.clone();
        self.local_entries.insert(
            path.clone(),
            LocalEntry {
                observation,
                state: LocalEntryState::Present,
                relocate_to: None,
            },
        );
        self.reconcile([path]);
    }

    pub(super) fn awaiting_relocation(&self) -> Vec<LocalEntry> {
        self.local_entries
            .values()
            .filter(|local| local.awaits_relocation())
            .cloned()
            .collect()
    }

    /// Takes every row a relocation names out before putting any back, so two rows
    /// may exchange their paths (spec: EP-10).
    pub(super) fn relocate_local_entries(&mut self, relocated: &[(EntryPath, EntryPath)]) {
        let taken: Vec<(LocalEntry, EntryPath)> = relocated
            .iter()
            .filter_map(|(from, to)| {
                self.local_entries
                    .remove(from)
                    .map(|local| (local, to.clone()))
            })
            .collect();
        let mut placed = Vec::with_capacity(taken.len());
        for (mut local, to) in taken {
            local.observation.path = to.clone();
            self.local_entries.insert(to.clone(), local);
            placed.push(to);
        }
        self.reconcile(placed);
    }

    /// Marks a file this device had as gone.
    ///
    /// A path with no row is left alone rather than given one: only an Entry
    /// this device materialized can be absent, and inventing a row would make
    /// the scan claim a deletion the device never witnessed (spec: EP-10).
    pub(super) fn mark_absent(&mut self, path: &EntryPath, at: DeviceTime) {
        if let Some(local) = self.local_entries.get_mut(path) {
            local.state = LocalEntryState::Absent;
            local.observation.at = at;
        }
    }

    pub(super) fn forget_local_entry(&mut self, path: &EntryPath) {
        self.local_entries.remove(path);
    }

    pub(super) fn local_entry_at(&self, path: &EntryPath) -> Option<LocalEntry> {
        self.local_entries.get(path).cloned()
    }

    pub(super) fn present_under(&self, prefix: Option<&EntryPath>) -> Vec<LocalEntry> {
        self.present()
            .filter(|local| is_under(&local.observation.path, prefix))
            .cloned()
            .collect()
    }

    pub(super) fn entries_absent_under(&self, prefix: Option<&EntryPath>) -> Vec<EntryLocation> {
        let present: BTreeSet<&EntryPath> = self
            .present()
            .map(|local| &local.observation.path)
            .collect();
        self.entries
            .values()
            .filter(|entry| is_under(entry.path(), prefix) && !present.contains(entry.path()))
            .cloned()
            .collect()
    }

    pub(super) fn present_without_entry(&self) -> Vec<LocalEntry> {
        self.present()
            .filter(|local| !self.entries.contains_key(&local.observation.path))
            .cloned()
            .collect()
    }

    pub(super) fn record_pending_row(&mut self, pending: PendingRow) {
        self.pending_rows.insert(pending.container_id, pending);
    }

    /// Marks one spool file whole, and a Container with no row changes nothing:
    /// inventing one would record a spool the flow never announced.
    pub(super) fn mark_spooled(&mut self, container_id: ContainerId) {
        // A row that is already whole keeps what it says, the object handle
        // included, the way the SQLite adapter's `UPDATE` of the state alone
        // leaves the handle where it was.
        if let Some(pending) = self.pending_rows.get_mut(&container_id) {
            if pending.state == SpoolState::Spooling {
                pending.state = SpoolState::Spooled(None);
            }
        }
    }

    /// Marks the rows of a batch whose commit is about to be sent into `slot`,
    /// and records the slot against the batch of every row it marks, all under
    /// the one lock, so no reader sees part of the batch marked or a marked row
    /// without its slot. A Container with no row changes nothing.
    pub(super) fn mark_commit_attempted(
        &mut self,
        container_ids: &[ContainerId],
        slot: &AttemptedSlot,
    ) {
        for container_id in container_ids {
            if let Some(pending) = self.pending_rows.get_mut(container_id) {
                pending.commit_attempted = true;
                self.attempted_slots
                    .entry(pending.batch.clone())
                    .or_default()
                    .insert(slot.clone());
            }
        }
    }

    pub(super) fn attempted_slots(&self, batch: &BatchId) -> Vec<AttemptedSlot> {
        self.attempted_slots
            .get(batch)
            .map(|slots| slots.iter().cloned().collect())
            .unwrap_or_default()
    }

    /// Drops one row, and the slots of its batch with the batch's last row.
    pub(super) fn clear_pending_row(&mut self, container_id: ContainerId) {
        let Some(removed) = self.pending_rows.remove(&container_id) else {
            return;
        };
        if !self
            .pending_rows
            .values()
            .any(|pending| pending.batch == removed.batch)
        {
            self.attempted_slots.remove(&removed.batch);
        }
    }

    pub(super) fn pending_rows(&self) -> Vec<PendingRow> {
        self.pending_rows.values().cloned().collect()
    }

    /// Keeps the envelopes `envelopes` maps the current Containers to beside
    /// the rows still taken from a live segment, where the checkpoint stands on
    /// the live segments it was read under (spec: KL-19, KL-20).
    pub(super) fn keep_envelopes(&mut self, envelopes: CommittedEnvelopes) -> bool {
        let Some(checkpoint) = self
            .checkpoint
            .as_ref()
            .filter(|checkpoint| envelopes.named_by(checkpoint))
        else {
            return false;
        };
        let containers = &self.containers;
        self.envelopes
            .retain(|id, kept| containers.contains_key(id) && kept.taken_at(checkpoint));
        for (generation, table) in &envelopes.tables {
            for element in table.elements() {
                if self.containers.contains_key(&element.container_id) {
                    self.envelopes.insert(
                        element.container_id,
                        envelopes.kept(*generation, element.key),
                    );
                }
            }
        }
        true
    }

    /// How many current Containers keep a row taken from each live segment
    /// (spec: KL-19).
    pub(super) fn kept_envelope_counts(&self) -> BTreeMap<Generation, u64> {
        let mut counts = BTreeMap::new();
        let Some(checkpoint) = &self.checkpoint else {
            return counts;
        };
        for (id, kept) in &self.envelopes {
            if self.containers.contains_key(id) && kept.taken_at(checkpoint) {
                *counts.entry(kept.generation).or_insert(0) += 1;
            }
        }
        counts
    }

    /// The Keyring replicas this device verified (spec: KL-11).
    pub(super) fn verified_replicas(&self) -> BTreeMap<String, VerifiedReplica> {
        self.verified_replicas.clone()
    }

    /// Keeps `replicas` in place of the replicas verified before (spec: KL-11).
    pub(super) fn keep_verified_replicas(&mut self, replicas: BTreeMap<String, VerifiedReplica>) {
        self.verified_replicas = replicas;
    }

    /// The kept envelopes of `containers`, those it keeps any of.
    pub(super) fn kept_envelopes(
        &self,
        containers: &BTreeSet<ContainerId>,
    ) -> BTreeMap<ContainerId, KeptEnvelope> {
        containers
            .iter()
            .filter_map(|id| self.envelopes.get(id).map(|kept| (*id, *kept)))
            .collect()
    }

    /// The kept piece list and the ranges of it marked changed (spec: FM-16).
    pub(super) fn kept_pieces(&self) -> Option<KeptPieces> {
        self.pieces.clone().map(|list| KeptPieces {
            list,
            changed: self.changed_pieces.clone(),
        })
    }

    /// Keeps `list` and clears the marks, where the catalog stands at the
    /// checkpoint it is of (spec: FM-16).
    pub(super) fn keep_pieces(&mut self, list: KeptPieceList) -> bool {
        if !self
            .checkpoint
            .as_ref()
            .is_some_and(|checkpoint| checkpoint.head_generation() == list.generation())
        {
            return false;
        }
        self.pieces = (!list.is_empty()).then_some(list);
        self.changed_pieces.clear();
        true
    }

    /// Marks the range of the kept list each of `paths` falls in
    /// (spec: FM-16).
    fn mark_changed<'a>(&mut self, paths: impl IntoIterator<Item = &'a EntryPath>) {
        let Some(list) = &self.pieces else {
            return;
        };
        for path in paths {
            if let Some(first) = list.range_of(path) {
                self.changed_pieces.insert(first.clone());
            }
        }
    }

    pub(super) fn hold_parcel(&mut self, parcel: HeldParcel) {
        self.held_parcels
            .insert((parcel.container_id, parcel.index), parcel);
    }

    pub(super) fn held_parcels(&self) -> Vec<HeldParcel> {
        self.held_parcels.values().cloned().collect()
    }

    pub(super) fn let_go_parcel(&mut self, container_id: ContainerId, index: u64) {
        self.held_parcels.remove(&(container_id, index));
    }

    pub(super) fn reserve(&mut self, folder: Option<&EntryPath>) -> ReservationId {
        self.next_reservation += 1;
        let id = ReservationId::new(self.next_reservation);
        self.reservations.insert(
            id,
            Reservation {
                id,
                folder: folder.cloned(),
                paths: BTreeSet::new(),
                received: false,
            },
        );
        id
    }

    /// Adds a path to a reservation, and one that is gone changes nothing:
    /// inventing it again would record a drop nobody is making.
    pub(super) fn extend_reservation(&mut self, id: ReservationId, path: &EntryPath) {
        if let Some(reservation) = self.reservations.get_mut(&id) {
            reservation.paths.insert(path.clone());
        }
    }

    pub(super) fn mark_received(&mut self, id: ReservationId) {
        if let Some(reservation) = self.reservations.get_mut(&id) {
            reservation.received = true;
        }
    }

    pub(super) fn reservations(&self) -> Vec<Reservation> {
        self.reservations.values().cloned().collect()
    }

    pub(super) fn release_reservation(&mut self, id: ReservationId) {
        self.reservations.remove(&id);
    }

    /// The rows of files this device has on disk as copies of the Entries at
    /// their own paths: a file waiting to follow a rename elsewhere is neither
    /// (spec: EP-10).
    fn present(&self) -> impl Iterator<Item = &LocalEntry> {
        self.local_entries
            .values()
            .filter(|local| local.state == LocalEntryState::Present && !local.awaits_relocation())
    }
}

/// Whether `path` is covered by a prefix, `None` being the Library root and
/// covering everything.
///
/// Where the subtree itself ends is [`EntryPath::is_under`]'s to say, so that
/// this catalog, a scan narrowing to a mapping, and a fetch narrowing to a
/// subtree cannot disagree about it (spec: EP-2, EP-9).
fn is_under(path: &EntryPath, prefix: Option<&EntryPath>) -> bool {
    prefix.is_none_or(|prefix| path.is_under(prefix))
}

fn insert_container(
    containers: &mut BTreeMap<ContainerId, ContainerSummary>,
    container: ContainerSummary,
) -> IndexResult<()> {
    let container_id = container.id;
    if containers.insert(container_id, container).is_some() {
        return Err(IndexError::DuplicateContainer { container_id });
    }
    Ok(())
}

fn insert_entry(
    entries: &mut BTreeMap<EntryPath, EntryLocation>,
    containers: &BTreeMap<ContainerId, ContainerSummary>,
    entry: EntryLocation,
) -> IndexResult<()> {
    if !containers.contains_key(&entry.container_id) {
        return Err(IndexError::UnknownContainer {
            container_id: entry.container_id,
        });
    }
    let path = entry.path().clone();
    if entries.insert(path.clone(), entry).is_some() {
        return Err(IndexError::DuplicatePath { path });
    }
    Ok(())
}
