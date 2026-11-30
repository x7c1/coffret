//! Storage and the catalog, as a case can take them away, give them back and
//! count what reached them.

use coffret_model::{ControlObjectName, ObjectRef, ReplicaPosition};
use coffret_usecase::fetch_conformance::lose_key;
use coffret_usecase::{ByteStream, Index};

use super::Served;

impl Served {
    /// How many reads asked for a range of an object, since the fixture was built.
    pub fn ranged_reads(&self) -> usize {
        self.reads.ranged_reads()
    }

    /// Makes the served device's catalog refuse to say what it maps, from now
    /// on.
    ///
    /// The question every door onto a file on this device asks first, so this
    /// is a catalog that could not be used, met wherever a route asks it.
    pub fn refuse_the_catalog(&self) {
        self.catalog.refuse();
    }

    /// Takes Storage away, as an unreachable bucket or a grant that ran out.
    pub fn halt_storage(&self) {
        self.storage.halt();
    }

    /// Makes the next Storage read panic, once (see
    /// [`HaltingStore::panic_next_read`](super::HaltingStore::panic_next_read)).
    pub fn panic_next_storage_read(&self) {
        self.storage.panic_next_read();
    }

    /// Takes Storage's listing away and leaves reads of objects alone (see
    /// [`HaltingStore::refuse_listing`](super::HaltingStore::refuse_listing)).
    pub fn refuse_listing(&self) {
        self.storage.refuse_listing();
    }

    /// Gives it back.
    pub fn resume_storage(&self) {
        self.storage.resume();
    }

    /// Makes Storage refuse every commit slot from now on, so a commit gets as
    /// far as examining and repairing the committed Keyring and fails after.
    pub fn refuse_commits(&self) {
        self.storage.refuse_commits();
    }

    /// Lets Storage claim commit slots again.
    pub fn accept_commits(&self) {
        self.storage.accept_commits();
    }

    /// How many reads Storage refused while it was away.
    pub fn refused_reads(&self) -> usize {
        self.storage.refused()
    }

    /// Takes every read and answers none of it, until it is let go.
    ///
    /// What a case uses this for is a request it knows is inside the server: it
    /// waits for [`held_reads`](Self::held_reads) to move, does whatever it is
    /// about to the server, and then lets the read go and reads the answer.
    pub fn hold_storage(&self) {
        self.storage.hold();
    }

    /// Lets `parcels` parcel reads through, and holds the next ranged read and
    /// every read after it until [`release_storage`](Self::release_storage).
    ///
    /// What a case uses this for is a fetch it knows is between two parcels:
    /// the next ranged read after a parcel is the front of the next Entry's
    /// Container or the next parcel itself, and either is a boundary
    /// (spec: PK-21).
    pub fn hold_storage_after_parcels(&self, parcels: usize) {
        self.storage.hold_after_parcels(parcels);
    }

    /// How many parcels were read since the fixture was built (spec: PK-16).
    pub fn parcel_reads(&self) -> usize {
        self.reads.parcel_reads()
    }

    /// Every listing page, whole object and range the served device asked
    /// Storage for since reads were last forgotten, in order.
    pub fn asked(&self) -> Vec<super::Asked> {
        self.reads.asked()
    }

    /// How many Keyring replicas the served device read since reads were last
    /// forgotten (spec: KL-19).
    pub fn keyring_reads(&self) -> usize {
        self.reads.keyring_reads()
    }

    /// Forgets what was read so far, so a case counts its own reads from here.
    pub fn forget_reads(&self) {
        self.reads.forget();
    }

    /// The name of every live object on Storage, as a listing of it walks
    /// them: what a case counts the objects a Library keeps there against.
    pub async fn stored_names(&self) -> Vec<String> {
        let mut names = Vec::new();
        let mut page = None;
        loop {
            let listed = self
                .store
                .list(page.as_ref())
                .await
                .expect("listing the fixture's Storage must succeed");
            names.extend(listed.objects.into_iter().map(|object| object.name));
            match listed.next {
                Some(next) => page = Some(next),
                None => return names,
            }
        }
    }

    /// The parcels the served device holds (spec: PK-21).
    pub async fn held_parcels(&self) -> Vec<coffret_usecase::device_state::HeldParcel> {
        self.catalog
            .held_parcels()
            .await
            .expect("asking the served catalog for its held parcels must succeed")
    }

    /// Lets the first `after` bytes of the next parcel read through, and holds
    /// the rest of that parcel until [`release_storage`](Self::release_storage).
    ///
    /// What a case uses this for is a fetch it knows is inside a parcel: the
    /// chunks before `after` have arrived and the ones after it have not, so a
    /// page lying wholly in the first can be published and the parcel cannot be
    /// kept whole (spec: PK-16, PK-21).
    pub fn hold_storage_within_parcel(&self, after: u64) {
        self.storage.hold_within_parcel(after);
    }

    /// Holds the next whole-object read — a Keyring replica — until
    /// [`release_storage`](Self::release_storage), and answers every other.
    pub fn hold_next_whole_read(&self) {
        self.storage.hold_next_whole_read();
    }

    /// Holds the next read of a Keyring replica until
    /// [`release_storage`](Self::release_storage), and answers every other.
    pub fn hold_next_keyring_read(&self) {
        self.storage.hold_next_keyring_read();
    }

    /// Lets the held read go.
    pub fn hold_uploads(&self) {
        self.storage.hold_uploads();
    }

    pub fn held_uploads(&self) -> usize {
        self.storage.held_uploads()
    }

    pub fn hold_commits(&self) {
        self.storage.hold_commits();
    }

    pub fn held_commits(&self) -> usize {
        self.storage.held_commits()
    }

    pub fn release_storage(&self) {
        self.storage.release();
    }

    /// How many reads are being, or have been, held.
    pub fn held_reads(&self) -> usize {
        self.storage.held_reads()
    }

    /// Leaves Storage reachable and mute, as a filtered network does.
    ///
    /// The other half of [`halt_storage`](Self::halt_storage): nothing is
    /// refused, and nothing is answered either, so whatever asked waits until it
    /// decides not to. [`resume_storage`](Self::resume_storage) is how it stops.
    pub fn stall_storage(&self) {
        self.storage.stall();
    }

    /// How many reads Storage was asked for and never answered.
    pub fn stalled_reads(&self) -> usize {
        self.storage.stalled_reads()
    }

    /// Removes from Storage, for good, the Container the served device's
    /// catalog places the Entry at `path` in.
    ///
    /// What a stale catalog meets: another device replaced or removed the
    /// Container holding the Entry, and it is gone by the time this device asks
    /// for it. Purged rather than trashed, because a trashed object is still
    /// the same object and may still be read by its handle; written behind the
    /// served device's switch and counter, since no device asked for it.
    pub async fn purge_served_container_of(&self, path: &str) {
        let location = self
            .catalog
            .entry_at(&super::entry_path(path))
            .await
            .expect("the served catalog answers")
            .expect("the served catalog places the Entry somewhere");
        self.store
            .purge(&ObjectRef::new(location.container_id.object_name()))
            .await
            .expect("the Container is purged");
    }

    /// How many replicas the live Keyring segments of the Library's head
    /// declare, as the filling device's catalog names them (spec: KL-20).
    pub async fn live_keyring_replicas(&self) -> usize {
        self.filled
            .checkpoint()
            .await
            .expect("the filling device's catalog answers")
            .expect("the filling device committed")
            .keyring()
            .segments()
            .iter()
            .map(|segment| usize::from(segment.replica_count()))
            .sum()
    }

    /// Mangles the first replica of the newest live segment of the Library's
    /// Keyring, so every read of the set from now on steps over a position it
    /// has established as lost and reads the next (spec: KL-5, KL-6, KL-20).
    ///
    /// Written straight into the store, behind the served device's switch and
    /// counter: a Keyring replica that went bad is a fact about Storage, and
    /// no device did it. The files still open (spec: RV-2), which is what lets
    /// a case over this ask what a reader is told rather than whether it can
    /// read.
    ///
    /// What was there is handed back, so a case can repair the set with
    /// [`put_back`](Self::put_back) under the same commitment.
    pub async fn degrade_the_keyring(&self) -> LostReplica {
        let checkpoint = self
            .filled
            .checkpoint()
            .await
            .expect("the filling device's catalog answers")
            .expect("the filling device committed");
        let committed = checkpoint
            .keyring()
            .segments()
            .last()
            .expect("a committed Library has a live segment");
        assert!(
            committed.replica_count() >= 2,
            "a set to degrade has a second position to fall back onto (spec: KL-8)",
        );
        let first = ReplicaPosition::new(0, committed.replica_count())
            .expect("the first position of a committed set is a position");
        let name = ControlObjectName::keyring_replica(
            committed.generation(),
            committed.set_digest(),
            first,
        )
        .expect("a committed digest is a valid one")
        .to_string();
        let bytes = self
            .store
            .get(&ObjectRef::new(name.clone()), None)
            .await
            .expect("the replica is on Storage")
            .into_bytes()
            .await
            .expect("the replica reads whole");
        self.store
            .put(
                &name,
                ByteStream::from(b"not a Keyring replica at all".to_vec()),
            )
            .await
            .expect("the replica is overwritten");
        LostReplica { name, bytes }
    }

    /// Commits a file from the other device, mangles the first replica of the
    /// Keyring generation that commit selected, and has the served device
    /// catch up to it through a refresh.
    ///
    /// The catch-up that moves the catalog reads the committed Keyring to keep
    /// its envelopes (spec: KL-19), so it is the run that reads the set and
    /// finds it short, and the work answer's findings are where it says so
    /// (spec: KL-15, LA-33). `elsewhere/` holds the file, apart from every
    /// folder a case fills.
    pub async fn catch_up_to_a_degraded_keyring(&self) -> LostReplica {
        self.commit_elsewhere("elsewhere/new.png", b"new").await;
        let lost = self.degrade_the_keyring().await;
        let answer = self.post("/api/refresh").await;
        assert_eq!(answer.status(), 200, "the refresh catches up");
        lost
    }

    /// Writes a replica [`degrade_the_keyring`](Self::degrade_the_keyring)
    /// mangled back as it was, which is what a repair leaves: the set whole
    /// again, under the commitment it already had (spec: KL-13, KL-14).
    pub async fn put_back(&self, lost: LostReplica) {
        self.store
            .put(&lost.name, ByteStream::from(lost.bytes))
            .await
            .expect("the replica is written back");
    }

    /// Commits, from the other device, a Keyring that records the key of the
    /// Container holding `path` as lost, and the head that selects it — the
    /// state a device meets once another rebuilt the Keyring without that key
    /// (spec: KL-7, RV-8).
    ///
    /// Behind the served device's switch and counter, as every commit from the
    /// other device is. Nothing in the Library changes but which Keyring
    /// generation is committed, so the served device's catalog says the same
    /// after a catch-up as before it.
    pub async fn lose_key_of(&self, path: &str) {
        let location = self
            .filled
            .entry_at(&super::entry_path(path))
            .await
            .expect("the filling device's catalog answers")
            .expect("the filling device placed the Entry somewhere");
        lose_key(self.store.as_ref(), &self.filled, location.container_id).await;
    }
}

/// A Keyring replica as it stood before a case mangled it.
pub struct LostReplica {
    name: String,
    bytes: Vec<u8>,
}
