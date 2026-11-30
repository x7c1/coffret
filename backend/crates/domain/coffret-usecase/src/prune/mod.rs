//! Removing the Journal records an Index Snapshot covers, the Keyring
//! generations superseded before it, and the older Snapshots and unused
//! pieces it makes unreachable.
//!
//! Every commit adds one Journal record and nothing else ever takes one away,
//! so without this a Library's Journal holds every sync, freeze, rename and
//! deletion it has ever made, and a device recovering it from nothing reads all
//! of them before it can answer anything. A checkpoint already stands in for the
//! records it applies — what they did to the Catalog, the Library's name, the
//! slot the next commit goes into, the Keyring tuple they selected (spec: CK-1,
//! CK-2, CK-3, CK-7) — and `prune` is what lets it replace them.
//!
//! The sequence, and the rule each step answers to:
//!
//! 1. **Catch up** (spec: CK-9). The head is what the Snapshot below has to
//!    checkpoint, and it is a question about the current Library.
//! 2. **Checkpoint first** (spec: CK-8, CK-10, CK-11). The ordinary Snapshot of
//!    the head is made sure of: the one in the head's `snapshot_slot` where
//!    another device already wrote it, and otherwise this device's Index,
//!    written there. It is what the rest rests on, and it stands whatever the
//!    later steps decide.
//! 3. **Gate** (spec: CK-5). That Snapshot must record the exact Keyring tuple
//!    the head committed (spec: CK-3), and that tuple's replica set must be
//!    complete on Storage (spec: KL-2): once the records are gone, the replicas
//!    are the envelopes' only carriers and the Snapshot's tuple the only proof
//!    of which set was selected. Where the Snapshot is a manifest, every piece
//!    it lists must be on Storage — by the walk of the pieces' own prefix,
//!    never of the Containers — and be the piece the manifest names, and the
//!    pieces must make one Snapshot together (spec: FM-16): a manifest that
//!    fails that is one a reader steps over (spec: CK-9), and once the records
//!    were gone the Library would have no checkpoint to restore from. Any of
//!    these failing refuses the run with [`PruneRefusal`] before anything is
//!    deleted.
//! 4. **Delete** (spec: CK-4, CK-6). The Journal records at or before the
//!    Snapshot's last applied Journal generation and older than the current
//!    head go, through the store's recoverable
//!    [`trash`](crate::ObjectStore::trash), as a commit's removed Containers
//!    do.
//! 5. **Dispose of superseded Keyring generations** (spec: KL-18). A
//!    commit adds Keyring segments and removes the ones it merges, rebuilds or
//!    replaces, and nothing else ever takes a generation away. Once the
//!    records that named them are gone, every replica of every generation up
//!    to the newest live segment the Snapshot records, other than the live
//!    segments themselves, is trashed too — never a live segment's, a set
//!    past the newest live one, which a commit may be writing, or another
//!    epoch's; a Library past its first epoch keeps every generation until
//!    rotation is implemented.
//! 6. **Dispose of older checkpoints and unused pieces** (spec: CK-6). Every
//!    ordinary Snapshot older than the one rested on, in either form, is
//!    trashed: a catch-up starts from the newest valid one (spec: CK-9), which
//!    has just passed the gate. Then every piece of a generation at or below
//!    the head that the Snapshot rested on does not list: a piece's
//!    generation is that of the checkpoint that first wrote it (spec: FM-12),
//!    so no Snapshot left at or below the head lists it but an older one the
//!    run could not trash, which no catch-up takes. A piece of a later
//!    generation stays, since a device checkpointing a newer head may be about
//!    to create the manifest listing it. Activation Snapshots, which stand in
//!    the head chain, Containers and the rest of Storage are not touched.
//!
//! What it answers with is [`PruneOutcome`]: the Snapshot it rested on, the
//! generations it removed, the Keyring replicas, the older Snapshots and the
//! pieces it trashed.
//!
//! # The current head stays
//!
//! The head is never eligible (spec: CK-4): a writer on another device may
//! have read the head a moment ago and be about to consume its slot, and no
//! ordinary commit exercises a head chain whose newest link is a Snapshot. The
//! note under CK-6 gives the whole reason.
//!
//! # Running beside other devices
//!
//! A record already gone when its turn comes — another device pruned the same
//! stretch a moment before — is not a failure: it is where the run was taking
//! it. A record Storage will not trash is reported in the outcome and the run
//! goes on, and what it did remove stays removed, so running `prune` again
//! finishes the job. The same holds for a Keyring replica, an older Snapshot
//! and a piece; and where a record was left in place no Keyring generation
//! goes, since the record still selects the one it committed. The older
//! Snapshots and the pieces do not wait on the records: what a catch-up
//! starts from is the Snapshot rested on, whatever is left beside it.
//!
//! A device that listed the pieces before this run trashed one of a
//! generation at or below the head, and creates a manifest of a newer head
//! naming it, has written a manifest a reader steps over (spec: CK-9); the
//! Snapshot this run rested on is still there to start from, and that
//! device's next checkpoint writes the piece again or cuts its range afresh
//! (spec: CK-8).
//!
//! A device that read an older head a moment ago has already read the key
//! table it selected, so a generation trashed under it does not stop the
//! fetch it is making (spec: KL-18). A device whose head is older than the
//! Snapshot catches up first, and repairs only what its caught-up head selects
//! (spec: KL-13), so it never rewrites a generation this run disposed of.
//!
//! The other side of that race is not retried within the run. A device
//! part-way through replaying the stretch a prune removes, from a listing it
//! took before the Snapshot existed, meets the gap as
//! [`MissingHead`](crate::commit::CommitError::MissingHead) and its run fails;
//! so does a commit whose batch was prepared against a head the prune removed,
//! when it reads the records it has to rebase over (spec: CP-4), and nothing of
//! that batch is committed. Running it again is the remedy: the next catch-up
//! lists the Snapshot, which is newer than anything the device stood on, and
//! starts from it (spec: CK-9).
//!
//! # What it deliberately does not do
//!
//! It never runs on its own. Nothing calls it after a commit or a checkpoint:
//! whether and when a device prunes without being asked is a policy choice,
//! like CK-8's threshold, and this is the operation a policy would call rather
//! than the policy. It never removes the Snapshot it rests on or a piece that
//! Snapshot lists, and no Container. It does not write again a piece missing
//! from a Snapshot of the head another device wrote; it refuses, and the
//! prune after the next commit rests on a checkpoint of that later head
//! instead. It keeps no number of older Keyring generations or Snapshots
//! back and waits no grace period: a superseded generation goes on the first
//! prune after the records that selected it, and an older Snapshot on the
//! first prune resting on a newer one. It purges nothing: whatever it
//! removes stays in the provider's trash.

mod prune_error;
pub use prune_error::{PruneError, PruneResult};

mod prune_outcome;
pub use prune_outcome::PruneOutcome;

mod prune_refusal;
pub use prune_refusal::PruneRefusal;

mod prune_request;
pub use prune_request::PruneRequest;

mod refused_piece;
pub use refused_piece::RefusedPiece;

mod run;
pub use run::prune_journal;

mod unremoved_record;
pub use unremoved_record::UnremovedRecord;

mod unremoved_replica;
pub use unremoved_replica::UnremovedReplica;

mod unremoved_snapshot_object;
pub use unremoved_snapshot_object::UnremovedSnapshotObject;

// Trashing the Keyring generations superseded by the live segments of the
// checkpoint a prune rests on (spec: KL-18).
mod keyring_disposal;

// Checking every piece the checkpoint a prune rests on lists (spec: CK-5).
mod piece_gate;

// Trashing the Snapshots older than that checkpoint, and the pieces it does
// not list (spec: CK-6).
mod snapshot_disposal;

// Trashing every copy listed under one name, for the replicas, the older
// Snapshots and the pieces alike (spec: KL-14, FM-12).
mod trash_copies;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod snapshot_tests;

#[cfg(test)]
mod segment_tests;
