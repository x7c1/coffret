//! The payload of a Journal record (spec: FM-15).
//!
//! A record is the commit point of a batch (spec: CP-1), and its payload is the
//! whole of what a device needs to replay that commit without opening a
//! Container: what the commit did to the Keyring (spec: CP-10, FM-15), the two
//! slots the head reserves (spec: CP-2, CK-10), the Containers the batch
//! added with their entry tables (spec: CP-11), the Container IDs it
//! removed (spec: CP-14), and the Entries it gave a new current Entry Path,
//! each named by its Container and entry number (spec: FM-15).
//!
//! Two of the record's fields are not here, because the framing already carries
//! them and one state must not have two answers: the record's own generation is
//! the control-object header's (spec: FM-11), and `master_key_epoch` is the
//! payload field FM-13 gives every kind. [`encode()`] therefore hands back a
//! whole [`ControlPayload`](crate::ControlPayload), and [`decode()`] is told
//! the generation the header carried.
//!
//! A record comes in two forms, which differ only in what they say about the
//! Keyring: the whole-Keyring form, which names one Keyring tuple
//! ([`whole_keyring`], schema 4 and 5), and the segment form, which names the
//! Keyring segments the commit added and removed ([`segments`], schema 6). What
//! the two spell alike is [`body`]'s. The whole-Keyring form is what every
//! device still writes; a later build deletes [`whole_keyring`] once no Library
//! needs reading in it.
//!
//! Neither half of this module states the order `additions`, `removals`, and
//! `renames` are written in: [`JournalRecord`](coffret_model::JournalRecord)
//! holds them in it, so the encoder writes them out as they stand and the
//! decoder hands what it read to that constructor. A payload out of order is
//! therefore rejected rather than sorted into shape — sorting it would accept
//! two encodings of one state and hide the writer that produced the second.

mod body;

mod whole_keyring;
pub use whole_keyring::{decode, encode};

mod segments;
pub use segments::{decode as decode_segmented, encode as encode_segmented};

mod rename;

#[cfg(test)]
mod rejection_tests;
#[cfg(test)]
mod round_trip_tests;
#[cfg(test)]
mod segments_tests;

#[cfg(test)]
mod testing;

/// The lowest schema a reader accepts, in `schema` and in `required_schema`
/// alike, whichever form it reads: 4, the first whose addition entries carry
/// `deposited_at` (spec: FM-15).
///
/// A record of an earlier schema carries Entries without a deposit time, which
/// no catalog this build keeps can hold, so it is refused as a schema this
/// build does not read rather than read with a time made up. Libraries holding
/// such records are recreated, not migrated.
///
/// A record of schema 4 is one written before records could carry a name, and
/// reads as one that carries none (spec: FM-15).
const LOWEST_READ_SCHEMA: u64 = 4;

const PREV: &str = "prev";
const NEXT_COMMIT_SLOT: &str = "next_commit_slot";
const SNAPSHOT_SLOT: &str = "snapshot_slot";
const ADDITIONS: &str = "additions";
const ENTRIES: &str = "entries";
const REMOVALS: &str = "removals";
const RENAMES: &str = "renames";
const REQUIRED_SCHEMA: &str = "required_schema";
const LIBRARY_NAME: &str = "library_name";
const KEYRING_ADDED: &str = "keyring_added";
const KEYRING_REMOVED: &str = "keyring_removed";
