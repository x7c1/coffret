//! Core domain types for coffret Containers and control objects.
//!
//! This crate names the things the rest of the backend talks about — the name
//! a Library carries on Storage ([`LibraryId`], spec: FM-18), Container
//! identity, kind, keys, entry metadata, the vocabulary of the control objects
//! that carry a Library's own bookkeeping, and what a catalog of that Library
//! records about it — [`ContainerSummary`], [`EntryLocation`],
//! [`IndexCheckpoint`] — and nothing else. Its two third-party dependencies are
//! the Unicode composition tables an [`EntryPath`] holds itself to and the
//! overwrite every secret-bearing type here is dropped through. It knows
//! nothing about bytes on the wire: how a Container is serialized, encrypted,
//! and framed lives in `coffret-format`.
//!
//! Which types those are, and what is asked of them, is written out in
//! [`MasterKey`]'s module: it anchors the key hierarchy, so the inventory of
//! everything under it that holds secret bytes lives beside it (spec: DK-7).
//!
//! What a control object carries is part of that vocabulary rather than of any
//! one layer's: [`JournalRecord`] and [`ContainerAddition`] are what a commit
//! writes and a catch-up replays, [`SnapshotContent`] is what an Index Snapshot
//! holds, and [`KeyTable`] is what every replica of one Keyring generation
//! carries (spec: CP-11, CK-7, KL-6). `coffret-format` turns them
//! into the bytes FM-15, FM-16, and FM-17 define, and the `Index` port in
//! `coffret-usecase` speaks them; neither owns them.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod account_cache_key;
pub use account_cache_key::AccountCacheKey;

mod btime;
pub use btime::Btime;

// The orders FM-15, FM-16, and FM-17 give the collections the control
// aggregates carry, stated once for every one of them.
mod canonical_order;

mod ciphertext_len_claim;
pub use ciphertext_len_claim::CiphertextLenClaim;

mod container_addition;
pub use container_addition::ContainerAddition;

mod container_id;
pub use container_id::ContainerId;

mod container_key;
pub use container_key::ContainerKey;

mod container_key_status;
pub use container_key_status::ContainerKeyStatus;

mod container_kind;
pub use container_kind::ContainerKind;

mod container_summary;
pub use container_summary::ContainerSummary;

mod content_hash;
pub use content_hash::ContentHash;

mod control_object_kind;
pub use control_object_kind::ControlObjectKind;

mod control_object_name;
pub use control_object_name::ControlObjectName;

mod deposited_at;
pub use deposited_at::DepositedAt;

mod derived_from;
pub use derived_from::DerivedFrom;

mod entry_extent;
pub use entry_extent::EntryExtent;

mod entry_location;
pub use entry_location::EntryLocation;

mod entry_metadata;
pub use entry_metadata::EntryMetadata;

mod entry_number;
pub use entry_number::EntryNumber;

mod entry_path;
pub use entry_path::EntryPath;

mod entry_rename;
pub use entry_rename::EntryRename;

mod error;
pub use error::{Error, Result};

// The one bound FM-19 puts on every unsigned integer the format carries,
// stated once for every leaf type that holds one.
mod format_integer;
pub use format_integer::MAX_FORMAT_INTEGER;

mod generation;
pub use generation::Generation;

mod index_checkpoint;
pub use index_checkpoint::IndexCheckpoint;

mod journal_record;
pub use journal_record::JournalRecord;

mod key_envelope;
pub use key_envelope::KeyEnvelope;

mod keyring_commitment;
pub use keyring_commitment::KeyringCommitment;

mod keyring_element;
pub use keyring_element::KeyringElement;

mod key_table;
pub use key_table::KeyTable;

mod keyring_segment_change;
pub use keyring_segment_change::KeyringSegmentChange;

mod keyring_selection;
pub use keyring_selection::KeyringSelection;

mod library_id;
pub use library_id::LibraryId;

mod library_name;
pub use library_name::LibraryName;

mod library_name_defect;
pub use library_name_defect::LibraryNameDefect;

mod live_keyring_segments;
pub use live_keyring_segments::LiveKeyringSegments;

// The one hex spelling every identifier and digest in coffret is written in,
// shared by the names that carry one and the commitments that select by one.
// Public because not every value spelled this way is one this crate holds: the
// marker a device writes into a mapped root carries an identifier of its own
// (spec: EP-13), and a second spelling of one value would be a second value.
pub mod lowercase_hex;

mod master_key;
pub use master_key::MasterKey;

mod master_key_epoch;
pub use master_key_epoch::MasterKeyEpoch;

mod mtime;
pub use mtime::Mtime;

mod object_ref;
pub use object_ref::ObjectRef;

mod passphrase;
pub use passphrase::Passphrase;

mod path_defect;
pub use path_defect::PathDefect;

mod redacted;
pub use redacted::Redacted;

mod replica_position;
pub use replica_position::ReplicaPosition;

mod snapshot_content;
pub use snapshot_content::SnapshotContent;

// Where this crate's own tests turn literals into the parts a control
// aggregate is built out of, so that a mistyped fixture is reported as the
// fixture mistake it is.
#[cfg(test)]
mod testing;
