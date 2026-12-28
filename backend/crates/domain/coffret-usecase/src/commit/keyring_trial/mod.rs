//! Asking of a place on Storage whether the Library there is the one a Master
//! Key belongs to.
//!
//! A device holding nothing but a Recovery Code tells its Library from the
//! others kept beside it by the key: the Library is the one whose Keyring
//! authenticates under that code's Master Key (spec: FM-18, KL-1, RV-3). This is
//! that question, asked before there is a catalog and so before anything says
//! which Keyring generations are committed.

use std::collections::BTreeMap;

use coffret_model::{ControlObjectName, Generation, ObjectRef};

use super::commit_error::{CommitError, CommitResult, UnusableReplica};
use super::control_keys::ControlKeys;
use super::control_listing::walk_prefix;
use super::control_object;
use crate::object_store::ObjectStore;
use crate::retry::RetryPolicy;

/// What trying a Master Key on the Keyring at one place came to.
///
/// Four answers rather than a yes and a no, because a Keyring that did not open
/// is not yet one under another key. A replica that was damaged fails its
/// authentication exactly as one sealed under another key does, and one Storage
/// would not hand over says nothing at all (spec: KL-5, KL-15): telling
/// somebody their Recovery Code is another Library's for either would send them
/// looking for a code they are already holding.
#[derive(Debug)]
pub enum KeyringTrial {
    /// A replica authenticated: the Library there is this Master Key's.
    Opens,
    /// The place lists no Keyring replica, and no head there opens under this
    /// Master Key either, so nothing there can say.
    NoKeyring,
    /// Replicas were read, and neither they nor the Library's heads are under
    /// this Master Key: it is another Library's, or this Library's of an epoch
    /// that was rotated away (spec: KD-11, MR-3). Nothing on Storage tells the
    /// two apart, so a caller that says one says the other as well.
    AnotherKey,
    /// Whether it is this Master Key's could not be established. The failure is
    /// a [`CommitError::KeyringUnreadable`] carrying which way it was
    /// (see [`UnusableReplica`]), or what a listing failed with.
    Undecided(CommitError),
}

/// Tries `keys` on the Keyring kept in `store`.
///
/// Every replica of the newest and of the oldest generation listed is a
/// candidate, whether or not any head commits it, since who sealed it is all
/// that is asked. The generations between the two are not read. A generation
/// belongs to one epoch and the numbers only grow (spec: KL-10), so the two ends
/// are under every key the Keyring is under while a rotation is incomplete
/// (spec: MR-3), and a Library that is not this Master Key's costs a handful of
/// reads rather than its whole Keyring.
///
/// Where no replica authenticates, the heads are asked next. They open directly
/// under the Master Key as the Keyring does (spec: RV-3), so one that
/// authenticates says that the Library is this Master Key's and its Keyring is
/// what is damaged (spec: RV-7) — which is undecided here, and never
/// [`AnotherKey`](KeyringTrial::AnotherKey). So it is where no replica is listed
/// at all and a head opens: that Keyring was lost, and is not one still to come.
pub async fn try_keyring(
    store: &dyn ObjectStore,
    keys: &ControlKeys,
    retry: &RetryPolicy,
) -> KeyringTrial {
    tried(store, keys, retry)
        .await
        .unwrap_or_else(KeyringTrial::Undecided)
}

/// [`try_keyring`], with a listing that failed left to `?`.
async fn tried(
    store: &dyn ObjectStore,
    keys: &ControlKeys,
    retry: &RetryPolicy,
) -> CommitResult<KeyringTrial> {
    let replicas =
        Listed::read(store, retry, ControlObjectName::KEYRING_REPLICA_NAME_PREFIX).await?;
    let mut another_key = None;
    let mut damaged = None;
    let mut unfetched = None;
    for (name, object) in replicas.ends() {
        let unreadable = |cause: UnusableReplica| CommitError::KeyringUnreadable {
            generation: name.generation(),
            replica: name.replica().index(),
            cause,
        };
        match try_object(store, keys, retry, name, object).await {
            Tried::Opens => return Ok(KeyringTrial::Opens),
            Tried::NotAuthenticated(cause) => {
                another_key = Some(unreadable(UnusableReplica::Unreadable(Box::new(cause))));
            }
            Tried::Damaged(cause) => {
                damaged = Some(unreadable(UnusableReplica::Unreadable(Box::new(cause))));
            }
            Tried::Unfetched(cause) => {
                unfetched = Some(unreadable(UnusableReplica::Unfetchable(Box::new(cause))));
            }
        }
    }
    // One replica that was not read may be the one that opens, so nothing is
    // concluded from the others (spec: KL-15).
    if let Some(unfetched) = unfetched {
        return Err(unfetched);
    }
    // `unusable` is the answer where a head opens, and `unopened` where none does.
    let (unusable, unopened) = match (another_key, damaged) {
        (Some(not_authenticated), _) => (not_authenticated, KeyringTrial::AnotherKey),
        // None was even whole enough for a key to be tried on.
        (None, Some(damaged)) => return Err(damaged),
        (None, None) => (
            CommitError::KeyringUnreadable {
                generation: Generation::FIRST,
                replica: 0,
                cause: UnusableReplica::Absent,
            },
            KeyringTrial::NoKeyring,
        ),
    };

    let heads = Listed::read(store, retry, ControlObjectName::HEAD_NAME_PREFIX).await?;
    for (name, object) in heads.ends() {
        match try_object(store, keys, retry, name, object).await {
            Tried::Opens => return Err(unusable),
            Tried::Unfetched(cause) => return Err(cause),
            // Neither says the Library is this Master Key's.
            Tried::NotAuthenticated(_) | Tried::Damaged(_) => {}
        }
    }
    Ok(unopened)
}

/// The objects of one role a place lists, by generation.
#[derive(Default)]
struct Listed(BTreeMap<Generation, Vec<(ControlObjectName, ObjectRef)>>);

impl Listed {
    /// Every object whose name starts with `prefix` and is a control object's.
    async fn read(
        store: &dyn ObjectStore,
        retry: &RetryPolicy,
        prefix: &str,
    ) -> CommitResult<Self> {
        let mut listed = Self::default();
        walk_prefix(store, retry, prefix, |name, object, _| {
            // A name that parses as none is nothing coffret wrote, which every
            // walk of the control objects reads past.
            if let Ok(name) = ControlObjectName::parse(&name) {
                let generation = listed.0.entry(name.generation()).or_default();
                generation.push((name, object));
            }
            Ok(())
        })
        .await?;
        Ok(listed)
    }

    /// The objects of the newest generation, then those of the oldest where
    /// that is another one.
    fn ends(&self) -> impl Iterator<Item = &(ControlObjectName, ObjectRef)> {
        let newest = self.0.last_key_value();
        let oldest = self
            .0
            .first_key_value()
            .filter(|(oldest, _)| newest.is_none_or(|(newest, _)| newest != *oldest));
        newest
            .into_iter()
            .chain(oldest)
            .flat_map(|(_, objects)| objects)
    }
}

/// What trying a key on one control object came to.
enum Tried {
    /// It authenticated under the key.
    Opens,
    /// It arrived whole and did not authenticate: it is under another key, or
    /// its ciphertext was damaged.
    NotAuthenticated(CommitError),
    /// It is not an object a key could be tried on, whichever key it is under.
    Damaged(CommitError),
    /// Storage did not hand it over.
    Unfetched(CommitError),
}

async fn try_object(
    store: &dyn ObjectStore,
    keys: &ControlKeys,
    retry: &RetryPolicy,
    name: &ControlObjectName,
    object: &ObjectRef,
) -> Tried {
    let bytes = match control_object::fetch(store, retry, name, object).await {
        Ok(bytes) => bytes,
        Err(cause) => return Tried::Unfetched(cause.into()),
    };
    match control_object::open(keys, name, &bytes) {
        Ok(_) => Tried::Opens,
        Err(cause @ CommitError::Format(coffret_format::Error::AuthenticationFailed)) => {
            Tried::NotAuthenticated(cause)
        }
        Err(cause) => Tried::Damaged(cause),
    }
}

#[cfg(test)]
mod tests;
