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
//! [`codec`] encodes and decodes the whole record and writes its two schema
//! numbers. What a record says about the Keyring is the Keyring segments the
//! commit added and removed ([`keyring`]); everything else it carries is
//! [`body`]'s.
//! A record of a schema below 6, which named one Keyring tuple in place of the
//! segments, is a form this build no longer reads (spec: FM-15).
//!
//! None of these modules states the order `additions`, `removals`, and
//! `renames` are written in: [`JournalRecord`](coffret_model::JournalRecord)
//! holds them in it, so the encoder writes them out as they stand and the
//! decoder hands what it read to that constructor. A payload out of order is
//! therefore rejected rather than sorted into shape — sorting it would accept
//! two encodings of one state and hide the writer that produced the second.

mod body;

mod codec;
pub use codec::{decode, encode};

mod keyring;

mod rename;

#[cfg(test)]
mod rejection_tests;
#[cfg(test)]
mod round_trip_tests;
#[cfg(test)]
mod segments_tests;

#[cfg(test)]
mod testing;

/// The schema this crate writes for a Journal record, and the one its reader
/// implements (spec: FM-15): 6, the first whose records carry `keyring_added`
/// and `keyring_removed` in place of one Keyring tuple.
const SCHEMA: u64 = 6;

/// The lowest schema a reader accepts, in `schema` and in `required_schema`
/// alike: 6, the first whose records carry the Keyring segments a commit added
/// and removed (spec: FM-15).
///
/// Not [`SCHEMA`] by definition: a later build writing a new field under a
/// higher schema goes on reading the records written before it, and keeps this
/// where it is.
///
/// A record of an earlier schema names one Keyring tuple in place of the
/// segments — or, below 4, carries Entries without a deposit time — and is
/// refused as a schema this build does not read.
const LOWEST_READ_SCHEMA: u64 = 6;

/// What every record names in `required_schema`: 6 (spec: FM-9, FM-15).
///
/// The segments are must-understand: a reader that ignored them would hold no
/// Keyring for the commit at all, and `deposited_at`, which schema 4 added, is
/// must-understand for the same reason. Naming 6 makes a reader of an earlier
/// schema stop at the record as needing a newer build rather than refuse it as
/// malformed.
const REQUIRED_SCHEMA_WRITTEN: u64 = 6;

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
