use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, MutexGuard};

use coffret_model::{ContainerId, ControlObjectName, Generation, LiveKeyringSegments, ObjectRef};
use tracing::{debug, warn};

use crate::commit::commit_error::{CommitError, CommitResult};
use crate::object_store::ObjectStore;
use crate::provider_hash::ProviderHash;
use crate::retry::RetryPolicy;

/// The control objects on Storage, read for what the commit flow needs from
/// them.
///
/// Recovery discovers control objects by name before any Index exists
/// (spec: FM-12, RV-1), and catching up is the same discovery: which head is
/// newest, and which checkpoints there are to start from. So the flow reads
/// the control objects once and keeps three things from them.
///
/// The handles are the third, and they are the reason this is a type rather
/// than two sets of generations. A store that mints identifiers does not name
/// objects by their names, so a caller cannot turn `head-7.cfrt` into something
/// [`get`](crate::ObjectStore::get) accepts — only the listing can, and it
/// already did.
///
/// The Keyring replicas are kept apart from the other handles, by name, with
/// the generation and the set digest each states and every object listed under
/// it. The generation and the digest are for a commit interrupted after it put
/// its candidate's replicas, which leaves objects no head names: suspected
/// orphans a run may report and never removes (spec: OC-4), until `prune`
/// takes every set under a superseded generation's number (spec: KL-18). The
/// generations are also what `prune` reads to find those. Every object is
/// kept because on a Storage whose names are not unique one replica name can
/// carry several, and any one of them that reads back valid is the replica
/// (spec: KL-14) — which one that is, only a read can say.
///
/// Only the control objects are listed: one walk per control prefix
/// ([`ControlObjectName::NAME_PREFIXES`]), so the Containers, which a
/// Library holds far more of and whose names start with none of them
/// (spec: FM-3), cost the walk nothing. A Container's handle comes from the
/// catalog, or failing that from one lookup by its name
/// ([`container_object`](Self::container_object)). The walk of every object on
/// Storage is left to the operations that have to see everything, through
/// [`ObjectStore::list`](crate::ObjectStore::list) itself.
#[derive(Debug, Default)]
pub(crate) struct ControlListing {
    handles: BTreeMap<String, ObjectRef>,
    heads: BTreeSet<Generation>,
    snapshots: BTreeSet<Generation>,
    keyring_replicas: BTreeMap<String, ListedReplica>,
    /// The Containers' handles looked up by name since the walk, so that a
    /// run reaching one Container more than once asks Storage once.
    containers: Mutex<BTreeMap<ContainerId, ObjectRef>>,
}

/// One Keyring replica name as the listing gave it.
#[derive(Debug)]
struct ListedReplica {
    /// The name, as parsed: its generation, set digest and position.
    name: ControlObjectName,
    /// Every object listed under the name, in listing order.
    copies: Vec<ObjectRef>,
    /// The digest Storage reported for each of `copies`, in the same order,
    /// or `None` for a copy it reported none for.
    hashes: Vec<Option<ProviderHash>>,
}

/// How many pages a listing may take before the walk calls Storage broken.
///
/// A provider that keeps handing back a token that makes no progress would
/// otherwise leave a commit spinning instead of failing.
const MAX_PAGES: usize = 100_000;

impl ControlListing {
    /// Walks the control objects, one control prefix after another, each page
    /// by page to its end.
    ///
    /// In the order of [`ControlObjectName::NAME_PREFIXES`], which is the
    /// order one walk sorted by name would see them in: a head seen here has
    /// the Keyring replicas it names listed by the time the walk reaches them
    /// (spec: CP-8).
    pub(crate) async fn read(store: &dyn ObjectStore, retry: &RetryPolicy) -> CommitResult<Self> {
        let mut listing = Self::default();
        for prefix in ControlObjectName::NAME_PREFIXES {
            listing.walk(store, retry, prefix).await?;
        }
        Ok(listing)
    }

    /// Walks the objects whose names start with one control prefix.
    async fn walk(
        &mut self,
        store: &dyn ObjectStore,
        retry: &RetryPolicy,
        prefix: &str,
    ) -> CommitResult<()> {
        walk_prefix(store, retry, prefix, |name, object_ref, hash| {
            self.record_listed(name, object_ref, hash)
        })
        .await
    }

    /// Files one listed object under whichever role its name states.
    ///
    /// A name under a control prefix that parses as no control object is kept
    /// only by name: it is nothing the flow reads, and a walk that refused it
    /// would refuse a Library over an object no one wrote as its own.
    ///
    /// A head or a checkpoint listed twice is refused. On a Storage that mints
    /// identifiers names are not unique, and two objects under one of those
    /// names say the exclusion the name stands for did not hold: two successors
    /// of one head (spec: CP-3), or two checkpoints of one (spec: CK-11). Which
    /// of the two is the Library's is nothing a reader can tell — each is a
    /// control object some writer committed — and whichever one it read, the
    /// other would be invisible to everything that reads by name, so the
    /// Library is inconsistent and the run stops rather than pick one
    /// (spec: FM-12, RV-1).
    ///
    /// A Keyring replica written twice is not that, and is only noted: its name
    /// fixes its key table, so a duplicate is the benign outcome of two repairs
    /// of one position, or of a repair beside a copy that did not read back
    /// valid, and either copy that does read back valid is the replica
    /// (spec: KL-14). Every copy is kept, and a reader tries them until one
    /// reads back valid (see [`replica_copies`](Self::replica_copies)): keeping
    /// one would leave which copy is read to the order the provider lists in,
    /// and a provider that lists the corrupt copy last would have every commit
    /// find the position lost and repair it again.
    #[cfg(test)]
    fn record(&mut self, name: String, object_ref: ObjectRef) -> CommitResult<()> {
        self.record_listed(name, object_ref, None)
    }

    /// [`record`](Self::record), with the digest Storage reported for the
    /// object, which a Keyring replica's copy keeps (spec: KL-11).
    fn record_listed(
        &mut self,
        name: String,
        object_ref: ObjectRef,
        hash: Option<ProviderHash>,
    ) -> CommitResult<()> {
        let parsed = ControlObjectName::parse(&name);
        if let Ok(replica @ ControlObjectName::KeyringReplica { .. }) = parsed {
            let listed = match self.keyring_replicas.entry(name) {
                Entry::Occupied(listed) => {
                    debug!(
                        object = %listed.key(),
                        copies = listed.get().copies.len() + 1,
                        "Storage lists a Keyring replica more than once; each copy is read until one is valid",
                    );
                    listed.into_mut()
                }
                Entry::Vacant(unlisted) => unlisted.insert(ListedReplica {
                    name: replica,
                    copies: Vec::new(),
                    hashes: Vec::new(),
                }),
            };
            listed.copies.push(object_ref);
            listed.hashes.push(hash);
            return Ok(());
        }
        let listed_before = self.handles.get(&name);
        match (parsed, listed_before) {
            (
                Ok(
                    object @ (ControlObjectName::Head { generation }
                    | ControlObjectName::IndexSnapshot { generation }),
                ),
                Some(first),
            ) => {
                warn!(
                    object = %name,
                    generation = generation.get(),
                    "Storage lists two control objects under one name; refusing the Library",
                );
                return Err(CommitError::DuplicateControlObject {
                    object,
                    first: first.clone(),
                    second: object_ref,
                });
            }
            (Ok(ControlObjectName::Head { generation }), _) => {
                self.heads.insert(generation);
            }
            (Ok(ControlObjectName::IndexSnapshot { generation }), _) => {
                self.snapshots.insert(generation);
            }
            // Filed above, before the handles were looked at.
            (Ok(ControlObjectName::KeyringReplica { .. }), _) | (Err(_), _) => {}
            // A piece is listed under a prefix of its own, which this walk does
            // not take: it is read by the name a manifest gives it
            // ([`PieceListing`](super::piece_listing::PieceListing),
            // spec: FM-12).
            (Ok(ControlObjectName::IndexSnapshotPiece { .. }), _) => {}
        }
        self.handles.insert(name, object_ref);
        Ok(())
    }

    /// The newest link in the control-head chain, or `None` in a Library that
    /// has committed nothing.
    pub(crate) fn newest_head(&self) -> Option<Generation> {
        self.heads.last().copied()
    }

    /// The newest ordinary checkpoint's generation, from the names alone
    /// (spec: CK-8, FM-12).
    ///
    /// An activation Snapshot under a `head-` name is equally a checkpoint
    /// (spec: CK-9), and no name says so — only its authenticated header does.
    /// Recognizing one costs a fetch, which the catch-up pays when it is looking
    /// for a starting point; this is what the checkpoint policy counts from
    /// before that, and the catch-up raises it if it adopted something newer.
    pub(super) fn newest_snapshot(&self) -> Option<Generation> {
        self.snapshots.last().copied()
    }

    /// Whether an ordinary Snapshot of this head is on Storage.
    pub(super) fn has_snapshot(&self, generation: Generation) -> bool {
        self.snapshots.contains(&generation)
    }

    /// The generation of every ordinary Snapshot the walk saw, oldest first:
    /// the heads named by the `idx-` objects (spec: FM-12).
    pub(crate) fn snapshots(&self) -> impl Iterator<Item = Generation> + '_ {
        self.snapshots.iter().copied()
    }

    /// Every link of the head chain the walk saw, oldest first.
    ///
    /// By name alone, so a link may be a Journal record or an activation
    /// Snapshot standing in a head position: only its header says which
    /// (spec: FM-12).
    pub(crate) fn heads(&self) -> impl Iterator<Item = Generation> + '_ {
        self.heads.iter().copied()
    }

    /// Whether the head chain has a link at this generation.
    pub(super) fn has_head(&self, generation: Generation) -> bool {
        self.heads.contains(&generation)
    }

    /// Every generation that could hold a checkpoint, newest first.
    ///
    /// Both kinds of name are candidates, because both kinds of object can be
    /// one: `idx-<generation>` always, `head-<generation>` when its header says
    /// activation Snapshot (spec: CK-9, FM-12).
    pub(super) fn checkpoint_candidates(&self) -> Vec<Generation> {
        let mut candidates: Vec<Generation> = self
            .snapshots
            .union(&self.heads)
            .copied()
            .collect::<Vec<_>>();
        candidates.sort_unstable_by(|left, right| right.cmp(left));
        candidates
    }

    /// The handle Storage named an object by, or `None` if the walk did not see
    /// it.
    ///
    /// Never a Keyring replica's: a replica name can carry more than one object,
    /// and those are reached through [`replica_copies`](Self::replica_copies).
    pub(crate) fn handle(&self, name: &str) -> Option<&ObjectRef> {
        self.handles.get(name)
    }

    /// Every object the walk saw under one Keyring replica name, in listing
    /// order, or none if it saw no such name (spec: KL-14).
    ///
    /// One, wherever a position was written once. More where it was written
    /// again — a repair beside a copy that did not read back valid, or two
    /// devices repairing one position — on a Storage whose names are not
    /// unique. Which of them is valid is nothing the listing says, so a reader
    /// tries them in turn, and a position is lost only when none reads back
    /// valid (spec: KL-1).
    pub(crate) fn replica_copies(&self, name: &str) -> &[ObjectRef] {
        self.keyring_replicas
            .get(name)
            .map_or(&[], |listed| listed.copies.as_slice())
    }

    /// The digest Storage reported for each object under one Keyring replica
    /// name, in the order [`replica_copies`](Self::replica_copies) gives the
    /// objects, `None` for one it reported none for (spec: KL-11).
    pub(crate) fn replica_hashes(&self, name: &str) -> &[Option<ProviderHash>] {
        self.keyring_replicas
            .get(name)
            .map_or(&[], |listed| listed.hashes.as_slice())
    }

    /// Every Keyring replica name the walk saw, with every object listed under
    /// it, in name order (spec: KL-14).
    ///
    /// For a flow that disposes of whole generations by name rather than
    /// reading a committed one position by position: `prune`, which trashes
    /// the replicas of the generations a later one superseded (spec: KL-18).
    pub(crate) fn keyring_replicas(
        &self,
    ) -> impl Iterator<Item = (&ControlObjectName, &[ObjectRef])> + '_ {
        self.keyring_replicas
            .values()
            .map(|listed| (&listed.name, listed.copies.as_slice()))
    }

    /// How many listed Keyring replica objects no head names, by generation
    /// (spec: OC-4), where `live` is the live Keyring segments the head this
    /// listing was caught up to stands on.
    ///
    /// Read off the names alone, which say only so much. A commit writes the
    /// segments it adds at generations past the newest live one, and only a
    /// head selecting that exact tuple commits it (spec: CP-8, KL-3), so no
    /// head names a generation past the newest live one, and none names a set
    /// at a live generation under another digest — which is what a candidate a
    /// rebase lost its slot with leaves. Below the newest live generation the
    /// names cannot say which digest each head named without reading every
    /// head, so nothing else there is counted. In a Library with no head every
    /// replica is one no head names.
    ///
    /// Objects and not names: on a Storage whose names are not unique one
    /// replica name can carry several copies (spec: KL-14), and each is an
    /// object a person reviewing the report would find there.
    ///
    /// Suspected, never proven: a commit another device is making right now has
    /// put its replicas and not yet its head, and is counted the same way.
    pub(crate) fn unnamed_keyring_replicas(
        &self,
        live: Option<&LiveKeyringSegments>,
    ) -> BTreeMap<Generation, usize> {
        let mut unnamed = BTreeMap::new();
        for listed in self.keyring_replicas.values() {
            let generation = listed.name.generation();
            let named = live.is_some_and(|live| {
                match live
                    .segments()
                    .iter()
                    .find(|segment| segment.generation() == generation)
                {
                    Some(segment) => listed.name.set_digest() == Some(segment.set_digest()),
                    None => live.newest().is_some_and(|newest| generation < newest),
                }
            });
            if !named {
                *unnamed.entry(generation).or_insert(0) += listed.copies.len();
            }
        }
        unnamed
    }

    /// The handle of one Container's object, or `None` where Storage holds no
    /// object under its name (spec: FM-3).
    ///
    /// `recorded` is the handle the catalog keeps for it, which is the answer
    /// wherever there is one. Where the catalog keeps none — the record's writer
    /// had none to give, or this device's own put was never recorded — the
    /// listing cannot help, since it holds control objects only, so the name
    /// the Container's ID gives it is looked up once
    /// ([`ObjectStore::objects_named`]) and the handle kept for the rest of the
    /// run. Absence is not kept: it is asked again.
    ///
    /// On a store that mints identifiers a name can carry several objects.
    /// Where it does, the last one Storage answers with is taken.
    pub(crate) async fn container_object(
        &self,
        store: &dyn ObjectStore,
        retry: &RetryPolicy,
        container_id: ContainerId,
        recorded: Option<&ObjectRef>,
    ) -> crate::Result<Option<ObjectRef>> {
        if let Some(recorded) = recorded {
            return Ok(Some(recorded.clone()));
        }
        if let Some(found) = self.found_containers().get(&container_id) {
            return Ok(Some(found.clone()));
        }
        let name = container_id.object_name();
        let mut named = retry
            .run("objects_named", || store.objects_named(&name))
            .await?;
        if named.len() > 1 {
            debug!(
                container = %container_id,
                objects = named.len(),
                "Storage holds more than one object under a Container's name; taking the last",
            );
        }
        let Some(found) = named.pop().map(|object| object.object_ref) else {
            return Ok(None);
        };
        self.found_containers().insert(container_id, found.clone());
        Ok(Some(found))
    }

    /// The Containers' handles looked up so far.
    ///
    /// A poisoned lock only means a lookup panicked part way through inserting
    /// a handle it had already read, so what the map holds is still handles
    /// Storage answered with.
    fn found_containers(&self) -> MutexGuard<'_, BTreeMap<ContainerId, ObjectRef>> {
        self.containers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// Walks every object whose name starts with `prefix`, page by page to its
/// end, handing each, with the digest Storage reported for it, to `each` in
/// listing order.
///
/// One prefix of the control objects at a time, so that the Containers, whose
/// names start with none of them (spec: FM-3), cost the walk nothing.
pub(super) async fn walk_prefix(
    store: &dyn ObjectStore,
    retry: &RetryPolicy,
    prefix: &str,
    mut each: impl FnMut(String, ObjectRef, Option<ProviderHash>) -> CommitResult<()>,
) -> CommitResult<()> {
    let mut token = None;
    let mut pages = 0;
    loop {
        let page = retry
            .run("list_by_prefix", || {
                store.list_by_prefix(prefix, token.as_ref())
            })
            .await?;
        for object in page.objects {
            each(object.name, object.object_ref, object.hash)?;
        }
        token = page.next;
        pages += 1;
        if token.is_none() {
            return Ok(());
        }
        if pages >= MAX_PAGES {
            // Every page was answered, so this is not an answer that could
            // not be read: it is the listing outrunning the cap, which the
            // port has a word for.
            return Err(crate::Error::ListingPastCap {
                pages,
                source: None,
            }
            .into());
        }
    }
}

#[cfg(test)]
mod tests {
    use coffret_format::keyring_set_digest;
    use coffret_logging::testing::CapturedLogs;
    use coffret_model::{KeyTable, ReplicaPosition};
    use tracing::Level;

    use super::*;
    use crate::generations::generation;

    // CP-3, CK-11, FM-12: two heads, or two checkpoints, under one name are an
    // exclusion that did not hold. Neither is the Library's more than the
    // other, so the listing refuses the Library and names the object.
    #[test]
    fn a_head_or_a_checkpoint_listed_twice_is_refused() {
        for (name, expected) in [
            ("head-3.cfrt", ControlObjectName::head(generation(3))),
            (
                "idx-5.cfrt",
                ControlObjectName::index_snapshot(generation(5)),
            ),
        ] {
            let logs = CapturedLogs::capture();
            let mut listing = ControlListing::default();

            listing
                .record(name.to_owned(), ObjectRef::new("first"))
                .expect("the first object under a name is the Library's");
            match listing.record(name.to_owned(), ObjectRef::new("second")) {
                Err(CommitError::DuplicateControlObject {
                    object,
                    first,
                    second,
                }) => {
                    assert_eq!(object, expected);
                    assert_eq!(first.as_str(), "first");
                    assert_eq!(second.as_str(), "second");
                }
                other => panic!("expected {name} listed twice to be refused, got {other:?}"),
            }
            let event = logs.only(Level::WARN);
            assert_eq!(event.field("object"), name, "{event}");
        }
    }

    // KL-14: a Keyring replica's name fixes its key table, so one written twice
    // is a harmless duplicate rather than a broken exclusion: it is neither
    // refused nor warned about, only noted, and both copies are kept for a
    // reader to try. Nor are two distinct names, or a name that is no control
    // object's at all, refused or warned about.
    #[test]
    fn nothing_else_listed_is_refused_or_warned_about() {
        let logs = CapturedLogs::capture();
        let mut listing = ControlListing::default();

        let replica = ControlObjectName::keyring_replica(
            Generation::FIRST,
            &keyring_set_digest(&KeyTable::default()).expect("a key table always digests"),
            ReplicaPosition::SINGLE,
        )
        .expect("a real digest names a replica")
        .to_string();
        for (name, object) in [
            (replica.as_str(), "first"),
            (replica.as_str(), "second"),
            ("head-1.cfrt", "one"),
            ("head-2.cfrt", "two"),
            ("not-a-control-object", "a"),
            ("not-a-control-object", "b"),
        ] {
            listing
                .record(name.to_owned(), ObjectRef::new(object))
                .expect("nothing here is two control objects of one name");
        }

        assert_eq!(
            listing.replica_copies(&replica),
            [ObjectRef::new("first"), ObjectRef::new("second")],
            "every copy of the replica is kept, in listing order",
        );
        assert_eq!(
            listing.handle(&replica),
            None,
            "a replica is reached through its copies, never through one handle",
        );
        let noted = logs.only(Level::DEBUG);
        assert_eq!(noted.field("object"), replica, "{noted}");
        assert_eq!(listing.newest_head(), Some(generation(2)));
        assert!(logs.at(Level::WARN).is_empty(), "{}", logs.text());
    }

    // OC-4, KL-14: the count is of objects, so a replica name a Storage lists
    // twice is two objects no head names, not one.
    #[test]
    fn every_copy_of_an_unnamed_replica_is_counted() {
        let mut listing = ControlListing::default();
        let replica = ControlObjectName::keyring_replica(
            Generation::FIRST,
            &keyring_set_digest(&KeyTable::default()).expect("a key table always digests"),
            ReplicaPosition::SINGLE,
        )
        .expect("a real digest names a replica")
        .to_string();
        for object in ["first", "second"] {
            listing
                .record(replica.clone(), ObjectRef::new(object))
                .expect("a replica listed twice is not refused");
        }

        assert_eq!(
            listing.unnamed_keyring_replicas(None),
            BTreeMap::from([(Generation::FIRST, 2)]),
            "both copies under the one name are counted",
        );
    }
}
